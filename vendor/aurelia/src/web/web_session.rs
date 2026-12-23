//! Minimal Steam **web** session.
//!
//! The Steam Community Market, inventory, and wallet are HTTP surfaces on
//! `steamcommunity.com` — not the CM binary protocol `steam-vent` speaks — so they
//! authenticate with browser cookies, chiefly `steamLoginSecure`. This module holds
//! those cookies plus a `reqwest` client, built from a short-lived **web access
//! token** minted off the CM session (see `SteamClient::web_session`).
//!
//! Cookies are hand-set on a `Cookie:` header rather than via `reqwest`'s cookie
//! store, so no extra crate feature is needed for the two values we manage.

use crate::core::error::{ErrorKind, TypedError};
use anyhow::{Context, Result, bail};

/// CDN base for economy item icons (`icon_url` values are relative to this).
pub const ECON_IMAGE_BASE: &str = "https://community.cloudflare.steamstatic.com/economy/image/";

/// An authenticated Steam web session: a `reqwest` client plus the cookies Steam's
/// web endpoints require.
#[derive(Clone)]
pub struct WebSession {
    http: reqwest::Client,
    steam_id: u64,
    sessionid: String,
    /// `Cookie:` header; gains server cookies.
    cookie: std::sync::Arc<std::sync::Mutex<crate::core::secret::Secret>>,
}

impl WebSession {
    /// Build a session from a freshly minted web access token. `country` (e.g. the
    /// account's GeoIP country code) sets `steamCountry`, which some market endpoints
    /// use to resolve wallet currency.
    pub fn new(steam_id: u64, web_access_token: &str, country: Option<&str>) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent("aurelia")
            .timeout(std::time::Duration::from_secs(20))
            // `get_text` follows safe redirects itself.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .context("failed to build HTTP client")?;

        // steamLoginSecure = urlencode("<steamid64>||<access_token>"); the only
        // character needing encoding is `|` → %7C (the JWT itself is URL-safe).
        let login_secure = format!("{steam_id}%7C%7C{web_access_token}");
        // Steam only matches cookie and form.
        let sessionid = random_sessionid();
        let mut cookie = format!("steamLoginSecure={login_secure}; sessionid={sessionid}");
        if let Some(cc) = country.filter(|c| !c.is_empty()) {
            cookie.push_str("; steamCountry=");
            cookie.push_str(cc);
        }

        Ok(Self {
            http,
            steam_id,
            sessionid,
            cookie: std::sync::Arc::new(std::sync::Mutex::new(cookie.into())),
        })
    }

    /// SteamID64 this session is authenticated as.
    pub fn steam_id(&self) -> u64 {
        self.steam_id
    }

    /// The `sessionid` CSRF token (echoed in POST bodies for write actions).
    pub fn sessionid(&self) -> &str {
        &self.sessionid
    }

    /// vaporust: authenticated POST of an `application/x-www-form-urlencoded` body
    /// (built by hand: reqwest's `form` feature is off). Returns status and body text.
    pub async fn post_form_text(
        &self,
        url: &str,
        fields: &[(&str, String)],
        referer: &str,
    ) -> Result<(u16, String)> {
        fn enc(s: &str) -> String {
            s.bytes()
                .map(|b| match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                        (b as char).to_string()
                    }
                    _ => format!("%{b:02X}"),
                })
                .collect()
        }
        steam_only(url)?;
        let body = fields
            .iter()
            .map(|(k, v)| format!("{}={}", enc(k), enc(v)))
            .collect::<Vec<_>>()
            .join("&");
        let resp = self
            .http
            .post(url)
            .header(reqwest::header::COOKIE, self.cookie_header().expose())
            .header(reqwest::header::REFERER, referer)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded; charset=UTF-8",
            )
            .body(body)
            .send()
            .await
            .with_context(|| format!("POST {url} failed"))?;
        note_rejected(&resp);
        let status = resp.status().as_u16();
        Ok((status, resp.text().await.unwrap_or_default()))
    }

    /// vaporust: authenticated POST of a ready body (JSON, multipart) with its content type and
    /// extra headers. Returns status and body text.
    pub async fn post_raw(
        &self,
        url: &str,
        content_type: &str,
        body: Vec<u8>,
        referer: &str,
        headers: &[(&str, &str)],
    ) -> Result<(u16, String)> {
        steam_only(url)?;
        let mut req = self
            .http
            .post(url)
            .header(reqwest::header::COOKIE, self.cookie_header().expose())
            .header(reqwest::header::REFERER, referer)
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .body(body);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let resp = req.send().await.with_context(|| format!("POST {url} failed"))?;
        note_rejected(&resp);
        let status = resp.status().as_u16();
        Ok((status, resp.text().await.unwrap_or_default()))
    }

    /// vaporust: authenticated GET with extra headers (new SSR pages: x-valve-action-type).
    /// Returns status and body text, without the redirect/eligibility handling of `get_text`.
    pub async fn get_raw(&self, url: &str, headers: &[(&str, &str)]) -> Result<(u16, String)> {
        steam_only(url)?;
        let mut req = self.http.get(url).header(reqwest::header::COOKIE, self.cookie_header().expose());
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let resp = req.send().await.with_context(|| format!("GET {url} failed"))?;
        note_rejected(&resp);
        let status = resp.status().as_u16();
        Ok((status, resp.text().await.unwrap_or_default()))
    }

    /// vaporust: unauthenticated PUT of raw bytes with the given headers (upload host).
    pub async fn put_bytes(&self, url: &str, headers: &[(String, String)], body: Vec<u8>) -> Result<u16> {
        let mut req = self.http.put(url).body(body);
        for (k, v) in headers {
            req = req.header(k.as_str(), v.as_str());
        }
        let resp = req.send().await.with_context(|| format!("PUT {url} failed"))?;
        Ok(resp.status().as_u16())
    }

    /// Perform an authenticated GET and return the response body text. Maps Steam's
    /// common failure modes (rate limiting, an expired/invalid session) to clear,
    /// actionable errors.
    pub async fn get_text(&self, url: &str) -> Result<String> {
        let mut resp = self.send_get(url).await?;
        if let Some(check) = eligibility_redirect(&resp) {
            self.pass_eligibility_check(&check?).await?;
            // Retry once with new cookies.
            resp = self.send_get(url).await?;
        }
        for _ in 0..MAX_REDIRECTS {
            let Some(next) =
                redirect_location(&resp).and_then(|l| same_host_target(resp.url(), &l))
            else {
                break;
            };
            resp = self.send_get(&next).await?;
        }
        read_checked(resp).await
    }

    /// Form POST; true when Steam accepted.
    ///
    /// Never retried: it may write.
    pub async fn post_form(&self, url: &str, form: &[(&str, String)]) -> Result<bool> {
        steam_only(url)?;
        let cookie = self.cookie_header();
        // Url encodes the form for us.
        let mut encoded = reqwest::Url::parse("https://form.invalid")?;
        encoded
            .query_pairs_mut()
            .extend_pairs(form)
            // Steam matches it with the cookie.
            .append_pair("sessionid", &self.sessionid);
        let resp = self
            .http
            .post(url)
            .header(reqwest::header::COOKIE, cookie.expose())
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(encoded.query().unwrap_or_default().to_string())
            .send()
            .await
            .context("Steam community request failed")?;
        note_rejected(&resp);
        if redirect_location(&resp).is_some_and(|l| l.contains("/login")) {
            bail!("the Steam web session was rejected");
        }
        Ok(resp.status().is_success())
    }

    /// GET with the current cookies.
    async fn send_get(&self, url: &str) -> Result<reqwest::Response> {
        steam_only(url)?;
        let cookie = self.cookie_header();
        let request = self
            .http
            .get(url)
            .header(reqwest::header::COOKIE, cookie.expose());
        crate::core::net::send_with_retry(&self.http, request).await
    }

    /// Snapshot of the cookie header.
    fn cookie_header(&self) -> crate::core::secret::Secret {
        let guard = self.cookie.lock().unwrap_or_else(|e| e.into_inner());
        guard.expose().into()
    }

    /// Visit check once, keep cookies.
    async fn pass_eligibility_check(&self, check_url: &str) -> Result<()> {
        tracing::debug!("following Steam market eligibility check");
        let resp = self.send_get(check_url).await?;
        note_rejected(&resp);
        if redirect_location(&resp).is_some_and(|l| l.contains("/login")) {
            bail!(
                // vaporust: no command-line hints in a program with windows.
                "the Steam web session was rejected (redirected to login). Try again, \
                 or sign in again."
            );
        }
        let set: Vec<(String, String)> = resp
            .headers()
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .filter_map(parse_set_cookie)
            .collect();
        if set.is_empty() {
            return Err(ineligible_error());
        }
        let mut guard = self.cookie.lock().unwrap_or_else(|e| e.into_inner());
        let merged = merge_cookies(guard.expose(), &set);
        *guard = merged.into();
        Ok(())
    }
}

/// vaporust: Steam did not accept the web login of a request.
static REJECTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// vaporust: true once after a rejected web login: the caller drops its cached token.
pub fn take_rejected() -> bool {
    REJECTED.swap(false, std::sync::atomic::Ordering::Relaxed)
}

fn note_rejected(resp: &reqwest::Response) {
    let login = redirect_location(resp).is_some_and(|l| l.contains("/login"));
    if login || matches!(resp.status().as_u16(), 401 | 403) {
        REJECTED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// A redirect's `Location` header, if any.
fn redirect_location(resp: &reqwest::Response) -> Option<String> {
    if !resp.status().is_redirection() {
        return None;
    }
    resp.headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

/// Absolute eligibility-check URL, if redirected there.
fn eligibility_redirect(resp: &reqwest::Response) -> Option<Result<String>> {
    eligibility_target(resp.url(), &redirect_location(resp)?)
}

/// Check URL, only on Steam over https.
fn eligibility_target(base: &reqwest::Url, location: &str) -> Option<Result<String>> {
    if !location.contains("eligibilitycheck") {
        return None;
    }
    let Ok(url) = base.join(location) else {
        return Some(Err(ineligible_error()));
    };
    let steam_host = matches!(
        url.host_str(),
        Some("steamcommunity.com" | "store.steampowered.com")
    );
    if url.scheme() != "https" || !steam_host {
        tracing::warn!("ignoring eligibility redirect to {url}");
        return Some(Err(ineligible_error()));
    }
    Some(Ok(url.to_string()))
}

/// vaporust: the login cookies leave only for Steam's own sites, and only over https. Addresses come
/// from pages, chat links and settings, so this is checked in one place for every request.
fn steam_only(url: &str) -> Result<()> {
    let ok = reqwest::Url::parse(url).is_ok_and(|u| {
        let host = u.host_str().unwrap_or_default();
        let steam = host == "steamcommunity.com" || host == "steampowered.com" || host.ends_with(".steampowered.com");
        // Tests talk to a local server.
        (u.scheme() == "https" && u.port().is_none() && steam) || (cfg!(test) && host == "127.0.0.1")
    });
    if !ok {
        bail!("not a Steam address, the request was not sent");
    }
    Ok(())
}

/// Redirect hops `get_text` follows.
const MAX_REDIRECTS: usize = 5;

/// Same-host https target, not login.
fn same_host_target(base: &reqwest::Url, location: &str) -> Option<String> {
    if location.contains("eligibilitycheck") {
        return None;
    }
    let url = base.join(location).ok()?;
    let login = url.path().split('/').nth(1) == Some("login");
    (url.scheme() == "https" && url.host_str() == base.host_str() && !login)
        .then(|| url.to_string())
}

/// Typed "market not available" error.
fn ineligible_error() -> anyhow::Error {
    TypedError::new(
        ErrorKind::AccessDenied,
        "this account cannot use the Steam Community Market yet. Steam requires the \
         Steam Guard Mobile Authenticator enabled for 15+ days (and no recent new-device \
         holds) before market and wallet features become available.",
    )
    .into()
}

/// `Set-Cookie` header's name and value.
fn parse_set_cookie(header: &str) -> Option<(String, String)> {
    let pair = header.split(';').next()?.trim();
    let (name, value) = pair.split_once('=')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    Some((name.to_string(), value.trim().to_string()))
}

/// Merge cookies; existing auth cookies win.
fn merge_cookies(existing: &str, new: &[(String, String)]) -> String {
    // Never let the server replace these.
    const KEEP: &[&str] = &["steamLoginSecure", "sessionid"];
    let mut pairs: Vec<(String, String)> = existing
        .split(';')
        .filter_map(|p| {
            let (n, v) = p.trim().split_once('=')?;
            Some((n.to_string(), v.to_string()))
        })
        .collect();
    for (name, value) in new {
        if KEEP.contains(&name.as_str()) {
            continue;
        }
        match pairs.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = value.clone(),
            None => pairs.push((name.clone(), value.clone())),
        }
    }
    pairs
        .iter()
        .map(|(n, v)| format!("{n}={v}"))
        .collect::<Vec<_>>()
        .join("; ")
}

/// Map HTTP status to an error or the body text.
async fn read_checked(resp: reqwest::Response) -> Result<String> {
    note_rejected(&resp);
    let status = resp.status();
    if status.as_u16() == 429 {
        return Err(TypedError::new(
            ErrorKind::RateLimited,
            "Steam is rate-limiting market requests (HTTP 429). Wait a few minutes before \
             trying again — repeated requests during a block extend it.",
        )
        .into());
    }
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(TypedError::new(
            ErrorKind::AuthRequired,
            format!(
                "the Steam web session was rejected (HTTP {}). Try again, or sign in again.",
                status.as_u16()
            ),
        )
        .into());
    }
    if status.is_redirection() {
        let location = resp
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("(unknown)");
        // Steam redirects authenticated-but-ineligible accounts to an eligibility
        // check; an actually-rejected session goes to the login page. Distinguish them.
        if location.contains("eligibilitycheck") {
            return Err(ineligible_error());
        }
        if location.contains("/login") {
            bail!(
                // vaporust: no command-line hints in a program with windows.
                "the Steam web session was rejected (redirected to login). Try again, \
                 or sign in again."
            );
        }
        bail!(
            "the request was redirected unexpectedly (HTTP {} → {location}).",
            status.as_u16()
        );
    }
    resp.text()
        .await
        .context("failed reading the response body")
}

/// A random 24-hex-character `sessionid` token.
fn random_sessionid() -> String {
    use rand::RngExt;
    let mut rng = rand::rng();
    (0..24)
        .map(|_| char::from_digit(rng.random_range(0..16), 16).unwrap())
        .collect()
}

#[cfg(test)]
mod tests;
