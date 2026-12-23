//! Two builds of a game compared: what the new one changes, and which of its pieces the old one,
//! already on the disk, can give.

use super::cdn::Content;
use super::*;
use crate::core::error::{ErrorKind, TypedError};
use crate::core::paths::confined;
use sha1::{Digest, Sha1};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use steam_cdn::DepotManifest;

/// The app that gives access, the depot and its manifest.
pub(super) type Depot = (u32, u32, u64);
pub(super) type Manifests = HashMap<(u32, u64), DepotManifest>;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) enum Kind {
    #[default]
    File,
    Dir,
    Link,
}

/// One entry of a manifest.
#[derive(Debug, Clone, Default)]
pub(super) struct ListedFile {
    pub path: String,
    pub kind: Kind,
    pub size: u64,
    pub sha: Vec<u8>,
    /// Hash, place and size of each piece.
    pub chunks: Vec<(Vec<u8>, u64, u32)>,
}

fn listing(manifest: &DepotManifest) -> impl Iterator<Item = ListedFile> {
    const DIR: u32 = 64;
    const LINK: u32 = 512;
    manifest.files().iter().map(|f| ListedFile {
        path: f.full_path(),
        kind: match f.flags() {
            flags if flags & DIR != 0 => Kind::Dir,
            flags if flags & LINK != 0 || !f.linktarget().is_empty() => Kind::Link,
            _ => Kind::File,
        },
        size: f.size(),
        sha: f.sha_content(),
        chunks: f.chunks().iter().map(|c| (c.sha(), c.offset(), c.original_size())).collect(),
    })
}

/// The files of both builds.
#[derive(Default)]
pub(super) struct SwitchFiles {
    pub old: Vec<ListedFile>,
    pub new: Vec<ListedFile>,
    /// Of the installed depots that do not change.
    pub kept: Vec<ListedFile>,
    /// Depots of the new build, and unchanged ones, with no list of files, and why.
    pub unknown: HashMap<u32, anyhow::Error>,
    /// A list of the old build is missing.
    pub old_unread: bool,
}

impl SwitchFiles {
    /// Paths only the old build has. None, if some list is missing: any path could be in it.
    pub(super) fn old_only(&self) -> Vec<String> {
        if !self.unknown.is_empty() {
            return Vec::new();
        }
        let used: HashSet<String> = self.new.iter().chain(&self.kept).map(|f| key(&f.path)).collect();
        let old = self.old.iter().filter(|f| f.kind != Kind::Dir && !used.contains(&key(&f.path)));
        old.map(|f| f.path.clone()).collect()
    }
}

/// `path` as Windows compares it.
pub(super) fn key(path: &str) -> String {
    path.replace('/', "\\").to_lowercase()
}

/// What the old build has on the disk.
#[derive(Default)]
pub(super) struct OldContent<'a> {
    /// The content at each old path.
    pub at: HashMap<String, &'a [u8]>,
    /// A file with each piece, and its place there.
    pub chunks: HashMap<&'a [u8], (Arc<Path>, u64)>,
}

impl<'a> OldContent<'a> {
    pub(super) fn index(root: &Path, old: &'a [ListedFile]) -> Self {
        let mut index = Self::default();
        let mut unclear = HashSet::new();
        for f in old.iter().filter(|f| f.kind == Kind::File) {
            // Two depots have the file, each its own: which one is on the disk is not known.
            if index.at.insert(key(&f.path), &f.sha).is_some_and(|other| other != f.sha) {
                unclear.insert(key(&f.path));
            }
            let Some(path) = confined(root, &f.path) else { continue };
            if std::fs::metadata(&path).is_ok_and(|m| m.len() == f.size) {
                let path: Arc<Path> = path.into();
                for (sha, offset, _) in &f.chunks {
                    index.chunks.entry(sha).or_insert_with(|| (path.clone(), *offset));
                }
            }
        }
        index.at.retain(|path, _| !unclear.contains(path));
        index
    }
}

/// The change does not fit on the disk.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct NoRoom {
    pub needed: u64,
    pub free: u64,
}

impl NoRoom {
    pub(super) fn error(self) -> anyhow::Error {
        let mb = |bytes: u64| bytes.div_ceil(1 << 20);
        TypedError::new(ErrorKind::DiskFull, format!("not enough space on the disk: {} MB needed, {} MB free", mb(self.needed), mb(self.free))).into()
    }
}

/// Write to `part` the pieces of `f` that `chunks` or the file at `to` have; the download fills the rest.
/// Returns the bytes found. If none are, no file is made.
pub(super) fn rebuild(part: &Path, to: &Path, f: &ListedFile, chunks: &HashMap<&[u8], (Arc<Path>, u64)>) -> std::io::Result<u64> {
    let mut open = HashMap::new();
    let mut out: Option<File> = None;
    let mut found = 0;
    for (sha, offset, size) in &f.chunks {
        if offset.saturating_add(u64::from(*size)) > f.size {
            continue;
        }
        let old = chunks.get(sha.as_slice()).map(|(path, at)| (&**path, *at));
        let mut sources = old.into_iter().chain([(to, *offset)]);
        let Some(piece) = sources.find_map(|(source, at)| read_chunk(&mut open, source, at, sha, *size)) else { continue };
        let out = match &mut out {
            Some(out) => out,
            None => {
                if let Some(folder) = part.parent() {
                    std::fs::create_dir_all(folder)?;
                }
                let file = File::create(part)?;
                file.set_len(f.size)?;
                out.insert(file)
            }
        };
        out.seek(SeekFrom::Start(*offset))?;
        out.write_all(&piece)?;
        found += u64::from(*size);
    }
    Ok(found)
}

/// The piece at `at` in `source`, if it is really the one with the hash `sha`.
fn read_chunk(open: &mut HashMap<PathBuf, Option<File>>, source: &Path, at: u64, sha: &[u8], size: u32) -> Option<Vec<u8>> {
    // Steam's pieces are about 1 MB; the size comes from the network.
    const MAX: u32 = 64 << 20;
    if size > MAX {
        return None;
    }
    let file = open.entry(source.to_path_buf()).or_insert_with(|| File::open(source).ok()).as_mut()?;
    let mut piece = vec![0; size as usize];
    file.seek(SeekFrom::Start(at)).ok()?;
    file.read_exact(&mut piece).ok()?;
    (Sha1::digest(&piece).as_slice() == sha).then_some(piece)
}

/// Whether the file at `path` is exactly this one.
pub(super) fn is_file(path: &Path, size: u64, sha: &[u8]) -> bool {
    let same = || {
        let mut file = File::open(path)?;
        let (mut hash, mut buf) = (Sha1::new(), vec![0; 1 << 20]);
        loop {
            match file.read(&mut buf)? {
                0 => return std::io::Result::Ok(hash.finalize().as_slice() == sha),
                n => hash.update(&buf[..n]),
            }
        }
    };
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == size) && same().unwrap_or(false)
}

/// The lists of files of both builds. A list that cannot be read goes to `unknown`.
pub(super) async fn switch_files(content: &Content, old: &[Depot], new: &[Depot], kept: &[Depot]) -> Result<(SwitchFiles, Manifests)> {
    // Often a depot is the same in both builds: it is read once.
    let mut sides: HashMap<Depot, [bool; 3]> = HashMap::new();
    for (side, depots) in [old, new, kept].into_iter().enumerate() {
        for depot in depots.iter().copied() {
            sides.entry(depot).or_default()[side] = true;
        }
    }
    let limit = Arc::new(tokio::sync::Semaphore::new(16));
    let mut tasks = tokio::task::JoinSet::new();
    for ((app, depot, manifest), sides) in sides {
        let (content, limit) = (content.clone(), limit.clone());
        tasks.spawn(async move {
            let _permit = limit.acquire_owned().await;
            (sides, depot, manifest, content.manifest(app, depot, manifest).await)
        });
    }
    let (mut files, mut manifests) = (SwitchFiles::default(), Manifests::new());
    while let Some(read) = tasks.join_next().await {
        let ([is_old, is_new, is_kept], depot, id, read) = read?;
        match read {
            Ok(manifest) => {
                for (_, list) in [(is_old, &mut files.old), (is_new, &mut files.new), (is_kept, &mut files.kept)].into_iter().filter(|(is, _)| *is) {
                    list.extend(listing(&manifest));
                }
                if is_new {
                    manifests.insert((depot, id), manifest);
                }
            }
            Err(e) => {
                tracing::warn!("no list of files of depot {depot}: {e:#}");
                files.old_unread |= is_old;
                if is_new || is_kept {
                    files.unknown.insert(depot, e);
                }
            }
        }
    }
    Ok((files, manifests))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A file made of the given pieces.
    pub(crate) fn listed(path: &str, pieces: &[&[u8]]) -> ListedFile {
        let mut chunks = Vec::new();
        let mut at = 0u64;
        for piece in pieces {
            chunks.push((Sha1::digest(piece).to_vec(), at, piece.len() as u32));
            at += piece.len() as u64;
        }
        ListedFile { path: path.into(), size: at, sha: Sha1::digest(pieces.concat()).to_vec(), chunks, ..Default::default() }
    }

    #[test]
    fn what_only_the_old_build_has() {
        let dir = ListedFile { path: "old dir".into(), kind: Kind::Dir, ..Default::default() };
        let mut files = SwitchFiles {
            old: vec![listed("Data\\A.pak", &[b"1"]), listed("data/gone", &[b"2"]), listed("shared", &[b"3"]), dir],
            new: vec![listed("data/a.pak", &[b"4"])],
            kept: vec![listed("SHARED", &[b"3"])],
            ..Default::default()
        };
        assert_eq!(files.old_only(), ["data/gone"]);
        files.unknown.insert(1, anyhow!("denied"));
        assert!(files.old_only().is_empty());
    }

    #[test]
    fn pieces_come_from_moved_places_and_from_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("old.bin"), b"aaaabbbb").unwrap();
        std::fs::write(root.join("new.bin"), b"____dddd").unwrap();
        let old = [listed("old.bin", &[b"aaaa", b"bbbb"])];
        let index = OldContent::index(root, &old);
        let new = listed("new.bin", &[b"bbbb", b"dddd", b"zzzz"]);
        let part = root.join("stage").join("new.bin");
        assert_eq!(rebuild(&part, &root.join("new.bin"), &new, &index.chunks).unwrap(), 8);
        assert_eq!(std::fs::read(&part).unwrap(), b"bbbbdddd\0\0\0\0");
        // Nothing found, nothing made.
        let none = root.join("stage").join("none");
        assert_eq!(rebuild(&none, &root.join("x"), &listed("x", &[b"yyyy"]), &index.chunks).unwrap(), 0);
        assert!(!none.exists());
        // A piece that does not fit into its file, or is too big to be one.
        let mut odd = listed("odd", &[b"bbbb"]);
        odd.size = 2;
        assert_eq!(rebuild(&none, &root.join("x"), &odd, &index.chunks).unwrap(), 0);
        odd.size = u64::MAX;
        odd.chunks[0].2 = u32::MAX;
        assert_eq!(rebuild(&none, &root.join("x"), &odd, &index.chunks).unwrap(), 0);
    }

    #[test]
    fn old_files_that_cannot_be_trusted() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("cut"), b"aa").unwrap();
        std::fs::write(root.join("changed"), b"xxxx").unwrap();
        let old = [listed("cut", &[b"aaaa"]), listed("changed", &[b"cccc"]), listed("twice", &[b"1"]), listed("Twice", &[b"2"]), listed("../out", &[b"3"])];
        let index = OldContent::index(root, &old);
        assert!(!index.at.contains_key("twice"));
        // One of a wrong size gives nothing; the content of the other is checked when it is read.
        assert_eq!(index.chunks.len(), 1);
        assert_eq!(rebuild(&root.join("p"), &root.join("n"), &listed("n", &[b"cccc"]), &index.chunks).unwrap(), 0);
        assert!(is_file(&root.join("changed"), 4, &Sha1::digest(b"xxxx")));
        assert!(!is_file(&root.join("changed"), 4, &Sha1::digest(b"cccc")) && !is_file(&root.join("none"), 0, &Sha1::digest(b"")));
    }

    #[test]
    fn no_room_is_a_full_disk() {
        let e = NoRoom { needed: 5 << 20, free: 1 }.error();
        assert_eq!(crate::core::error::classify(&e).kind, ErrorKind::DiskFull);
    }
}
