//! Saves in Steam's cloud: the list, and making the two copies the same without losing progress.

use super::cloud_paths::SavePaths;
use super::*;
use crate::core::atomic::write_atomic;
use crate::core::net::http_client;
use reqwest::RequestBuilder;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::io::Read;
use steam_vent_proto::steammessages_cloud_steamclient::{
    CCloud_ClientBeginFileUpload_Request, CCloud_ClientCommitFileUpload_Request, CCloud_ClientFileDownload_Request,
    CCloud_EnumerateUserFiles_Request, ClientCloudFileUploadBlockDetails,
};

/// Steam does not keep larger files.
const LARGEST: u64 = 1 << 30;

#[derive(Debug, Clone, Default)]
pub struct CloudSave {
    /// A place and a path, see `SavePaths`.
    pub name: String,
    pub time: u64,
    pub size: u64,
    /// SHA-1 in hex; Steam may not tell it.
    pub sha: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncDirection {
    Down,
    Up,
    Both,
}

/// What to do with a save that was changed both here and in the cloud.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnConflict {
    /// Leave both and tell.
    Ask,
    TakeCloud,
    TakeLocal,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SyncReport {
    pub downloaded: usize,
    pub uploaded: usize,
    /// The name, the size here, the size in the cloud.
    pub conflicts: Vec<(String, u64, u64)>,
    /// Saves whose place this PC does not have.
    pub skipped: usize,
    pub failed: Vec<String>,
}

/// A save when the two copies were last the same. Kept on the disk: without it nobody can tell which one
/// was changed since.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Agreed {
    hash: String,
    timestamp: u64,
    size: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Memory {
    #[serde(default)]
    files: HashMap<String, Agreed>,
}

impl Memory {
    fn file(app: u32) -> Result<PathBuf> {
        Ok(crate::core::config::config_dir()?.join("cloud_sync").join(format!("{app}.json")))
    }

    /// Lost or damaged: every difference is a conflict then, and the user is asked.
    fn load(app: u32) -> Self {
        let raw = Self::file(app).ok().and_then(|path| std::fs::read(path).ok());
        raw.and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default()
    }

    fn save(&self, app: u32) -> Result<()> {
        write_atomic(&Self::file(app)?, &serde_json::to_vec_pretty(self)?)
    }
}

/// The file on this PC.
fn read_local(path: &Path) -> Result<Option<Agreed>> {
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        // Not the same as "no file": the copy of the cloud would replace it.
        Err(e) => return Err(e).with_context(|| format!("{} cannot be read", path.display())),
    };
    let about = file.metadata()?;
    let mut sha = Sha1::new();
    let mut part = vec![0; 64 << 10];
    loop {
        match file.read(&mut part)? {
            0 => break,
            n => sha.update(&part[..n]),
        }
    }
    let timestamp = about.modified().ok().and_then(crate::core::time::unix_secs).unwrap_or(0);
    Ok(Some(Agreed { hash: hex::encode(sha.finalize()), timestamp, size: about.len() }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    Same,
    Download,
    Upload,
    /// It was deleted from the cloud on another PC.
    GoneFromCloud,
    Conflict,
}

fn plan(agreed: Option<&Agreed>, here: Option<&Agreed>, cloud: Option<&CloudSave>) -> Plan {
    let (here, cloud) = match (here, cloud) {
        (Some(here), Some(cloud)) => (here, cloud),
        (Some(here), None) if agreed.is_some_and(|a| a.hash == here.hash) => return Plan::GoneFromCloud,
        (Some(_), None) => return Plan::Upload,
        (None, Some(_)) => return Plan::Download,
        (None, None) => return Plan::Same,
    };
    // Without a hash the size and the time have to tell.
    let is_cloud = |a: &Agreed| match &cloud.sha {
        Some(sha) => a.hash.eq_ignore_ascii_case(sha),
        None => (a.size, a.timestamp) == (cloud.size, cloud.time),
    };
    if is_cloud(here) {
        return Plan::Same;
    }
    match (agreed.is_some_and(|a| a.hash == here.hash), agreed.is_some_and(is_cloud)) {
        (true, true) => Plan::Same,
        (true, false) => Plan::Download,
        (false, true) => Plan::Upload,
        (false, false) => Plan::Conflict,
    }
}

impl SteamClient {
    /// All saves of a game in the cloud.
    pub async fn cloud_saves(&self, app: u32) -> Result<Vec<CloudSave>> {
        let mut out = Vec::new();
        loop {
            let mut request = CCloud_EnumerateUserFiles_Request::new();
            request.set_appid(app);
            request.set_extended_details(true);
            request.set_start_index(out.len() as u32);
            request.set_count(500);
            let page = self.require_connection()?.service_method(request).await.context("Steam did not show the saves")?;
            let (all, more) = (page.total_files() as usize, !page.files.is_empty());
            out.extend(page.files.into_iter().map(|f| CloudSave {
                name: f.filename().to_string(),
                time: f.timestamp(),
                size: f.file_size().into(),
                sha: Some(f.file_sha().trim().to_ascii_lowercase()).filter(|s| !s.is_empty()),
            }));
            if !more || out.len() >= all {
                return Ok(out);
            }
        }
    }

    /// Make the saves here and in the cloud the same. What changed on one side only goes to the other;
    /// what changed on both is a conflict, as picking one could throw away progress.
    pub async fn sync_saves(&self, app: u32, paths: &SavePaths, direction: SyncDirection, on_conflict: OnConflict) -> Result<SyncReport> {
        let cloud = self.cloud_saves(app).await?;
        let mut report = SyncReport::default();
        let mut saves: Vec<(String, PathBuf, Option<CloudSave>)> = Vec::new();
        for save in cloud {
            match paths.resolve(&save.name) {
                Ok(path) => saves.push((save.name.clone(), path, Some(save))),
                Err(e) => {
                    tracing::warn!("a save was skipped: {e:#}");
                    report.skipped += 1;
                }
            }
        }
        let of_rules = {
            let paths = paths.clone();
            tokio::task::spawn_blocking(move || paths.local_saves()).await?
        };
        for (name, path) in of_rules {
            // Windows sees no difference between "Save" and "save": it is the same file.
            if saves.iter().all(|(known, _, _)| known.to_lowercase() != name.to_lowercase()) {
                saves.push((name, path, None));
            }
        }

        let mut memory = Memory::load(app);
        for (name, path, cloud) in &saves {
            let done = self.sync_one(app, name, path, cloud.as_ref(), (direction, on_conflict), &mut memory, &mut report).await;
            if let Err(e) = done {
                report.failed.push(format!("{name}: {e:#}"));
            }
        }
        // Gone from both sides: if it comes back, it is a new save.
        let known: HashSet<&str> = saves.iter().map(|(name, _, _)| name.as_str()).collect();
        memory.files.retain(|name, _| known.contains(name.as_str()) || paths.resolve(name).is_ok_and(|p| p.exists()));
        memory.save(app)?;
        Ok(report)
    }

    async fn sync_one(
        &self,
        app: u32,
        name: &str,
        path: &Path,
        cloud: Option<&CloudSave>,
        (direction, on_conflict): (SyncDirection, OnConflict),
        memory: &mut Memory,
        report: &mut SyncReport,
    ) -> Result<()> {
        let here = local(path).await?;
        let agreed = memory.files.get(name);
        let mut plan = plan(agreed, here.as_ref(), cloud);
        plan = match (plan, on_conflict) {
            (Plan::Conflict, OnConflict::TakeCloud) => Plan::Download,
            (Plan::Conflict | Plan::GoneFromCloud, OnConflict::TakeLocal) => Plan::Upload,
            // Without a decision of the user only the chosen direction works.
            (Plan::Download, _) if direction == SyncDirection::Up => return Ok(()),
            (Plan::Upload, _) if direction == SyncDirection::Down => return Ok(()),
            (plan, _) => plan,
        };
        match (plan, here, cloud) {
            (Plan::Download, here, Some(cloud)) => {
                let data = self.download_save(app, cloud).await?;
                // The game may have been saving meanwhile.
                if local(path).await? != here {
                    bail!("it was changed during the download, try again");
                }
                let (file, time) = (path.to_path_buf(), cloud.time);
                let written = tokio::task::spawn_blocking(move || {
                    write_atomic(&file, &data)?;
                    // The same time as in the cloud, or Steam would take it for a newer one.
                    let time = std::time::UNIX_EPOCH + Duration::from_secs(time);
                    std::fs::File::options().write(true).open(&file)?.set_modified(time)?;
                    read_local(&file)
                });
                memory.files.insert(name.to_string(), written.await??.context("the file is gone")?);
                report.downloaded += 1;
            }
            (Plan::Upload, Some(_), _) => {
                let sent = self.upload_save(app, name, path).await?;
                memory.files.insert(name.to_string(), sent);
                report.uploaded += 1;
            }
            (Plan::Same, Some(here), Some(_)) => {
                memory.files.insert(name.to_string(), here);
            }
            (Plan::Conflict, Some(here), Some(cloud)) => report.conflicts.push((name.to_string(), here.size, cloud.size)),
            _ => {}
        }
        Ok(())
    }

    async fn download_save(&self, app: u32, save: &CloudSave) -> Result<Vec<u8>> {
        let http = web()?;
        repeat(|| async {
            // The address works for a short time only, so each try asks for a new one.
            let mut request = CCloud_ClientFileDownload_Request::new();
            request.set_appid(app);
            request.set_filename(save.name.clone());
            let at = self.require_connection()?.service_method(request).await.context("Steam did not give the save")?;
            let headers = at.request_headers.iter().map(|h| (h.name(), h.value()));
            let answer = send(with_headers(http.get(address(at.url_host(), at.url_path())?), headers)).await?;
            let told = if at.file_size() > 0 { at.file_size() } else { at.raw_file_size() };
            let limit = if told == 0 { LARGEST } else { u64::from(told) + (64 << 10) };
            unpack(read(answer, limit.min(LARGEST)).await?, at.raw_file_size(), save.sha.as_deref())
        })
        .await
    }

    /// Returns what was sent.
    async fn upload_save(&self, app: u32, name: &str, path: &Path) -> Result<Agreed> {
        let connection = self.require_connection()?;
        let about = tokio::fs::metadata(path).await?;
        if about.len() > LARGEST {
            bail!("the file is too large for the cloud");
        }
        let time = about.modified().ok().and_then(crate::core::time::unix_secs).unwrap_or(0);
        let data = tokio::fs::read(path).await?;
        let sha = Sha1::digest(&data).to_vec();
        let sent = Agreed { hash: hex::encode(&sha), timestamp: time, size: data.len() as u64 };

        let mut request = CCloud_ClientBeginFileUpload_Request::new();
        request.set_appid(app);
        request.set_filename(name.to_string());
        request.set_file_size(data.len() as u32);
        request.set_raw_file_size(data.len() as u32);
        request.set_file_sha(sha.clone());
        request.set_time_stamp(time);
        let begun = connection.service_method(request).await.context("Steam does not take the save")?;
        let blocks = send_blocks(&data, &begun.block_requests).await;

        // A failure is told too, or Steam waits for the rest of the file.
        let mut request = CCloud_ClientCommitFileUpload_Request::new();
        request.set_appid(app);
        request.set_filename(name.to_string());
        request.set_file_sha(sha);
        request.set_transfer_succeeded(blocks.is_ok());
        let kept = connection.service_method(request).await;
        blocks?;
        if !kept.context("Steam did not keep the save")?.file_committed() {
            bail!("Steam did not keep the save");
        }
        Ok(sent)
    }
}

async fn local(path: &Path) -> Result<Option<Agreed>> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || read_local(&path)).await?
}

async fn send_blocks(data: &[u8], blocks: &[ClientCloudFileUploadBlockDetails]) -> Result<()> {
    let http = web()?;
    for block in blocks {
        let part = if block.has_explicit_body_data() {
            block.explicit_body_data().to_vec()
        } else {
            part_of(data, block.block_offset(), block.has_block_length().then(|| block.block_length()))?.to_vec()
        };
        let url = address(block.url_host(), block.url_path())?;
        // Slow lines get more time: at least 32 KB/s.
        let time = Duration::from_secs((part.len() as u64 / (32 << 10)).max(60));
        repeat(|| async {
            let request = if block.http_method() == 2 { http.post(&url) } else { http.put(&url) };
            let headers = block.request_headers.iter().map(|h| (h.name(), h.value()));
            send(with_headers(request, headers).timeout(time).body(part.clone())).await.map(drop)
        })
        .await?;
    }
    Ok(())
}

/// The part Steam asks for. Anything outside the file is an error: a wrong part would spoil the save.
fn part_of(data: &[u8], offset: u64, length: Option<u32>) -> Result<&[u8]> {
    let start = usize::try_from(offset).ok().filter(|s| *s <= data.len()).context("Steam asked for a part the save does not have")?;
    let end = length.map_or(data.len(), |l| start.saturating_add(l as usize).min(data.len()));
    Ok(&data[start..end])
}

/// For large files: the time of the whole request is set where the size is known.
fn web() -> Result<reqwest::Client> {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    let client = http_client(Duration::from_secs(600))?;
    Ok(CLIENT.get_or_init(|| client).clone())
}

/// Always over https, whatever Steam's answer allows.
fn address(host: &str, path: &str) -> Result<String> {
    let url = reqwest::Url::parse(&format!("https://{host}{path}")).ok();
    let plain = url.is_some_and(|u| u.host_str() == Some(host.to_ascii_lowercase().as_str()) && path.starts_with('/'));
    if plain { Ok(format!("https://{host}{path}")) } else { bail!("Steam gave no address for the save") }
}

fn with_headers<'a>(request: RequestBuilder, headers: impl Iterator<Item = (&'a str, &'a str)>) -> RequestBuilder {
    headers.filter(|(name, _)| !name.is_empty()).fold(request, |r, (name, value)| r.header(name, value))
}

/// The address is a key to the file, so it does not get into errors.
async fn send(request: RequestBuilder) -> Result<reqwest::Response> {
    let answer = request.send().await.and_then(|r| r.error_for_status());
    answer.map_err(|e| e.without_url()).context("the transfer failed")
}

async fn read(mut answer: reqwest::Response, limit: u64) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(part) = answer.chunk().await.map_err(|e| e.without_url()).context("the transfer broke off")? {
        if (out.len() + part.len()) as u64 > limit {
            bail!("the save is larger than Steam told");
        }
        out.extend_from_slice(&part);
    }
    Ok(out)
}

/// Try again when it may help: the network failed or the server is busy.
async fn repeat<T, F: Future<Output = Result<T>>>(mut work: impl FnMut() -> F) -> Result<T> {
    let mut wait = Duration::from_secs(if cfg!(test) { 0 } else { 2 });
    for _ in 0..3 {
        match work().await {
            Err(e) if may_pass(&e) => {
                tracing::debug!("a save: {e:#}, trying again");
                tokio::time::sleep(wait).await;
                wait *= 2;
            }
            done => return done,
        }
    }
    work().await
}

fn may_pass(e: &anyhow::Error) -> bool {
    e.chain().find_map(|cause| cause.downcast_ref::<reqwest::Error>()).is_some_and(|e| match e.status() {
        Some(status) => status.as_u16() == 429 || status.is_server_error(),
        None => e.is_timeout() || e.is_connect() || e.is_body() || e.is_decode() || e.is_request(),
    })
}

/// Steam sends most files packed as a zip with one file inside. The hash is that of the real one: a save
/// that does not fit it is never written, or the next sync would send the damaged copy to the cloud.
fn unpack(body: Vec<u8>, real_size: u32, sha: Option<&str>) -> Result<Vec<u8>> {
    let good = |data: &[u8]| match sha {
        Some(sha) => hex::encode(Sha1::digest(data)).eq_ignore_ascii_case(sha),
        None => real_size == 0 || data.len() as u64 == u64::from(real_size),
    };
    if good(&body) {
        return Ok(body);
    }
    let limit = if real_size == 0 { LARGEST } else { real_size.into() };
    let inner = || -> Option<Vec<u8>> {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&body)).ok()?;
        let mut out = Vec::new();
        zip.by_index(0).ok()?.take(limit + 1).read_to_end(&mut out).ok()?;
        Some(out)
    };
    inner().filter(|data| good(data)).context("the save came damaged")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hash: &str, time: u64) -> Agreed {
        Agreed { hash: hash.into(), timestamp: time, size: 1 }
    }

    fn cloud(sha: Option<&str>, time: u64) -> CloudSave {
        CloudSave { name: "x".into(), time, size: 1, sha: sha.map(str::to_string) }
    }

    #[test]
    fn plans() {
        let (a, b, c) = (at("a", 1), at("b", 2), at("c", 3));
        let of = |sha| cloud(Some(sha), 1);
        for (agreed, here, cloud, expected) in [
            (None, Some(&a), Some(of("A")), Plan::Same),
            (None, Some(&a), Some(of("b")), Plan::Conflict),
            (Some(&a), Some(&a), Some(of("b")), Plan::Download),
            (Some(&a), Some(&b), Some(of("a")), Plan::Upload),
            (Some(&a), Some(&b), Some(of("c")), Plan::Conflict),
            (Some(&a), Some(&b), Some(of("b")), Plan::Same),
            (Some(&a), Some(&a), None, Plan::GoneFromCloud),
            (Some(&a), Some(&c), None, Plan::Upload),
            (None, Some(&a), None, Plan::Upload),
            (Some(&a), None, Some(of("a")), Plan::Download),
            (Some(&a), None, None, Plan::Same),
            // Steam told no hash.
            (None, Some(&a), Some(cloud(None, 1)), Plan::Same),
            (None, Some(&a), Some(cloud(None, 5)), Plan::Conflict),
            (Some(&a), Some(&a), Some(cloud(None, 5)), Plan::Download),
            (Some(&a), Some(&b), Some(cloud(None, 1)), Plan::Upload),
        ] {
            assert_eq!(plan(agreed, here, cloud.as_ref()), expected, "{agreed:?} {here:?} {cloud:?}");
        }
    }

    fn zipped(data: &[u8]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file("z", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut zip, data).unwrap();
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn only_the_real_save_is_taken() {
        let save = b"save".repeat(100);
        let sha = hex::encode(Sha1::digest(&save));
        for body in [save.clone(), zipped(&save)] {
            assert_eq!(unpack(body.clone(), 400, Some(&sha)).unwrap(), save);
            assert_eq!(unpack(body, 400, None).unwrap(), save);
        }
        // A save that is a zip itself stays one.
        let own = zipped(b"inside");
        let sha_own = hex::encode(Sha1::digest(&own));
        assert_eq!(unpack(own.clone(), own.len() as u32, Some(&sha_own)).unwrap(), own);
        assert!(unpack(b"cut".to_vec(), 400, Some(&sha)).is_err());
        assert!(unpack(zipped(b"other"), 400, Some(&sha)).is_err());
        assert!(unpack(zipped(&save), 10, None).is_err());
    }

    #[test]
    fn parts_and_addresses() {
        assert_eq!(part_of(b"abcdef", 2, Some(3)).unwrap(), b"cde");
        assert_eq!(part_of(b"abcdef", 4, Some(9)).unwrap(), b"ef");
        assert_eq!((part_of(b"abc", 0, None).unwrap(), part_of(b"", 0, Some(0)).unwrap()), (&b"abc"[..], &b""[..]));
        assert!(part_of(b"abc", 4, None).is_err());
        assert_eq!(address("cloud.example", "/x?a=1").unwrap(), "https://cloud.example/x?a=1");
        for (host, path) in [("", "/x"), ("a@b", "/x"), ("a", "x"), ("a", ""), ("a/b", "/x")] {
            assert!(address(host, path).is_err(), "{host} {path}");
        }
    }

    #[test]
    fn a_file_on_the_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("save");
        assert_eq!(read_local(&path).unwrap(), None);
        std::fs::write(&path, "abc").unwrap();
        let found = read_local(&path).unwrap().unwrap();
        assert_eq!((found.hash.as_str(), found.size), ("a9993e364706816aba3e25717850c26c9cd0d89d", 3));
        assert!(read_local(dir.path()).is_err());
    }

    #[tokio::test]
    async fn tries_and_limits() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/?key=SECRET", listener.local_addr().unwrap());
        tokio::spawn(async move {
            for status in ["503 Busy", "200 OK", "404 None", "200 OK"] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let _ = socket.read(&mut [0; 2048]).await;
                let answer = format!("HTTP/1.1 {status}\r\nConnection: close\r\n\r\n0123456789");
                socket.write_all(answer.as_bytes()).await.unwrap();
                socket.shutdown().await.ok();
            }
        });
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let get = |limit| {
            let (http, url) = (&http, &url);
            repeat(move || async move { read(send(http.get(url)).await?, limit).await })
        };
        assert_eq!(get(10).await.unwrap(), b"0123456789");
        let e = get(10).await.unwrap_err();
        assert!(!format!("{e:?}").contains("SECRET") && format!("{e:#}").contains("404"), "{e:#}");
        assert!(get(9).await.is_err());
    }
}
