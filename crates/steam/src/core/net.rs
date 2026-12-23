//! Web requests: the proxy, the client and retries.

use crate::core::config::ProxyConfig;
use crate::core::error::{ErrorKind, TypedError};
use anyhow::Context;
use reqwest::header::HeaderMap;
use std::time::Duration;

/// The variables `reqwest` takes a proxy from.
const PROXY_VARS: [&str; 3] = ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"];

fn set_if_free(names: &[&str], value: Option<&str>) {
    let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else { return };
    // Names of variables ignore case on Windows.
    if names.iter().any(|name| std::env::var_os(name).is_some()) {
        return;
    }
    for name in names {
        // SAFETY: called from `main` before any thread starts, see `install_proxy_env`.
        unsafe { std::env::set_var(name, value) };
    }
}

/// Make every web client of the process use the configured proxy, those inside other crates too.
/// A proxy already set in the environment wins.
///
/// Call it from `main` before any thread starts: changing the environment is not thread-safe.
pub fn install_proxy_env(config: &ProxyConfig) {
    set_if_free(&PROXY_VARS, config.url.as_deref());
    set_if_free(&["NO_PROXY"], config.no_proxy.as_deref());
}

/// Tries of one request, the first included.
const ATTEMPTS: u32 = 3;
/// The longest `Retry-After` worth waiting for.
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// `Retry-After` in seconds; Steam sends no dates here.
fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let value = headers.get("retry-after")?.to_str().ok()?;
    value.trim().parse().ok().map(Duration::from_secs)
}

/// 1 s, then 2 s, plus up to a quarter of a second so that parallel requests spread out.
fn backoff(attempt: u32) -> Duration {
    Duration::from_millis((1000 << (attempt - 1)) + rand::random::<u64>() % 250)
}

/// Send a request. A lost connection, a timeout and 502-504 are tried again; 429 only when Steam
/// says how long to wait, otherwise it is an error at once: more requests make the block longer.
pub async fn send_with_retry(
    client: &reqwest::Client,
    request: reqwest::RequestBuilder,
) -> anyhow::Result<reqwest::Response> {
    let request = request.build().context("failed to build the request")?;
    let host = request.url().host_str().unwrap_or("?").to_string();
    let mut attempt = 1;
    loop {
        let last = attempt == ATTEMPTS;
        let this = request.try_clone().context("a request with a streamed body cannot be repeated")?;
        let wait = match client.execute(this).await {
            Ok(resp) => match resp.status().as_u16() {
                429 => match retry_after(resp.headers()) {
                    Some(wait) if wait <= LONGEST_WAIT && !last => wait,
                    wait => {
                        let text = format!("{host} limits the number of requests (HTTP 429), wait before trying again");
                        return Err(TypedError::new(ErrorKind::RateLimited, text).with_retry_after(wait).into());
                    }
                },
                502..=504 if !last => backoff(attempt),
                _ => return Ok(resp),
            },
            Err(e) if !last && (e.is_timeout() || e.is_connect()) => backoff(attempt),
            // The address may carry a key: it stays out of messages and logs.
            Err(e) => return Err(e.without_url()).with_context(|| format!("request to {host} failed")),
        };
        tracing::debug!("{host}: trying again in {:.1} s", wait.as_secs_f32());
        tokio::time::sleep(wait).await;
        attempt += 1;
    }
}

/// A web client with a time limit for a whole request.
pub fn http_client(timeout: Duration) -> anyhow::Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(timeout)
        .build()
        .context("failed to build the web client")
}

/// How the program calls itself to Steam's sites.
pub const USER_AGENT: &str = "Vaporust";

/// The shared client of Steam's sites: connections stay open between requests.
pub fn steam_web_client() -> anyhow::Result<reqwest::Client> {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    let client = http_client(Duration::from_secs(20))?;
    Ok(CLIENT.get_or_init(|| client).clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Give these answers one after another. Returns the status or the error, and how many were taken.
    async fn ask(answers: &[&str]) -> (anyhow::Result<u16>, usize) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/?key=SECRET", listener.local_addr().unwrap());
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let mut taken = 0;
        let serve = async {
            for answer in answers {
                let (mut socket, _) = listener.accept().await.unwrap();
                taken += 1;
                let _ = socket.read(&mut [0; 2048]).await;
                let answer = format!("HTTP/1.1 {answer}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                socket.write_all(answer.as_bytes()).await.unwrap();
                socket.shutdown().await.ok();
            }
            std::future::pending::<()>().await
        };
        let got = tokio::select! {
            got = send_with_retry(&client, client.get(&url)) => got.map(|r| r.status().as_u16()),
            () = serve => unreachable!(),
        };
        (got, taken)
    }

    #[tokio::test]
    async fn waits_and_tries_again() {
        let started = std::time::Instant::now();
        let (got, taken) = ask(&["429 Busy\r\nRetry-After: 1", "200 OK"]).await;
        assert!((got.unwrap(), taken) == (200, 2) && started.elapsed() >= Duration::from_secs(1));
        let (got, taken) = ask(&["503 Busy", "200 OK"]).await;
        assert_eq!((got.unwrap(), taken), (200, 2));
        let (got, taken) = ask(&["404 None"]).await;
        assert_eq!((got.unwrap(), taken), (404, 1));
    }

    #[tokio::test]
    async fn a_long_wait_is_told() {
        for (answer, wait) in [("429 Busy", None), ("429 Busy\r\nRetry-After: 120", Some(Duration::from_secs(120)))] {
            let (got, taken) = ask(&[answer]).await;
            let found = crate::core::error::classify(&got.unwrap_err());
            assert_eq!((found.kind, found.retry_after, taken), (ErrorKind::RateLimited, wait, 1));
        }
    }
}
