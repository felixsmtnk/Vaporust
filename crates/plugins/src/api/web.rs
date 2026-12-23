//! Web requests: `http_get`, `http_post`, `http_request`, `http_fetch`, `http_cancel`. The answer comes
//! to `on_http`. Only https, only to the sites in plugin.toml, and none of them on this computer or its
//! network: the program checks that again when the name is looked up.

use super::{Map, Res, api, cut, to_json, within_a_minute};
use crate::Permission;
use crate::host::{Host, Request, Shared};
use rhai::Engine;
use std::time::Instant;
use url::{Host as Site, Url};

/// Web requests that may wait for an answer at once.
pub(crate) const MAX_WAITING: usize = 8;
const MAX_PER_MINUTE: usize = 30;
/// Seconds a request may take.
pub const MAX_TIMEOUT: u64 = 20;
/// Characters in what is sent.
const MAX_BODY: usize = 256 * 1024;
const MAX_HEADERS: usize = 16;
/// Headers that decide where a request goes and where it ends are not a script's business: with "Host"
/// it would reach other sites of the same server.
const OWN_HEADERS: [&str; 5] = ["host", "content-length", "transfer-encoding", "connection", "upgrade"];

/// The address, if it is on one of these sites.
pub fn site_allowed(url: &str, sites: &[String]) -> Result<Url, String> {
    let url = Url::parse(url).map_err(|e| format!("bad address: {e}"))?;
    if url.scheme() != "https" {
        return Err("only https:// addresses are allowed".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("no user name in an address".into());
    }
    // Addresses in numbers have no name to allow; "2130706433" and "0x7f.1" are such numbers too.
    let Some(Site::Domain(name)) = url.host() else { return Err("a site needs a name, not a number".into()) };
    let name = name.trim_end_matches('.');
    if name == "localhost" || [".localhost", ".local", ".internal"].iter().any(|end| name.ends_with(end)) {
        return Err(format!("'{name}' is on your own computer or network"));
    }
    let allowed = sites.iter().any(|s| match s.strip_prefix("*.") {
        Some(base) => name.strip_suffix(base).is_some_and(|sub| sub.is_empty() || sub.ends_with('.')),
        None => name == s,
    });
    if allowed { Ok(url) } else { Err(format!("'{name}' isn't in this plugin's hosts")) }
}

fn ask(h: &mut Host, method: &str, url: &str, body: &str, headers: Map, timeout: u64) -> Res<String> {
    h.need(Permission::Network)?;
    let method = method.to_ascii_uppercase();
    if !["GET", "POST", "PUT", "PATCH", "DELETE"].contains(&method.as_str()) {
        return Err(format!("unknown method '{method}'").into());
    }
    let url = site_allowed(url, &h.sites)?;
    if let Some(name) = headers.keys().find(|k| OWN_HEADERS.iter().any(|o| k.eq_ignore_ascii_case(o))) {
        return Err(format!("the header '{name}' can't be set").into());
    }
    if h.in_flight.len() >= MAX_WAITING {
        return Err(format!("too many requests at once: at most {MAX_WAITING} waiting for an answer").into());
    }
    while h.request_times.front().is_some_and(|t| !within_a_minute(t)) {
        h.request_times.pop_front();
    }
    if h.request_times.len() >= MAX_PER_MINUTE {
        return Err(format!("too many requests: at most {MAX_PER_MINUTE} a minute").into());
    }
    let id = h.last_request + 1;
    let headers = headers.into_iter().take(MAX_HEADERS).map(|(k, v)| (k.to_string(), v.to_string())).collect();
    h.act(Request::Http { id, method, url, body: cut(body, MAX_BODY), headers, timeout })?;
    h.last_request = id;
    h.in_flight.insert(id);
    h.request_times.push_back(Instant::now());
    Ok(id.to_string())
}

pub(crate) fn register(e: &mut Engine, host: &Shared) {
    api! { e, host;
        "http_get" = |h, url: &str| -> String { ask(h, "GET", url, "", Map::new(), MAX_TIMEOUT) }
        "http_post" = |h, url: &str, body: &str| -> String { ask(h, "POST", url, body, Map::new(), MAX_TIMEOUT) }
        "http_request" = |h, method: &str, url: &str, body: &str, headers: Map| -> String { ask(h, method, url, body, headers, MAX_TIMEOUT) }
        // `#{url, method, body or json, headers, timeout}`: all but the url may be missing.
        "http_fetch" = |h, how: Map| -> String {
            let text = |k: &str| how.get(k).filter(|v| !v.is_unit()).map(|v| v.to_string());
            let url = text("url").ok_or("http_fetch needs a url")?;
            let mut headers = how.get("headers").and_then(|v| v.clone().try_cast::<Map>()).unwrap_or_default();
            let json = how.get("json").filter(|v| !v.is_unit()).map(|v| to_json(v).to_string());
            if json.is_some() && !headers.keys().any(|k| k.eq_ignore_ascii_case("content-type")) {
                headers.insert("Content-Type".into(), "application/json".into());
            }
            let body = json.or_else(|| text("body")).unwrap_or_default();
            let method = text("method").unwrap_or_else(|| if body.is_empty() { "GET" } else { "POST" }.into());
            let timeout = how.get("timeout").and_then(|v| v.as_int().ok()).map_or(MAX_TIMEOUT, |t| t.clamp(1, MAX_TIMEOUT as i64) as u64);
            ask(h, &method, &url, &body, headers, timeout)
        }
        // The answer is dropped when it comes; the request itself is short.
        "http_cancel"[Network] = |h, id: &str| -> bool { Ok(id.parse().is_ok_and(|id| h.in_flight.remove(&id))) }
    }
}
