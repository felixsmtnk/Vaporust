//! The account itself: its protection, its place in Steam Cloud, its key to Steam's sites.

use super::*;
use crate::web::WebSession;
use steam_vent_proto::steammessages_auth_steamclient::CAuthentication_AccessToken_GenerateForApp_Request;
use steam_vent_proto::steammessages_cloud_steamclient::CCloud_ClientGetAppQuotaUsage_Request;
use steam_vent_proto::steammessages_credentials_steamclient::{
    CCredentials_GetSteamGuardDetails_Request, CCredentials_LastCredentialChangeTime_Request,
};

/// How the account is protected and when that changed (unix time, 0 if never or unknown).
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
    pub async fn guard_details(&self) -> Result<GuardDetails> {
        let connection = self.require_connection()?;
        let guard = connection.service_method(CCredentials_GetSteamGuardDetails_Request::new()).await.context("Steam did not tell about Steam Guard")?;
        let changes = connection.service_method(CCredentials_LastCredentialChangeTime_Request::new()).await.unwrap_or_default();
        Ok(GuardDetails {
            guard: guard.is_steamguard_enabled(),
            guard_since: guard.timestamp_steamguard_enabled(),
            authenticator: guard.is_twofactor_enabled(),
            authenticator_since: guard.timestamp_twofactor_enabled(),
            phone: guard.is_phone_verified(),
            password_changed: changes.timestamp_last_password_change(),
            email_changed: changes.timestamp_last_email_change(),
        })
    }

    /// The place of a game in Steam Cloud: files, bytes, and the most of both.
    pub async fn cloud_quota(&self, app: u32) -> Result<(u32, u64, u32, u64)> {
        let mut request = CCloud_ClientGetAppQuotaUsage_Request::new();
        request.set_appid(app);
        let use_ = self.require_connection()?.service_method(request).await.context("Steam did not tell about its cloud")?;
        Ok((use_.existing_files(), use_.existing_bytes(), use_.max_num_files(), use_.max_num_bytes()))
    }

    /// A key to Steam's sites and web methods, good for about a day.
    pub async fn web_access_token(&self) -> Result<String> {
        let connection = self.require_connection()?;
        let mut request = CAuthentication_AccessToken_GenerateForApp_Request::new();
        request.set_refresh_token(connection.refresh_token().token().to_string());
        request.set_steamid(u64::from(connection.steam_id()));
        let answer = connection.service_method(request).await.context("Steam gave no key to its sites")?;
        answer.access_token.filter(|t| !t.is_empty()).context("Steam gave no key to its sites")
    }

    /// Steam's sites, signed in.
    pub async fn web_session(&self) -> Result<WebSession> {
        let token = self.web_access_token().await?;
        WebSession::new(self.steam_id().context("not signed in to Steam")?, &token, self.ip_country())
    }
}
