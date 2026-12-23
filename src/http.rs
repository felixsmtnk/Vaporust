//! One HTTP client for all of Vaporust's own requests: pictures, covers, updates, plugins, ISteamHTTP
//! of games. The client is shared, so connections to the same server are reused (hundreds of covers
//! come over a few connections) and the proxy from the settings, socks5 included, works everywhere.
//!
//! Ordinary requests reach only public addresses: the address is checked as text and once more after
//! DNS, so a picture link in a chat cannot make Vaporust poke the router or a local program.
//! The functions block: they are called from background threads.

use std::net::{IpAddr, SocketAddr};
use std::sync::LazyLock;
use std::time::Duration;

/// Drives the connections; callers wait in their own threads.
static RT: LazyLock<tokio::runtime::Runtime> =
    LazyLock::new(|| tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("vaporust-http").enable_all().build().expect("http runtime"));

/// Only public addresses, redirects by hand.
static PUBLIC: LazyLock<Result<reqwest::Client, String>> = LazyLock::new(|| {
    builder().redirect(reqwest::redirect::Policy::none()).dns_resolver(PublicDns { proxy: proxy_host() }).build().map_err(|e| e.to_string())
});

/// For games (ISteamHTTP): a game may talk to any server it likes, as it does with Steam.
static GAMES: LazyLock<Result<reqwest::Client, String>> = LazyLock::new(|| builder().redirect(reqwest::redirect::Policy::limited(10)).build().map_err(|e| e.to_string()));

fn builder() -> reqwest::ClientBuilder {
    // The proxy comes from HTTP_PROXY etc., set at start by proxy_env.
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(20))
        .pool_max_idle_per_host(6)
        .pool_idle_timeout(Duration::from_secs(60))
        .user_agent(concat!("Vaporust/", env!("CARGO_PKG_VERSION")))
}

// ---------- Proxy ----------

const PROXY_VARS: [&str; 7] = ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy", "NO_PROXY"];

/// Proxy variables that Vaporust itself added to its environment at start.
static OUR_VARS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();

/// Put the proxy from the settings into the environment (the Steam library and this module read it from there).
/// Called once in main, before any other thread starts.
pub fn proxy_env() {
    let before: Vec<bool> = PROXY_VARS.iter().map(|v| std::env::var_os(v).is_some()).collect();
    steam::core::net::install_proxy_env(&steam::core::config::LauncherConfig::load_blocking().unwrap_or_default().proxy);
    let ours = PROXY_VARS.iter().zip(before).filter(|(v, was)| !was && std::env::var_os(v).is_some()).map(|(v, _)| *v).collect();
    let _ = OUR_VARS.set(ours);
}

/// A command for Steam, a game, a script or Vaporust itself, without the proxy variables Vaporust
/// added for its own requests: the proxy in the settings is not meant for games.
pub fn command(exe: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let mut c = std::process::Command::new(exe);
    for v in OUR_VARS.get().into_iter().flatten() {
        c.env_remove(v);
    }
    c
}

/// Host name of the proxy: it may well be local ("localhost", "router.lan").
fn proxy_host() -> Option<String> {
    PROXY_VARS[..6].iter().find_map(|v| std::env::var(v).ok()).and_then(|p| {
        let p = if p.contains("://") { p } else { format!("http://{p}") };
        url::Url::parse(&p).ok()?.host_str().map(str::to_ascii_lowercase)
    })
}

// ---------- Public addresses ----------

/// DNS that gives only public addresses: a name that points at 127.0.0.1 or 192.168.x.x is refused.
struct PublicDns {
    proxy: Option<String>,
}

impl reqwest::dns::Resolve for PublicDns {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let any = self.proxy.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(name.as_str()));
        Box::pin(async move {
            let found: Vec<SocketAddr> = tokio::net::lookup_host((name.as_str(), 0)).await?.filter(|a| any || public_ip(a.ip())).collect();
            if found.is_empty() {
                return Err("local address".into());
            }
            Ok(Box::new(found.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// Not this computer, not the local network, not a multicast group. 198.18.0.0/15 is allowed: VPN
/// programs answer DNS with addresses from it.
fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            let shared = a == 100 && (64..128).contains(&b); // carrier NAT
            !(v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_multicast() || a == 0 || a >= 240 || shared)
        }
        IpAddr::V6(v6) => {
            // An IPv4 address written as IPv6 (::ffff:127.0.0.1, ::127.0.0.1) is checked as IPv4.
            if v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() {
                return false;
            }
            if let Some(v4) = v6.to_ipv4() {
                return public_ip(IpAddr::V4(v4));
            }
            let s = v6.segments();
            // NAT64: the IPv4 address is in the last 32 bits.
            if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                let [.., a, b, c, d] = v6.octets();
                return public_ip(IpAddr::from([a, b, c, d]));
            }
            !((s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80)
        }
    }
}

/// Is this host safe to fetch from: not this computer and not the local network (a page on the
/// internet must not make Vaporust poke the router).
pub fn public_host(u: &url::Url) -> bool {
    match u.host() {
        Some(url::Host::Domain(d)) => {
            // "localhost." is localhost too: the trailing dot of a full domain name is dropped.
            let d = d.to_ascii_lowercase();
            let d = d.trim_end_matches('.');
            !(d == "localhost" || d.ends_with(".localhost") || d.ends_with(".local") || d.ends_with(".lan") || !d.contains('.'))
        }
        Some(url::Host::Ipv4(ip)) => public_ip(IpAddr::V4(ip)),
        Some(url::Host::Ipv6(ip)) => public_ip(IpAddr::V6(ip)),
        None => false,
    }
}

/// http(s), no login inside the address, a public host.
fn check(u: &url::Url) -> Result<(), String> {
    if !matches!(u.scheme(), "http" | "https") || !u.username().is_empty() || u.password().is_some() {
        return Err("unsupported address".into());
    }
    if !public_host(u) {
        return Err("local address".into());
    }
    Ok(())
}

// ---------- Requests ----------

/// The reason of a failed request, without the address (it may hold a key).
fn reason(e: reqwest::Error) -> String {
    let e = e.without_url();
    let mut out = e.to_string();
    let mut src = std::error::Error::source(&e);
    while let Some(s) = src {
        let t = s.to_string();
        if !out.contains(&t) {
            out.push_str(": ");
            out.push_str(&t);
        }
        src = s.source();
    }
    out
}

/// Read the body in pieces, never keeping more than `max` bytes.
async fn body(mut resp: reqwest::Response, max: usize) -> Result<Vec<u8>, String> {
    if resp.content_length().is_some_and(|n| n > max as u64) {
        return Err("file too large".into());
    }
    let mut out = Vec::new();
    loop {
        let Some(part) = resp.chunk().await.map_err(reason)? else { return Ok(out) };
        if out.len() + part.len() > max {
            return Err("file too large".into());
        }
        out.extend_from_slice(&part);
    }
}

/// A GET that never keeps more than `max` bytes in memory: the download stops as soon as it grows
/// past the limit, or when `keep_going` says no. Redirects are followed by hand (at most 4), and
/// only to public http(s) addresses. Returns the body and its content type.
pub fn get(url: &str, max: usize, keep_going: &dyn Fn() -> bool) -> Result<(Vec<u8>, Option<String>), String> {
    get_with(url, &[], max, keep_going)
}

/// [`get`] with extra request headers (sent only to the first host, not after a redirect elsewhere).
pub fn get_with(url: &str, headers: &[(&str, &str)], max: usize, keep_going: &dyn Fn() -> bool) -> Result<(Vec<u8>, Option<String>), String> {
    let client = PUBLIC.as_ref().map_err(Clone::clone)?;
    let first = url::Url::parse(url).map_err(|e| e.to_string())?;
    // Tests use a local server.
    #[cfg(not(test))]
    check(&first)?;
    let work = async {
        let mut cur = first.clone();
        for _ in 0..5 {
            let mut req = client.get(cur.clone());
            if cur.origin() == first.origin() {
                for (k, v) in headers {
                    req = req.header(*k, *v);
                }
            }
            let resp = req.send().await.map_err(reason)?;
            let status = resp.status();
            let header = |n: &str| resp.headers().get(n).and_then(|v| v.to_str().ok()).map(str::to_owned);
            if status.is_redirection() {
                let next = cur.join(&header("location").ok_or("redirect without an address")?).map_err(|e| e.to_string())?;
                check(&next).map_err(|e| format!("redirect to a {e}"))?;
                cur = next;
                continue;
            }
            if !status.is_success() {
                return Err(format!("HTTP {}", status.as_u16()));
            }
            let mime = header("content-type");
            return Ok((body(resp, max).await?, mime));
        }
        Err("too many redirects".into())
    };
    // Asked often: a server that stopped answering must not hold a download nobody needs.
    let cancelled = async {
        while keep_going() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    RT.block_on(async {
        tokio::select! {
            biased;
            () = cancelled => Err("cancelled".into()),
            r = work => r,
        }
    })
}

/// A request described by a plugin or a game.
pub struct Ask<'a> {
    pub method: &'a str,
    pub url: url::Url,
    pub headers: &'a [(String, String)],
    pub body: Option<Vec<u8>>,
    pub agent: &'a str,
    pub timeout: Duration,
    /// Largest answer.
    pub max: usize,
}

pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

pub enum Fail {
    TimedOut,
    Other(String),
}

/// A plugin's request: public addresses only, no redirects (the next host might not be allowed).
pub fn ask_public(a: Ask) -> Result<Answer, Fail> {
    check(&a.url).map_err(Fail::Other)?;
    ask(&PUBLIC, a)
}

/// A game's request (ISteamHTTP): any server, redirects followed.
pub fn ask_for_game(a: Ask) -> Result<Answer, Fail> {
    ask(&GAMES, a)
}

fn ask(client: &Result<reqwest::Client, String>, a: Ask) -> Result<Answer, Fail> {
    let client = client.as_ref().map_err(|e| Fail::Other(e.clone()))?;
    let method = reqwest::Method::from_bytes(a.method.as_bytes()).map_err(|e| Fail::Other(e.to_string()))?;
    RT.block_on(async {
        let work = async {
            let mut req = client.request(method, a.url).header("User-Agent", a.agent);
            for (k, v) in a.headers {
                req = req.header(k.as_str(), v.as_str());
            }
            if let Some(b) = a.body {
                req = req.body(b);
            }
            let resp = req.send().await.map_err(|e| if e.is_timeout() { Fail::TimedOut } else { Fail::Other(reason(e)) })?;
            let status = resp.status().as_u16();
            let headers = resp.headers().iter().map(|(k, v)| (k.to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned())).collect();
            Ok(Answer { status, headers, body: body(resp, a.max).await.map_err(Fail::Other)? })
        };
        tokio::time::timeout(a.timeout, work).await.unwrap_or(Err(Fail::TimedOut))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn local_hosts_are_not_public() {
        for u in [
            "http://localhost/", "http://127.0.0.1/", "http://192.168.1.1/", "http://10.0.0.5/", "http://router/", "http://[::1]/", "http://nas.local/",
            "http://169.254.1.1/", "http://localhost./", "http://[::ffff:127.0.0.1]/", "http://[::127.0.0.1]/", "http://100.64.0.1/", "http://224.0.0.1/", "http://[ff02::1]/",
            "http://0.0.0.0/", "http://2130706433/", "http://240.0.0.1/", "http://255.255.255.255/", "http://[64:ff9b::192.168.1.1]/", "http://[64:ff9b::7f00:1]/",
        ] {
            assert!(!public_host(&url::Url::parse(u).unwrap()), "{u}");
        }
        for u in ["https://cdn.fastly.steamstatic.com/a.png", "https://8.8.8.8/", "https://100.128.0.1/", "https://[64:ff9b::8.8.8.8]/"] {
            assert!(public_host(&url::Url::parse(u).unwrap()), "{u}");
        }
    }

    /// A name that resolves to this computer is refused after DNS ("localhost" passes no text check
    /// here: the resolver is asked directly).
    #[test]
    fn dns_gives_only_public_addresses() {
        use reqwest::dns::Resolve;
        let name = || "localhost".parse::<reqwest::dns::Name>().unwrap();
        assert!(RT.block_on(PublicDns { proxy: None }.resolve(name())).is_err());
        assert!(RT.block_on(PublicDns { proxy: Some("localhost".into()) }.resolve(name())).is_ok());
    }

    /// A local server that gives `answers`, one per request, and reports the requests it got.
    fn server(answers: Vec<Vec<u8>>) -> (u16, std::sync::mpsc::Receiver<String>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for a in answers {
                let Ok((mut s, _)) = l.accept() else { return };
                let mut b = [0u8; 4096];
                let n = s.read(&mut b).unwrap_or(0);
                let _ = tx.send(String::from_utf8_lossy(&b[..n]).into_owned());
                let _ = s.write_all(&a);
            }
        });
        (port, rx)
    }

    /// An endless body: the download must stop at the limit instead of reading everything.
    #[test]
    fn endless_body_stops_at_limit() {
        let mut a = b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\n\r\n".to_vec();
        a.resize(80 << 20, 0);
        let (port, _rx) = server(vec![a]);
        let r = get(&format!("http://127.0.0.1:{port}/x.png"), 100_000, &|| true);
        assert_eq!(r.unwrap_err(), "file too large");
    }

    /// A server that says nothing: the wait ends when the answer is not needed.
    #[test]
    fn silent_server_is_left() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/x", l.local_addr().unwrap().port());
        let started = std::time::Instant::now();
        assert_eq!(get(&url, 100, &|| started.elapsed().as_millis() < 300).unwrap_err(), "cancelled");
        assert!(started.elapsed().as_secs() < 5);
    }

    #[test]
    fn redirect_to_local_is_refused() {
        let (port, _rx) = server(vec![b"HTTP/1.1 302 Found\r\nLocation: http://192.168.0.1/admin\r\nContent-Length: 0\r\n\r\n".to_vec()]);
        let r = get(&format!("http://127.0.0.1:{port}/x.png"), 100_000, &|| true);
        assert_eq!(r.unwrap_err(), "redirect to a local address");
    }

    #[test]
    fn game_request_keeps_method_headers_and_body() {
        let (port, rx) = server(vec![b"HTTP/1.1 404 Not Found\r\nX-Test: yes\r\nContent-Length: 2\r\n\r\nno".to_vec()]);
        let headers = [("X-One".to_string(), "1".to_string())];
        let ask = Ask {
            method: "POST",
            url: url::Url::parse(&format!("http://127.0.0.1:{port}/p?a=1")).unwrap(),
            headers: &headers,
            body: Some(b"hi".to_vec()),
            agent: "test",
            timeout: Duration::from_secs(5),
            max: 100,
        };
        let Ok(a) = ask_for_game(ask) else { panic!("no answer") };
        assert_eq!((a.status, a.body.as_slice()), (404, b"no".as_slice()));
        assert!(a.headers.iter().any(|(k, v)| k == "x-test" && v == "yes"));
        let req = rx.recv().unwrap().to_ascii_lowercase();
        assert!(req.starts_with("post /p?a=1") && req.contains("x-one: 1") && req.contains("user-agent: test"), "{req}");
        // The same address is refused for a plugin.
        let local = Ask { method: "GET", url: url::Url::parse("http://127.0.0.1/").unwrap(), headers: &[], body: None, agent: "t", timeout: Duration::from_secs(1), max: 1 };
        assert!(matches!(ask_public(local), Err(Fail::Other(_))));
    }
}
