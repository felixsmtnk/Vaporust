//! Signing in: a saved login, a password, a QR code; and signing out.

use super::*;
use crate::core::config::{delete_session, load_session, save_session, session_is_open};
use crate::core::error::{ErrorKind, TypedError};
use crate::core::models::QrEvent;
use crate::core::secret::Secret;
use steam_vent::EResult;
use steam_vent_proto::steammessages_clientserver::CMsgClientGetAppOwnershipTicket;
use steam_vent_proto::steammessages_auth_steamclient::{
    CAuthentication_BeginAuthSessionViaQR_Request, CAuthentication_BeginAuthSessionViaQR_Response,
    CAuthentication_PollAuthSessionStatus_Request, CAuthentication_PollAuthSessionStatus_Response,
    EAuthTokenPlatformType,
};
use tokio::io::{AsyncReadExt, sink};

/// What the user has to do to confirm a login, as Steam asked for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SteamGuardReq {
    /// A code from the letter; the hint shows part of the address.
    EmailCode { domain_hint: String },
    DeviceCode,
    DeviceConfirmation,
}

/// The name shown in the list of signed-in devices.
fn device_name() -> String {
    let host = std::env::var("COMPUTERNAME").unwrap_or_default();
    let host: String = host.trim().chars().filter(|c| !c.is_control()).take(48).collect();
    if host.is_empty() { "Vaporust".to_string() } else { format!("Vaporust on {host}") }
}

fn guard_request(method: &ConfirmationMethod) -> SteamGuardReq {
    match method.confirmation_type() {
        "email" => SteamGuardReq::EmailCode { domain_hint: method.confirmation_details().to_string() },
        "device code" => SteamGuardReq::DeviceCode,
        _ => SteamGuardReq::DeviceConfirmation,
    }
}

/// Save the login for the next start. Without the key store of Windows it lasts until the program closes:
/// then the file of an earlier login has to go too, or the next start would take that one.
async fn keep_login(session: &SessionState) {
    if let Err(e) = save_session(session).await {
        tracing::warn!("{e:#}");
        let _ = delete_session().await;
    }
}

impl SteamClient {
    pub fn new() -> Self {
        Self::default()
    }

    /// No connection because Steam could not be reached, not because the login was refused.
    pub fn is_offline(&self) -> bool {
        self.offline
    }

    pub fn connection(&self) -> Option<&Connection> {
        self.connection.as_ref()
    }

    /// SteamID64 of the signed-in account.
    pub fn steam_id(&self) -> Option<u64> {
        self.connection.as_ref().map(|c| u64::from(c.steam_id()))
    }

    /// The country Steam sees by the IP address, as two letters.
    pub fn ip_country(&self) -> Option<&str> {
        self.connection.as_ref().map(|c| c.ip_country_code()).filter(|c| !c.is_empty())
    }

    /// What Steam asked for in the last password login that was not confirmed.
    pub fn pending_confirmations(&self) -> &[SteamGuardReq] {
        &self.pending_confirmations
    }

    /// Forget the login on this computer.
    pub async fn logout(&mut self) -> Result<()> {
        self.connection = None;
        self.pending_confirmations.clear();
        delete_session().await
    }

    /// Steam's connection servers, asked once.
    async fn servers(&mut self) -> Result<ServerList> {
        if let Some(list) = &self.server_list {
            return Ok(list.clone());
        }
        let found = tokio::time::timeout(DISCOVER_TIMEOUT, ServerList::discover()).await;
        let list = match found {
            Ok(Ok(list)) => list,
            failed => {
                self.offline = true;
                let why = failed.map_or_else(|_| "no answer".to_string(), |r| r.err().map(|e| e.to_string()).unwrap_or_default());
                bail!(TypedError::new(ErrorKind::Offline, format!("Steam cannot be reached: {why}")));
            }
        };
        self.offline = false;
        self.server_list = Some(list.clone());
        Ok(list)
    }

    /// Sign in with the login saved on this computer.
    pub async fn restore_session(&mut self) -> Result<SessionState> {
        let saved = load_session().await?;
        let account = saved.account_name.clone().filter(|v| !v.trim().is_empty()).context("there is no saved login")?;
        let token = saved
            .refresh_token
            .clone()
            .filter(|t| !t.expose().trim().is_empty())
            .context("there is no saved login")?;

        let servers = self.servers().await?;
        self.connection = Some(connect_with_token(&servers, token.expose()).await?);
        let mut session = self.current_session(account)?;
        session.persona_name = saved.persona_name.clone();
        session.client_instance_id = saved.client_instance_id;
        if session != saved || session_is_open() {
            keep_login(&session).await;
        }
        Ok(session)
    }

    /// Sign in with a password. `guard_code` is a Steam Guard code the user already has; without one
    /// Steam waits for the confirmation in its phone app.
    pub async fn login(&mut self, account: String, password: Secret, guard_code: Option<String>) -> Result<SessionState> {
        self.pending_confirmations.clear();
        let servers = self.servers().await?;
        let store = FileGuardDataStore::new(crate::core::config::guard_data_path()?);
        let info = ClientInfo::new(device_name());
        let code = guard_code.map(|c| c.trim().to_string()).filter(|c| !c.is_empty());

        // Two kinds of handlers have two types: the call is written once for both.
        macro_rules! login_with {
            ($handler:expr) => {
                Connection::login_with_logon_id(
                    &servers, &account, password.expose(), store, $handler, &info, logon_id(),
                )
                .await
            };
        }
        let result = match code {
            Some(code) => {
                let line = std::io::Cursor::new(format!("{code}\n").into_bytes()).take(256);
                login_with!((UserProvidedAuthConfirmationHandler::new(line, sink()), DeviceConfirmationHandler))
            }
            None => login_with!(DeviceConfirmationHandler),
        };
        let connection = match result {
            Ok(connection) => connection,
            Err(ConnectionError::UnsupportedConfirmationAction(methods)) => {
                self.pending_confirmations = methods.iter().map(guard_request).collect();
                bail!(TypedError::new(ErrorKind::AuthRequired, "Steam Guard asks for a confirmation"));
            }
            Err(e) => return Err(e).context("Steam did not accept the login"),
        };
        self.connection = Some(connection);
        let session = self.current_session(account)?;
        keep_login(&session).await;
        Ok(session)
    }

    /// Sign in by a QR code scanned in the Steam phone app.
    ///
    /// `on_event` gets the address to draw at once and again each time Steam changes it, then
    /// [`QrEvent::Scanned`] once. A code nobody scanned runs out after a few minutes: like Steam
    /// itself, a new one is asked for until `timeout` is over.
    pub async fn login_qr(&mut self, timeout: Duration, mut on_event: impl FnMut(QrEvent)) -> Result<SessionState> {
        let servers = self.servers().await?;
        let anonymous = tokio::time::timeout(CM_CONNECT_TIMEOUT, Connection::anonymous(&servers))
            .await
            .map_err(|_| TypedError::new(ErrorKind::NetworkTimeout, "Steam does not answer"))?
            .context("could not connect to Steam for the QR code")?;

        let deadline = Instant::now() + timeout;
        let mut shown = String::new();
        let mut show = |url: &str, on_event: &mut dyn FnMut(QrEvent)| {
            if !url.is_empty() && url != shown {
                shown = url.to_string();
                on_event(QrEvent::Challenge(url));
            }
        };
        let mut scanned = false;
        'code: loop {
            let mut begin = CAuthentication_BeginAuthSessionViaQR_Request::new();
            begin.set_device_friendly_name(device_name());
            begin.set_platform_type(EAuthTokenPlatformType::k_EAuthTokenPlatformType_SteamClient);
            begin.set_website_id("Client".to_string());
            let begun: CAuthentication_BeginAuthSessionViaQR_Response =
                anonymous.service_method(begin).await.context("Steam gave no QR code")?;
            show(begun.challenge_url(), &mut on_event);

            let mut client_id = begun.client_id();
            let interval = Duration::from_secs_f32(begun.interval().clamp(2.0, 30.0));
            loop {
                tokio::time::sleep(interval.min(deadline.saturating_duration_since(Instant::now()))).await;
                if Instant::now() >= deadline {
                    bail!(TypedError::new(ErrorKind::Timeout, "nobody confirmed the QR code in time"));
                }
                let mut poll = CAuthentication_PollAuthSessionStatus_Request::new();
                poll.set_client_id(client_id);
                poll.set_request_id(begun.request_id().to_vec());
                let answer: CAuthentication_PollAuthSessionStatus_Response =
                    match tokio::time::timeout(CM_CONNECT_TIMEOUT, anonymous.service_method(poll)).await {
                        Ok(Ok(answer)) => answer,
                        Ok(Err(NetworkError::ApiError(result))) => match qr_result(result, scanned) {
                            QrResult::NewCode => continue 'code,
                            QrResult::Fail(e) => bail!(e),
                            QrResult::Other => {
                                return Err(NetworkError::ApiError(result)).context("Steam broke off the QR login");
                            }
                        },
                        Ok(Err(e)) => return Err(e).context("Steam broke off the QR login"),
                        // One slow answer is not the end.
                        Err(_) => continue,
                    };
                if answer.had_remote_interaction() && !scanned {
                    scanned = true;
                    on_event(QrEvent::Scanned);
                }
                if answer.new_client_id() != 0 {
                    client_id = answer.new_client_id();
                }
                show(answer.new_challenge_url(), &mut on_event);

                if !answer.refresh_token().is_empty() {
                    self.connection = Some(connect_with_token(&servers, answer.refresh_token()).await?);
                    let session = self.current_session(answer.account_name().to_string())?;
                    keep_login(&session).await;
                    return Ok(session);
                }
            }
        }
    }

    /// The login of the current connection, ready to be saved.
    fn current_session(&mut self, account: String) -> Result<SessionState> {
        let connection = self.require_connection()?;
        let session = SessionState {
            account_name: Some(account),
            steam_id: Some(u64::from(connection.steam_id())),
            refresh_token: Some(connection.refresh_token().token().into()),
            ..Default::default()
        };
        self.pending_confirmations.clear();
        Ok(session)
    }
}

/// What a refused question about a QR code means.
#[derive(Debug)]
pub(crate) enum QrResult {
    NewCode,
    Fail(TypedError),
    Other,
}

pub(crate) fn qr_result(result: EResult, scanned: bool) -> QrResult {
    match result {
        EResult::Expired if scanned => QrResult::Fail(TypedError::new(
            ErrorKind::LoginExpired,
            "the QR code was scanned but not confirmed in time",
        )),
        // "No" in the phone app looks like this.
        EResult::FileNotFound | EResult::Cancelled if scanned => {
            QrResult::Fail(TypedError::new(ErrorKind::LoginDenied, "the login was declined"))
        }
        EResult::Expired | EResult::FileNotFound | EResult::Cancelled => QrResult::NewCode,
        _ => QrResult::Other,
    }
}

/// The ticket that proves the account owns `appid`.
pub(crate) async fn app_ticket(connection: &Connection, appid: u32) -> Result<Vec<u8>> {
    let mut request = CMsgClientGetAppOwnershipTicket::new();
    request.set_app_id(appid);
    let mut response: steam_vent_proto::steammessages_clientserver::CMsgClientGetAppOwnershipTicketResponse =
        connection.job(request).await.context("Steam did not answer about the ownership ticket")?;
    if response.eresult() != 1 {
        let result = EResult::try_from(response.eresult() as i32).unwrap_or(EResult::Fail);
        return Err(NetworkError::ApiError(result))
            .with_context(|| format!("Steam gave no ownership ticket for app {appid}"));
    }
    let ticket = response.take_ticket();
    if ticket.is_empty() {
        bail!("Steam gave an empty ownership ticket for app {appid}");
    }
    Ok(ticket)
}
