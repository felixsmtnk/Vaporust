//! Steam's sites as the signed-in user: the store, the community, the market.

use crate::core::error::{ErrorKind, TypedError};
use crate::core::net::{USER_AGENT, send_with_retry};
use crate::core::secret::Secret;
use anyhow::{Context, Result, bail};
use reqwest::header::{CONTENT_TYPE, COOKIE, LOCATION, REFERER, SET_COOKIE};
use reqwest::{RequestBuilder, Response, Url};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Pictures of items: what Steam gives is the end of the address.
pub const ECON_IMAGE_BASE: &str = "https://community.cloudflare.steamstatic.com/economy/image/";

/// Redirects one page may ask for.
const HOPS: usize = 5;

/// No page of Steam comes close to it.
const LONGEST_PAGE: usize = 64 << 20;

/// The cookie the market gives an account it has checked. The only one worth keeping.
const MARKET_PASS: &str = "webTradeEligibility";

/// Steam did not accept the login of a request.
static REJECTED: AtomicBool = AtomicBool::new(false);

/// Whether a login was rejected since the last call: its key is of no use any more.
pub fn take_rejected() -> bool {
    REJECTED.swap(false, Relaxed)
}

#[derive(Clone)]
pub struct WebSession {
    http: reqwest::Client,
    steam_id: u64,
    sessionid: String,
    cookies: Arc<Mutex<Secret>>,
}

impl WebSession {
    /// `token` comes from `SteamClient::web_access_token`. The country decides the prices.
    pub fn new(steam_id: u64, token: &str, country: Option<&str>) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(20))
            // Redirects are followed here, so that the login never goes to another site.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .context("failed to build the web client")?;
        // Any number will do, if the cookie and the form have the same.
        let sessionid = format!("{:024x}", rand::random::<u128>() >> 32);
        let mut cookies = format!("steamLoginSecure={steam_id}%7C%7C{token}; sessionid={sessionid}");
        if let Some(country) = country.filter(|c| c.len() == 2 && c.bytes().all(|b| b.is_ascii_alphabetic())) {
            cookies += &format!("; steamCountry={country}");
        }
        Ok(Self { http, steam_id, sessionid, cookies: Arc::new(Mutex::new(cookies.into())) })
    }

    pub fn steam_id(&self) -> u64 {
        self.steam_id
    }

    /// Goes with every change: Steam compares it with the cookie.
    pub fn sessionid(&self) -> &str {
        &self.sessionid
    }

    /// Send a form. Returns the status and the text of the answer.
    pub async fn post_form_text(&self, url: &str, fields: &[(&str, String)], referer: &str) -> Result<(u16, String)> {
        self.post_raw(url, "application/x-www-form-urlencoded; charset=UTF-8", form(fields).into_bytes(), referer, &[]).await
    }

    /// Send anything of the given type.
    pub async fn post_raw(&self, url: &str, content_type: &str, body: Vec<u8>, referer: &str, headers: &[(&str, &str)]) -> Result<(u16, String)> {
        let url = steam_address(url)?;
        let request = self.http.post(url.clone()).header(REFERER, referer).header(CONTENT_TYPE, content_type).body(body);
        // Never sent twice: the first one may have worked.
        let answer = self.signed(request, headers).send().await;
        status_and_text(&url, answer.map_err(|e| e.without_url().into())).await
    }

    /// Get an answer as it is, errors and redirects too.
    pub async fn get_raw(&self, url: &str, headers: &[(&str, &str)]) -> Result<(u16, String)> {
        let url = steam_address(url)?;
        let answer = self.signed(self.http.get(url.clone()), headers).send().await;
        status_and_text(&url, answer.map_err(|e| e.without_url().into())).await
    }

    fn signed(&self, request: RequestBuilder, headers: &[(&str, &str)]) -> RequestBuilder {
        headers.iter().fold(request.header(COOKIE, self.cookies().expose()), |r, (name, value)| r.header(*name, *value))
    }

    /// Get a page. A page may answer "take these cookies and come again"; the market first sends to a
    /// check of the account.
    pub async fn get_text(&self, url: &str) -> Result<String> {
        let mut url = steam_address(url)?;
        let mut cookies = self.cookies();
        for _ in 0..=HOPS {
            let answer = send_with_retry(&self.http, self.http.get(url.clone()).header(COOKIE, cookies.expose())).await?;
            let Some(next) = redirect(&answer) else {
                note_rejected(&answer);
                return match answer.status().as_u16() {
                    401 | 403 => Err(rejected()),
                    _ => read(answer).await,
                };
            };
            let given: Vec<(String, String)> =
                answer.headers().get_all(SET_COOKIE).iter().filter_map(|v| cookie(v.to_str().ok()?)).collect();
            if let Some(pass) = given.iter().find(|(name, _)| name == MARKET_PASS) {
                let mut own = self.cookies.lock().unwrap_or_else(|e| e.into_inner());
                *own = with_cookies(own.expose(), std::slice::from_ref(pass)).into();
            }
            cookies = with_cookies(cookies.expose(), &given).into();
            url = match same_site(&url, &next) {
                Hop::To(next) => next,
                Hop::Login => {
                    REJECTED.store(true, Relaxed);
                    return Err(rejected());
                }
                Hop::Away => bail!("{} sent the request to another site", url.host_str().unwrap_or("Steam")),
            };
        }
        if url.path().contains("eligibilitycheck") || url.path().starts_with("/market") {
            bail!(TypedError::new(
                ErrorKind::AccessDenied,
                "this account cannot use the market yet: Steam asks for its phone authenticator for 15 days first"
            ));
        }
        bail!("{} redirects without end", url.host_str().unwrap_or("Steam"))
    }

    fn cookies(&self) -> Secret {
        self.cookies.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// The login goes only to Steam's own sites, and only over https. Addresses come from pages, links in
/// chats and settings, so every request passes here.
fn steam_address(url: &str) -> Result<Url> {
    let url = Url::parse(url).context("not an address")?;
    let host = url.host_str().unwrap_or_default();
    let steam = host == "steamcommunity.com" || host == "steampowered.com" || host.ends_with(".steampowered.com");
    // Tests talk to a server of their own.
    if (url.scheme() == "https" && url.port().is_none() && steam) || (cfg!(test) && host == "127.0.0.1") {
        Ok(url)
    } else {
        bail!("not an address of Steam, nothing was sent")
    }
}

fn form(fields: &[(&str, String)]) -> String {
    let mut url = Url::parse("https://steamcommunity.com/").expect("a fixed address");
    url.query_pairs_mut().extend_pairs(fields);
    url.query().unwrap_or_default().to_string()
}

async fn status_and_text(url: &Url, answer: Result<Response>) -> Result<(u16, String)> {
    let answer = answer.with_context(|| format!("request to {} failed", url.host_str().unwrap_or("Steam")))?;
    note_rejected(&answer);
    let status = answer.status().as_u16();
    Ok((status, read(answer).await?))
}

fn redirect(answer: &Response) -> Option<String> {
    let to = answer.headers().get(LOCATION).filter(|_| answer.status().is_redirection())?;
    to.to_str().ok().map(str::to_string)
}

fn note_rejected(answer: &Response) {
    let login = redirect(answer).is_some_and(|to| matches!(same_site(answer.url(), &to), Hop::Login));
    if login || matches!(answer.status().as_u16(), 401 | 403) {
        REJECTED.store(true, Relaxed);
    }
}

fn rejected() -> anyhow::Error {
    TypedError::new(ErrorKind::AuthRequired, "Steam's site did not accept the login. Try again, or sign in again").into()
}

async fn read(mut answer: Response) -> Result<String> {
    let mut body = Vec::new();
    while let Some(part) = answer.chunk().await.map_err(|e| e.without_url()).context("the answer of Steam broke off")? {
        if body.len() + part.len() > LONGEST_PAGE {
            bail!("the answer of Steam is too long");
        }
        body.extend_from_slice(&part);
    }
    Ok(String::from_utf8(body).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
}

#[derive(Debug, PartialEq)]
enum Hop {
    To(Url),
    /// The page to sign in.
    Login,
    Away,
}

fn same_site(from: &Url, to: &str) -> Hop {
    let Ok(to) = from.join(to) else { return Hop::Away };
    if to.path_segments().and_then(|mut p| p.next()) == Some("login") {
        Hop::Login
    } else if to.scheme() == from.scheme() && to.host() == from.host() && to.port() == from.port() {
        Hop::To(to)
    } else {
        Hop::Away
    }
}

/// The name and the value of a `Set-Cookie`.
fn cookie(header: &str) -> Option<(String, String)> {
    let (name, value) = header.split(';').next()?.split_once('=')?;
    let name = name.trim();
    (!name.is_empty()).then(|| (name.to_string(), value.trim().to_string()))
}

/// Add cookies to a list. The login stays ours whatever a page says.
fn with_cookies(list: &str, new: &[(String, String)]) -> String {
    let new = || new.iter().filter(|(name, _)| !matches!(name.as_str(), "steamLoginSecure" | "sessionid"));
    let replaced = |pair: &str| new().any(|(name, _)| pair.split('=').next() == Some(name));
    let kept = list.split("; ").filter(|pair| !replaced(pair)).map(str::to_string);
    kept.chain(new().map(|(name, value)| format!("{name}={value}"))).collect::<Vec<_>>().join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn the_login_stays_at_steam() {
        for good in ["https://steamcommunity.com/market/", "https://store.steampowered.com/", "https://help.steampowered.com/en/"] {
            assert!(steam_address(good).is_ok(), "{good}");
        }
        for bad in [
            "http://steamcommunity.com/",
            "https://steamcommunity.com.evil.example/",
            "https://steamcommunity.com@evil.example/",
            "https://evilsteampowered.com/",
            "https://steamcommunity.com:8443/",
            "file:///c:/x",
            "x",
        ] {
            assert!(steam_address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn redirects_stay_on_the_site() {
        let from = Url::parse("https://steamcommunity.com/profiles/7/").unwrap();
        assert_eq!(same_site(&from, "/id/loginking/"), Hop::To(Url::parse("https://steamcommunity.com/id/loginking/").unwrap()));
        assert_eq!(same_site(&from, "https://steamcommunity.com/login/home/?goto=x"), Hop::Login);
        for away in ["https://store.steampowered.com/", "http://steamcommunity.com/id/x/", "//evil.example/id/x/"] {
            assert_eq!(same_site(&from, away), Hop::Away, "{away}");
        }
    }

    #[test]
    fn cookies_are_joined() {
        assert_eq!(cookie("webTradeEligibility=%7B; path=/; secure"), Some(("webTradeEligibility".into(), "%7B".into())));
        assert_eq!((cookie("none; path=/"), cookie("=x")), (None, None));
        let new = [("steamCountry", "US"), ("sessionid", "evil"), ("steamLoginSecure", "evil"), ("a", "1")].map(|(n, v)| (n.to_string(), v.to_string()));
        assert_eq!(with_cookies("steamLoginSecure=me; sessionid=abc; steamCountry=DE", &new), "steamLoginSecure=me; sessionid=abc; steamCountry=US; a=1");
    }

    #[test]
    fn forms() {
        assert_eq!(form(&[("a b", "1&2=ы".into()), ("c", "\n".into())]), "a+b=1%262%3D%D1%8B&c=%0A");
    }

    /// Answers one after another; what was asked comes back.
    async fn server(answers: Vec<&'static str>) -> (String, tokio::task::JoinHandle<Vec<String>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let asked = tokio::spawn(async move {
            let mut asked = Vec::new();
            for answer in answers {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = vec![0; 8192];
                let n = socket.read(&mut request).await.unwrap();
                asked.push(String::from_utf8_lossy(&request[..n]).into_owned());
                socket.write_all(answer.as_bytes()).await.unwrap();
                socket.shutdown().await.ok();
            }
            asked
        });
        (base, asked)
    }

    #[tokio::test]
    async fn the_check_of_the_market_is_passed_once() {
        let (base, asked) = server(vec![
            "HTTP/1.1 302 Found\r\nLocation: /market/eligibilitycheck/?goto=x\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 302 Found\r\nLocation: /market/\r\nSet-Cookie: webTradeEligibility=ok; path=/\r\nSet-Cookie: other=1\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 4\r\n\r\npage",
            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 4\r\n\r\nmore",
        ])
        .await;
        let web = WebSession::new(7, "token", Some("UA")).unwrap();
        assert_eq!(web.get_text(&format!("{base}/market/")).await.unwrap(), "page");
        assert_eq!(web.get_text(&format!("{base}/market/")).await.unwrap(), "more");
        let asked = asked.await.unwrap();
        assert!(!asked[0].contains("webTradeEligibility") && asked[0].contains("steamLoginSecure=7%7C%7Ctoken; sessionid="));
        assert!(asked[2].contains("webTradeEligibility=ok; other=1"), "{}", asked[2]);
        assert!(asked[3].contains("webTradeEligibility=ok") && !asked[3].contains("other=1"), "{}", asked[3]);
    }

    #[tokio::test]
    async fn a_lost_login_is_told() {
        let (base, asked) = server(vec!["HTTP/1.1 302 Found\r\nLocation: /login/home/\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"]).await;
        let e = WebSession::new(7, "token", None).unwrap().get_text(&format!("{base}/x")).await.unwrap_err();
        assert_eq!(crate::core::error::classify(&e).kind, ErrorKind::AuthRequired);
        assert!(take_rejected() && !take_rejected());
        assert_eq!(asked.await.unwrap().len(), 1);
    }
}
