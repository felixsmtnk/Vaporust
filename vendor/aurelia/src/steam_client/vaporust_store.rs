//! vaporust: Steam store discovery queue (Store.GetDiscoveryQueue).

use super::*;
use steam_vent_proto::steammessages_store_steamclient::{
    CStore_GetDiscoveryQueue_Request, CStore_GetDiscoveryQueue_Response, CStore_SkipDiscoveryQueueItem_Request,
    CStore_SkipDiscoveryQueueItem_Response, EStoreDiscoveryQueueType,
};

/// vaporust: the answer to a free licence request (the generated type has no message kind).
#[derive(Debug)]
struct FreeLicenseReply(steam_vent_proto::steammessages_clientserver_2::CMsgClientRequestFreeLicenseResponse);

impl steam_vent_core::DecodableMessage for FreeLicenseReply {
    fn read_body(data: bytes::BytesMut, _header: &steam_vent::NetMessageHeader) -> std::io::Result<Self> {
        use protobuf::Message as _;
        steam_vent_proto::steammessages_clientserver_2::CMsgClientRequestFreeLicenseResponse::parse_from_bytes(&data)
            .map(Self)
            .map_err(|_| std::io::ErrorKind::InvalidData.into())
    }
}

impl steam_vent_core::ReceivableMessage for FreeLicenseReply {
    type KindEnum = steam_vent_proto::enums_clientserver::EMsg;
    const KIND: Self::KindEnum = steam_vent_proto::enums_clientserver::EMsg::k_EMsgClientRequestFreeLicenseResponse;
    const IS_PROTOBUF: bool = true;
}

impl SteamClient {
    /// vaporust: add a free game to the account, as "Play Game" of the Steam client does.
    /// False - Steam answered, but gave nothing (not free here, or already owned).
    pub async fn request_free_license(&self, app_id: u32) -> Result<bool> {
        let connection = self.require_connection()?;
        let mut req = steam_vent_proto::steammessages_clientserver_2::CMsgClientRequestFreeLicense::new();
        req.appids.push(app_id);
        let reply: FreeLicenseReply = tokio::time::timeout(Duration::from_secs(20), connection.job(req))
            .await
            .map_err(|_| anyhow!("Steam did not answer in time"))?
            .map_err(|e| anyhow!("free licence request failed: {e}"))?;
        if reply.0.eresult() != 1 {
            bail!("Steam refused: code {}", reply.0.eresult());
        }
        Ok(!reply.0.granted_appids.is_empty() || !reply.0.granted_packageids.is_empty())
    }

    /// Discovery queue (usually 12 games picked by Steam). `rebuild` - build a new one.
    pub async fn discovery_queue(&self, country: &str, rebuild: bool) -> Result<Vec<u32>> {
        let connection = self.require_connection()?;
        let mut req = CStore_GetDiscoveryQueue_Request::new();
        req.set_queue_type(EStoreDiscoveryQueueType::k_EStoreDiscoveryQueueTypeNew);
        if !country.is_empty() {
            req.set_country_code(country.to_string());
        }
        req.set_rebuild_queue(rebuild);
        req.set_rebuild_queue_if_stale(true);
        let resp: CStore_GetDiscoveryQueue_Response =
            connection.service_method(req).await.map_err(|e| anyhow!("Store.GetDiscoveryQueue failed: {e}"))?;
        Ok(resp.appids.clone())
    }

    /// Mark a queue game as viewed (like "Next" in the Steam queue).
    pub async fn discovery_skip(&self, appid: u32) -> Result<()> {
        let connection = self.require_connection()?;
        let mut req = CStore_SkipDiscoveryQueueItem_Request::new();
        req.set_queue_type(EStoreDiscoveryQueueType::k_EStoreDiscoveryQueueTypeNew);
        req.set_appid(appid);
        let _: CStore_SkipDiscoveryQueueItem_Response =
            connection.service_method(req).await.map_err(|e| anyhow!("Store.SkipDiscoveryQueueItem failed: {e}"))?;
        Ok(())
    }
}

impl SteamClient {
    /// vaporust: web access token (the same one WebSession uses) - for Steam Web API methods
    /// with the access_token parameter (notifications, badges, Steam Points, family).
    pub async fn web_access_token(&self) -> Result<String> {
        use steam_vent_proto::steammessages_auth_steamclient::{
            CAuthentication_AccessToken_GenerateForApp_Request, CAuthentication_AccessToken_GenerateForApp_Response,
        };
        let connection = self.require_connection()?;
        let mut req = CAuthentication_AccessToken_GenerateForApp_Request::new();
        req.set_refresh_token(connection.refresh_token().token().to_string());
        req.set_steamid(u64::from(connection.steam_id()));
        let resp: CAuthentication_AccessToken_GenerateForApp_Response =
            connection.service_method(req).await.map_err(|e| anyhow!("failed to mint a web access token: {e}"))?;
        let token = resp.access_token();
        if token.is_empty() {
            bail!("Steam returned an empty web access token");
        }
        Ok(token.to_string())
    }
}

/// vaporust: Steam Guard and credential change dates (Credentials.*, read only).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuardDetails {
    pub guard: bool,
    pub guard_since: u32,
    pub authenticator: bool,
    pub authenticator_since: u32,
    pub phone: bool,
    pub password_changed: u32,
    pub email_changed: u32,
}

impl SteamClient {
    /// vaporust: the Web API answers these methods with 404, so they go over the Steam connection.
    pub async fn guard_details(&self) -> Result<GuardDetails> {
        use steam_vent_proto::steammessages_credentials_steamclient::{
            CCredentials_LastCredentialChangeTime_Request, CCredentials_GetSteamGuardDetails_Request,
        };
        let connection = self.require_connection()?;
        let g = connection
            .service_method(CCredentials_GetSteamGuardDetails_Request::new())
            .await
            .map_err(|e| anyhow!("Credentials.GetSteamGuardDetails failed: {e}"))?;
        // The dates are an extra: without them the rest is still shown.
        let ch = connection.service_method(CCredentials_LastCredentialChangeTime_Request::new()).await.ok();
        Ok(GuardDetails {
            guard: g.is_steamguard_enabled(),
            guard_since: g.timestamp_steamguard_enabled(),
            authenticator: g.is_twofactor_enabled(),
            authenticator_since: g.timestamp_twofactor_enabled(),
            phone: g.is_phone_verified(),
            password_changed: ch.as_ref().map_or(0, |c| c.timestamp_last_password_change()),
            email_changed: ch.as_ref().map_or(0, |c| c.timestamp_last_email_change()),
        })
    }

    /// vaporust: Steam Cloud space of a game: (files, bytes, most files, most bytes).
    pub async fn cloud_quota(&self, appid: u32) -> Result<(u32, u64, u32, u64)> {
        use steam_vent_proto::steammessages_cloud_steamclient::CCloud_ClientGetAppQuotaUsage_Request;
        let connection = self.require_connection()?;
        let mut req = CCloud_ClientGetAppQuotaUsage_Request::new();
        req.set_appid(appid);
        let r = connection.service_method(req).await.map_err(|e| anyhow!("Cloud.ClientGetAppQuotaUsage failed: {e}"))?;
        Ok((r.existing_files(), r.existing_bytes(), r.max_num_files(), r.max_num_bytes()))
    }
}
