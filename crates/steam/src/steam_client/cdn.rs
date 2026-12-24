//! Steam's content servers: lists of files of depots and the files themselves.

use super::job::Job;
use super::*;
use crate::core::error::{ErrorKind, TypedError, io_kind, message_kind};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use steam_cdn::web_api::content_service::CDNServer;
use steam_cdn::{CDNClient, DepotManifest, RateLimiter};
use steam_vent_proto::steammessages_contentsystem_steamclient::{
    CContentServerDirectory_GetCDNAuthToken_Request, CContentServerDirectory_GetManifestRequestCode_Request,
    CContentServerDirectory_GetServersForSteamPipe_Request,
};

/// How many servers are used at once; the next ones only when these fail.
const TOGETHER: usize = 4;

/// One limit for everything that is downloaded.
static LIMIT: LazyLock<Arc<RateLimiter>> = LazyLock::new(|| Arc::new(RateLimiter::new(0)));

/// Limit the speed, also of a download that goes on. 0 - no limit.
pub fn set_download_limit_now(kbit: u64) {
    LIMIT.set_rate(kbit.saturating_mul(1000) / 8);
}

#[derive(Debug, Clone, PartialEq)]
struct Host {
    /// With a port, if it is not the usual one.
    name: String,
    https: bool,
    /// Asks for a token Steam gives.
    token: bool,
}

impl Host {
    fn new(kind: &str, name: &str, https_support: &str) -> Self {
        Self { name: name.into(), https: matches!(https_support, "mandatory" | "optional"), token: kind == "CDN" }
    }

    fn server(&self, cell_id: u32, auth_token: Option<String>) -> CDNServer {
        let (name, port) = self.name.rsplit_once(':').map_or((self.name.as_str(), None), |(n, p)| (n, p.parse().ok()));
        let port = port.unwrap_or(if self.https { 443 } else { 80 });
        CDNServer {
            r#type: "CDN".into(),
            https: self.https || port == 443,
            host: name.into(),
            vhost: name.into(),
            port,
            cell_id,
            load: 0,
            weighted_load: 0,
            auth_token,
        }
    }
}

/// Access to the content servers during one operation.
#[derive(Clone)]
pub(super) struct Content {
    client: SteamClient,
    /// The least busy first.
    hosts: Arc<Vec<Host>>,
    /// Keys of depots already asked for.
    keys: Arc<std::sync::Mutex<HashMap<u32, [u8; 32]>>>,
}

/// One depot to write.
pub(super) struct Order<'a> {
    pub app: u32,
    pub manifest: &'a DepotManifest,
    pub to: &'a Path,
    /// Read what is on the disk and replace what is wrong.
    pub verify: bool,
    /// Write only these files.
    pub only: Option<Arc<HashSet<String>>>,
}

fn kind(error: &steam_cdn::Error) -> ErrorKind {
    let kind = match error {
        steam_cdn::Error::Io(e) => io_kind(e),
        other => message_kind(&other.to_string()),
    };
    kind.unwrap_or(ErrorKind::Unknown)
}

impl SteamClient {
    pub(super) async fn content(&self) -> Result<Content> {
        let connection = self.require_connection()?;
        let automatic = connection.cell_id();
        let cell = LauncherConfig::load().await.map_or(automatic, |c| c.download_cell(automatic));
        let mut request = CContentServerDirectory_GetServersForSteamPipe_Request::new();
        request.set_cell_id(cell);
        request.set_max_servers(20);
        let reply = connection.service_method(request).await.context("Steam named no content servers")?;
        let mut servers = reply.servers;
        servers.retain(|s| matches!(s.type_(), "SteamCache" | "CDN") && !s.steam_china_only() && !s.use_as_proxy());
        servers.sort_by(|a, b| a.weighted_load().total_cmp(&b.weighted_load()));
        let mut hosts: Vec<Host> = servers.iter().map(|s| Host::new(s.type_(), s.host(), s.https_support())).collect();
        if hosts.iter().any(|h| h.https) {
            hosts.retain(|h| h.https);
        }
        if hosts.is_empty() {
            bail!("Steam named no content servers");
        }
        Ok(Content { client: self.clone(), hosts: Arc::new(hosts), keys: Arc::default() })
    }
}

impl Content {
    pub(super) async fn key(&self, app: u32, depot: u32) -> Result<[u8; 32]> {
        let known = |keys: &std::sync::Mutex<HashMap<_, _>>| keys.lock().unwrap_or_else(|e| e.into_inner()).get(&depot).copied();
        if let Some(key) = known(&self.keys) {
            return Ok(key);
        }
        let key = self.client.depot_key(app, depot).await?;
        self.keys.lock().unwrap_or_else(|e| e.into_inner()).insert(depot, key);
        Ok(key)
    }

    /// The group of servers to use after `failed` groups did not work. None: there are no more.
    async fn servers(&self, app: u32, depot: u32, failed: usize) -> Result<Option<CDNClient>> {
        let connection = self.client.require_connection()?;
        let mut servers = Vec::new();
        for host in self.hosts.iter().skip(failed * TOGETHER).take(TOGETHER) {
            let token = if host.token { self.token(app, depot, &host.name).await } else { None };
            servers.push(host.server(connection.cell_id(), token));
        }
        Ok((!servers.is_empty()).then(|| CDNClient::with_servers(Arc::new(connection.clone()), servers)))
    }

    /// Most servers need none.
    async fn token(&self, app: u32, depot: u32, host: &str) -> Option<String> {
        let mut request = CContentServerDirectory_GetCDNAuthToken_Request::new();
        request.set_app_id(app);
        request.set_depot_id(depot);
        request.set_host_name(host.into());
        let reply = self.client.require_connection().ok()?.service_method(request).await.ok()?;
        Some(reply.token().to_string()).filter(|t| !t.is_empty())
    }

    /// The pass to a manifest; None - Steam gives none, usually because the version is too old.
    pub(super) async fn pass(&self, app: u32, depot: u32, manifest: u64) -> Option<u64> {
        let mut request = CContentServerDirectory_GetManifestRequestCode_Request::new();
        request.set_app_id(app);
        request.set_depot_id(depot);
        request.set_manifest_id(manifest);
        if let Some((branch, key)) = super::private_beta::branch_of(manifest) {
            request.set_app_branch(branch);
            request.set_branch_password_hash(key);
        }
        let reply = self.client.require_connection().ok()?.service_method(request).await.ok()?;
        Some(reply.manifest_request_code()).filter(|&code| code != 0)
    }

    /// The list of files of a depot in one version.
    pub(super) async fn manifest(&self, app: u32, depot: u32, manifest: u64) -> Result<DepotManifest> {
        let key = self.key(app, depot).await?;
        let pass = self.pass(app, depot, manifest).await;
        let mut failed = Vec::new();
        while let Some(cdn) = self.servers(app, depot, failed.len()).await? {
            match cdn.get_manifest(app, depot, manifest, pass, Some(key)).await {
                Ok(read) => return Ok(read),
                Err(e) => failed.push(e),
            }
        }
        let e = Err(failure(depot, failed.pop()));
        if pass.is_none() {
            return e.with_context(|| format!("Steam does not give out version {manifest} of depot {depot}"));
        }
        e
    }

    /// Write a depot. Stops when `halt` is set, and then the result is `Cancelled`.
    pub(super) async fn download(&self, order: Order<'_>, job: &Arc<Job>, halt: &Arc<AtomicBool>) -> Result<()> {
        let depot = order.manifest.depot_id();
        let key = self.key(order.app, depot).await?;
        let start = job.mark();
        let mut failed = Vec::new();
        while let Some(cdn) = self.servers(order.app, depot, failed.len()).await? {
            // The next servers go through the files from the beginning.
            job.rewind(start);
            let mut cdn = cdn.with_rate_limiter(LIMIT.clone());
            if let Some(only) = &order.only {
                cdn = cdn.with_only_files(only.clone());
            }
            let counter = job.clone();
            let progress: steam_cdn::ProgressFn = Arc::new(move |bytes, reused| counter.add(bytes, reused));
            let done = cdn.download_from_manifest(order.manifest, key, order.to, order.verify, Some(halt.clone()), Some(progress)).await;
            // A stopped download ends without an error.
            if halt.load(Relaxed) {
                return Err(cancelled());
            }
            match done {
                Ok(_) => return Ok(()),
                Err(e) => {
                    tracing::warn!("depot {depot}: {e}");
                    let full = kind(&e) == ErrorKind::DiskFull;
                    failed.push(e);
                    if full {
                        break;
                    }
                }
            }
        }
        Err(failure(depot, failed.pop()))
    }
}

/// What is wrong with a depot that no servers gave.
fn failure(depot: u32, last: Option<steam_cdn::Error>) -> anyhow::Error {
    match last {
        Some(e) => TypedError::new(kind(&e), format!("depot {depot}: {e}")).into(),
        None => anyhow!("Steam named no content servers"),
    }
}

pub(super) fn cancelled() -> anyhow::Error {
    TypedError::new(ErrorKind::Cancelled, "the download was stopped").into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_and_their_ports() {
        let of = |name: &str, https: &str| {
            let s = Host::new("SteamCache", name, https).server(5, None);
            (s.host, s.port, s.https)
        };
        assert_eq!(of("cache1.steamcontent.com", "mandatory"), ("cache1.steamcontent.com".into(), 443, true));
        assert_eq!(of("cache1.steamcontent.com", "none"), ("cache1.steamcontent.com".into(), 80, false));
        assert_eq!(of("lan:8080", "none"), ("lan".into(), 8080, false));
        assert_eq!(of("odd:443", ""), ("odd".into(), 443, true));
        assert!(Host::new("CDN", "x", "optional").token && !Host::new("SteamCache", "x", "optional").token);
    }

    #[test]
    fn a_full_disk_is_seen() {
        let full = std::io::Error::from_raw_os_error(112);
        assert_eq!(kind(&steam_cdn::Error::Io(full)), ErrorKind::DiskFull);
        assert_eq!(kind(&steam_cdn::Error::Unexpected("odd".into())), ErrorKind::Unknown);
    }
}
