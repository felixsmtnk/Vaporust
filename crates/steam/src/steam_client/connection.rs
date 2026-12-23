//! The connection to Steam: which server, how long to wait, when to try another one.

use super::*;
use crate::core::error::{ErrorKind, TypedError};
use steam_vent::connection::UnAuthenticatedConnection;

/// How long one server may take: a silent one would otherwise block the login for good.
pub(super) const CM_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long to look for the list of servers.
pub(super) const DISCOVER_TIMEOUT: Duration = Duration::from_secs(15);

/// Servers to try before giving up; each try takes the next one of the list.
const CM_CONNECT_ATTEMPTS: usize = 3;

/// The number of this program's connection, the same until it exits and never 0. Steam ends a
/// connection when another one with the same number comes from the same address, so a number of our
/// own keeps the real Steam signed in.
pub fn logon_id() -> u32 {
    static ID: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| rand::random::<u32>() | 1);
    *ID
}

/// Sign in with a refresh token.
pub(super) async fn connect_with_token(servers: &ServerList, token: &str) -> Result<Connection> {
    let token = RefreshToken::new(token.to_string()).map_err(|e| anyhow!("the saved login is damaged: {e}"))?;
    let mut last = None;
    for attempt in 1..=CM_CONNECT_ATTEMPTS {
        let logon = async {
            let open = UnAuthenticatedConnection::connect(servers).await?;
            // Steam sends the licences right after the login: listen before it.
            let licences = licence_list::subscribe(&open);
            let connection = open.login_with_refresh_token_and_logon_id(&token, logon_id()).await?;
            Ok::<_, ConnectionError>((connection, licences))
        };
        match tokio::time::timeout(CM_CONNECT_TIMEOUT, logon).await {
            Ok(Ok((connection, licences))) => {
                licence_list::watch(licences, u64::from(connection.steam_id()));
                return Ok(connection);
            }
            Ok(Err(e)) => {
                tracing::debug!("connection {attempt} of {CM_CONNECT_ATTEMPTS}: {e}");
                // A refusal stays a refusal, and repeating it can lock the account.
                let refused = matches!(
                    e,
                    ConnectionError::LoginError(
                        LoginError::RateLimited
                            | LoginError::InvalidCredentials
                            | LoginError::UnavailableAccount
                            | LoginError::InvalidSteamId
                    )
                );
                last = Some(anyhow::Error::new(e));
                if refused {
                    break;
                }
            }
            Err(_) => {
                last = Some(TypedError::new(ErrorKind::NetworkTimeout, "Steam does not answer").into());
            }
        }
    }
    Err(last.expect("at least one attempt")).context("could not sign in to Steam")
}
