//! Steam Web API methods with the login token (access_token) - the way the Steam client itself
//! and the site call them: notifications, badges, Steam Points, family. The token lives about a day, we cache it for an hour.

use steam::steam_client::SteamClient;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The token together with the SteamID of the account it was issued for: after a logout or a login into another
/// account someone else's token is never used.
static TOKEN: Mutex<Option<(u64, String, Instant)>> = Mutex::new(None);

/// Forget the token (logout, new login).
pub fn clear_token() {
    *TOKEN.lock().unwrap() = None;
}

fn err<E: std::fmt::Display>(e: E) -> String {
    format!("{e:#}")
}

async fn token(client: &SteamClient) -> Result<String, String> {
    let me = client.steam_id().ok_or_else(|| tr!("Нет входа в Steam.", "Not logged in to Steam.").to_string())?;
    // The site refused the login since then (revoked, expired): a new token, at most once a minute
    // (some pages answer 403 for their own reasons).
    if steam::web::take_rejected() {
        let mut t = TOKEN.lock().unwrap();
        if t.as_ref().is_some_and(|(.., at)| at.elapsed() > Duration::from_secs(60)) {
            *t = None;
        }
    }
    if let Some((id, t, at)) = TOKEN.lock().unwrap().clone() {
        if id == me && at.elapsed() < Duration::from_secs(3600) {
            return Ok(t);
        }
    }
    // Right after login Steam sometimes does not answer in time - a second attempt after 3 s.
    let t = match client.web_access_token().await {
        Ok(t) => t,
        Err(_) => {
            tokio::time::sleep(Duration::from_secs(3)).await;
            client.web_access_token().await.map_err(err)?
        }
    };
    *TOKEN.lock().unwrap() = Some((me, t.clone(), Instant::now()));
    Ok(t)
}

/// GET method: `iface/method/v1` and parameters. The answer is the "response" field.
pub async fn get(client: &SteamClient, method: &str, params: &[(&str, String)]) -> Result<serde_json::Value, String> {
    let t = token(client).await?;
    let http = steam::core::net::steam_web_client().map_err(err)?;
    let mut url = format!("https://api.steampowered.com/{method}/?access_token={t}");
    for (k, v) in params {
        url.push('&');
        url.push_str(k);
        url.push('=');
        url.push_str(&urlenc(v));
    }
    // The URL contains the login key: the URL is removed from the error text (without_url) so the key never shows on screen.
    let resp = http.get(url).send().await.map_err(|e| err(e.without_url()))?;
    let status = resp.status().as_u16();
    if status == 401 || status == 403 {
        *TOKEN.lock().unwrap() = None;
        crate::errlog::write("steam api", &trf!("{method}: вход не принят ({status})", "{method}: login not accepted ({status})"));
        return Err(tr!("Steam не принял вход (войдите заново).", "Steam did not accept the login (log in again).").into());
    }
    if status != 200 {
        crate::errlog::write("steam api", &trf!("{method}: код {status}", "{method}: code {status}"));
        return Err(trf!("Steam ответил кодом {status}.", "Steam answered with code {status}."));
    }
    let v: serde_json::Value = resp.json().await.map_err(|e| err(e.without_url()))?;
    Ok(v.get("response").cloned().unwrap_or(v))
}

/// POST method (actions: mark as read, buy for points and the like).
pub async fn post(client: &SteamClient, method: &str, params: &[(&str, String)]) -> Result<serde_json::Value, String> {
    let t = token(client).await?;
    let http = steam::core::net::steam_web_client().map_err(err)?;
    let mut body = format!("access_token={t}");
    for (k, v) in params {
        body.push('&');
        body.push_str(k);
        body.push('=');
        body.push_str(&urlenc(v));
    }
    let resp = http
        .post(format!("https://api.steampowered.com/{method}/"))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|e| err(e.without_url()))?;
    let status = resp.status().as_u16();
    if status == 401 || status == 403 {
        // The token was revoked: forget it so the next request gets a new one (as get() does).
        *TOKEN.lock().unwrap_or_else(|e| e.into_inner()) = None;
        crate::errlog::write("steam api", &trf!("{method}: вход не принят ({status})", "{method}: login not accepted ({status})"));
        return Err(tr!("Steam не принял вход (войдите заново).", "Steam did not accept the login (log in again).").into());
    }
    if status != 200 {
        return Err(trf!("Steam ответил кодом {status}.", "Steam answered with code {status}."));
    }
    let v: serde_json::Value = resp.json().await.map_err(|e| err(e.without_url()))?;
    Ok(v.get("response").cloned().unwrap_or(v))
}

use crate::util::urlencode as urlenc;

#[cfg(test)]
mod live {
    /// Looks at any read-only method without a rebuild: VAPORUST_ASK is a file with lines
    /// "Interface/Method/v1|name=value&name=value|get" ({me} is the own SteamID), the answers go to
    /// VAPORUST_DUMP/<Method>.json. For exploring only; the files hold account data and stay local.
    #[test]
    #[ignore]
    fn ask_live() {
        let (Ok(list), Ok(dir)) = (std::env::var("VAPORUST_ASK"), std::env::var("VAPORUST_DUMP")) else { return };
        let list = std::fs::read_to_string(list).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let me = c.steam_id().unwrap_or(0).to_string();
            for line in list.lines().filter(|l| l.contains('/')) {
                let line = line.replace("{me}", &me);
                let mut p = line.split('|');
                let (m, args, kind) = (p.next().unwrap_or(""), p.next().unwrap_or(""), p.next().unwrap_or("get"));
                let args: Vec<(&str, String)> = args.split('&').filter_map(|a| a.split_once('=')).map(|(k, v)| (k, v.to_string())).collect();
                let r = if kind == "post" { super::post(&c, m, &args).await } else { super::get(&c, m, &args).await };
                match r {
                    Ok(v) => {
                        let text = serde_json::to_string_pretty(&v).unwrap();
                        println!("{m}: {} bytes", text.len());
                        std::fs::write(format!("{dir}/{}.json", m.split('/').nth(1).unwrap_or("x")), text).unwrap();
                    }
                    Err(e) => println!("{m}: {e}"),
                }
            }
        });
    }

    /// Live test (read only): which Web API methods answer with our token. Prints only
    /// response sizes and keys, no personal data.
    #[test]
    #[ignore]
    fn webapi_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let me = c.steam_id().unwrap_or(0).to_string();
            for (m, p) in [
                ("ISteamNotificationService/GetSteamNotifications/v1", vec![("language", "russian".to_string()), ("include_read", "true".into())]),
                ("IPlayerService/GetBadges/v1", vec![("steamid", me.clone())]),
                ("ILoyaltyRewardsService/GetSummary/v1", vec![("steamid", me.clone())]),
                ("IFamilyGroupsService/GetFamilyGroupForUser/v1", vec![("steamid", me.clone())]),
                ("IPlayerService/GetRecentlyPlayedGames/v1", vec![("steamid", me.clone())]),
            ] {
                match super::get(&c, m, &p).await {
                    Ok(v) => {
                        let keys: Vec<String> = v.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
                        println!("{m}: ok, keys {keys:?}, {} bytes", v.to_string().len());
                    }
                    Err(e) => println!("{m}: {e}"),
                }
            }
        });
    }
}




/// Steam site web session on the cached token (do not beg for a new token on every request:
/// with frequent requests Steam stops issuing them - "Response timed out").
pub async fn web_session(client: &SteamClient) -> Result<steam::web::WebSession, String> {
    let t = token(client).await?;
    let me = client.steam_id().ok_or(tr!("нет входа", "not logged in"))?;
    steam::web::WebSession::new(me, &t, client.ip_country()).map_err(err)
}






#[cfg(test)]
mod page_dump {
    /// VAPORUST_URL=<page> VAPORUST_DUMP=<folder> cargo test page_dump_live -- --ignored: a page of Steam
    /// as the signed-in account sees it, without scripts (they hold tokens), to compare the look.
    #[tokio::test]
    #[ignore]
    async fn page_dump_live() {
        let mut c = steam::steam_client::SteamClient::new();
        c.restore_session().await.unwrap();
        let web = super::web_session(&c).await.unwrap();
        let dir = std::path::PathBuf::from(std::env::var("VAPORUST_DUMP").unwrap());
        for (i, url) in std::env::var("VAPORUST_URL").unwrap().split_whitespace().enumerate() {
            let html = web.get_text(url).await.unwrap();
            let mut out = String::new();
            for (n, part) in html.split("<script").enumerate() {
                out.push_str(if n == 0 { part } else { part.split_once("</script>").map_or("", |p| p.1) });
            }
            std::fs::write(dir.join(format!("page_{i}.html")), out).unwrap();
            // The addresses of the scripts and the page's own code with requests, without anything like a key.
            let js: Vec<String> = html
                .split("<script")
                .skip(1)
                .filter_map(|p| p.split_once("</script>"))
                .filter(|p| p.0.contains("src=") || p.0.contains(".post(") || p.0.contains("ajax"))
                .map(|p| crate::errlog::hide_keys(p.0.trim()))
                .collect();
            std::fs::write(dir.join(format!("page_{i}.js.txt")), js.join("\n")).unwrap();
        }
    }
}
