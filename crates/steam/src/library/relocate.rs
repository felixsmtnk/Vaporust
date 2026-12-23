//! Moving an installed game to another library folder.
//!
//! On one disk the folders are renamed; to another disk they are copied, and the original goes only
//! when the whole copy is there and the record of the game points to it. Up to that moment a failure
//! or a cancel puts everything back.

use crate::core::acf::parse_app_manifest;
use crate::core::error::{ErrorKind, TypedError};
use crate::core::fsutil::{available_space, dir_size};
use crate::core::vdf_text::{Tok, unescape, vdf_tokens};
use anyhow::{Context, Result, bail};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use walkdir::WalkDir;

/// A checked move, not started yet.
#[derive(Debug)]
pub struct MovePlan {
    pub appid: u32,
    pub src_library: PathBuf,
    pub dest_library: PathBuf,
    pub src_manifest: PathBuf,
    pub dest_manifest: PathBuf,
    /// Folders to move: the game, then its Workshop items.
    folders: Vec<(PathBuf, PathBuf)>,
    /// Steam's record of the installed Workshop items.
    workshop_record: Option<(PathBuf, PathBuf)>,
    pub game_bytes: u64,
    pub total_bytes: u64,
}

/// Other games of the library whose files lie in the same folder (Half-Life and its add-ons do).
fn shares_folder(steamapps: &Path, own_manifest: &Path, installdir: &str) -> Vec<String> {
    let entries = std::fs::read_dir(steamapps).into_iter().flatten().flatten();
    entries
        .map(|e| e.path())
        .filter(|p| p != own_manifest)
        // Also a record set aside: "appmanifest_70.acf.vaporust-paused".
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("appmanifest_") && n.contains(".acf")))
        .filter(|p| !p.extension().is_some_and(|e| e == "bak"))
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .map(|raw| parse_app_manifest(&raw))
        .filter(|m| m.install_dir.as_deref().is_some_and(|d| d.to_lowercase() == installdir.to_lowercase()))
        .map(|m| m.display_name().unwrap_or_else(|| format!("app {}", m.app_id.unwrap_or(0))))
        .collect()
}

/// Check that the game of `src_manifest` can move to `dest_library`, and measure it.
pub fn plan(appid: u32, src_manifest: &Path, dest_library: &Path) -> Result<MovePlan> {
    let raw = std::fs::read_to_string(src_manifest).with_context(|| format!("failed reading {}", src_manifest.display()))?;
    let installdir = parse_app_manifest(&raw).install_dir.context("the record of the game names no folder")?;
    let src_steamapps = src_manifest.parent().context("the record of the game lies in no library")?;
    let src_library = src_steamapps.parent().context("the record of the game lies in no library")?;
    let dest_steamapps = dest_library.join("steamapps");
    if !dest_steamapps.is_dir() {
        bail!("{} is not a Steam library folder", dest_library.display());
    }
    if src_steamapps.canonicalize()? == dest_steamapps.canonicalize()? {
        bail!("the game is already in {}", dest_library.display());
    }
    let others = shares_folder(src_steamapps, src_manifest, &installdir);
    if !others.is_empty() {
        bail!(TypedError::new(
            ErrorKind::SharedFolder,
            format!("other games use the same folder: {}", others.join(", ")),
        ));
    }
    let game = crate::library::resolve_install_dir(src_steamapps, &installdir);
    if !game.is_dir() {
        bail!("there is no game folder {}", game.display());
    }
    let to_dest = |path: &Path| path.strip_prefix(src_steamapps).map(|rel| dest_steamapps.join(rel));
    let (game_dest, dest_manifest) = (to_dest(&game)?, to_dest(src_manifest)?);
    for taken in [&game_dest, &dest_manifest] {
        if taken.exists() {
            bail!(TypedError::new(ErrorKind::AlreadyInstalled, format!("{} already exists", taken.display())));
        }
    }

    let game_bytes = dir_size(&game);
    let mut total_bytes = game_bytes;
    let mut folders = vec![(game, game_dest)];
    let mut workshop_record = None;
    // Mods left in the destination by an old installation stay: Steam checks them itself.
    let workshop = src_steamapps.join("workshop");
    let items = workshop.join("content").join(appid.to_string());
    let record = workshop.join(format!("appworkshop_{appid}.acf"));
    let (items_dest, record_dest) = (to_dest(&items)?, to_dest(&record)?);
    if items.is_dir() && record.is_file() && !items_dest.exists() && !record_dest.exists() {
        total_bytes += dir_size(&items);
        folders.push((items, items_dest));
        workshop_record = Some((record, record_dest));
    }

    if !same_disk(src_steamapps, &dest_steamapps) {
        for (from, _) in &folders {
            if let Some(link) = first_dir_link(from) {
                bail!("{} is a link to another folder, such a game can only move within its disk", link.display());
            }
        }
        if let Some(free) = available_space(&dest_steamapps)
            && free < total_bytes
        {
            bail!(TypedError::new(
                ErrorKind::DiskFull,
                format!("not enough free space: {} MB needed, {} MB free", total_bytes.div_ceil(1 << 20), free >> 20),
            ));
        }
    }
    Ok(MovePlan {
        appid,
        src_library: src_library.to_path_buf(),
        dest_library: dest_library.to_path_buf(),
        src_manifest: src_manifest.to_path_buf(),
        dest_manifest,
        folders,
        workshop_record,
        game_bytes,
        total_bytes,
    })
}

fn first_dir_link(dir: &Path) -> Option<PathBuf> {
    WalkDir::new(dir)
        .min_depth(1)
        .into_iter()
        .filter_map(|e| e.ok())
        .find(|e| e.path_is_symlink() && !e.path().is_file())
        .map(|e| e.into_path())
}

/// Whether two existing folders lie on one disk, so that files can move between them by a rename.
pub(crate) fn same_disk(a: &Path, b: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetVolumePathNameW;
    let volume = |path: &Path| {
        // Links on the way are followed first.
        let real = path.canonicalize().ok()?;
        let wide: Vec<u16> = real.as_os_str().encode_wide().chain([0]).collect();
        let mut out = vec![0u16; wide.len() + 2];
        // SAFETY: the path ends with NUL, and `out` is as long as the call is told.
        let ok = unsafe { GetVolumePathNameW(wide.as_ptr(), out.as_mut_ptr(), out.len() as u32) };
        (ok != 0).then_some(out)
    };
    matches!((volume(a), volume(b)), (Some(a), Some(b)) if a == b)
}

/// A folder that is already at its new place.
struct Placed<'a> {
    from: &'a Path,
    to: &'a Path,
    copied: bool,
}

/// Do the move. `progress` gets the bytes done and the name of the file; `abort` stops it and puts
/// everything back. Steam must be closed.
pub fn execute(plan: &MovePlan, abort: &AtomicBool, mut progress: impl FnMut(u64, &str)) -> Result<()> {
    let mut placed: Vec<Placed> = Vec::new();
    let mut records: Vec<&Path> = Vec::new();
    let done = (|| -> Result<()> {
        let mut copier = Copier { abort, progress: &mut progress, done: 0, buf: Vec::new() };
        for (from, to) in &plan.folders {
            let parent = to.parent().context("no parent folder")?;
            std::fs::create_dir_all(parent).with_context(|| format!("failed creating {}", parent.display()))?;
            let copied = !same_disk(from, parent);
            if copied {
                // Written down first: a half-made copy has to go too.
                placed.push(Placed { from, to, copied });
                copier.copy_dir(from, to)?;
            } else {
                std::fs::rename(from, to)
                    .with_context(|| format!("could not move {} (is a file of it open?)", from.display()))?;
                placed.push(Placed { from, to, copied });
            }
        }
        for (from, to) in plan.workshop_record.iter().map(|(a, b)| (a, b)).chain([(&plan.src_manifest, &plan.dest_manifest)]) {
            let bytes = std::fs::read(from).with_context(|| format!("failed reading {}", from.display()))?;
            records.push(to);
            crate::core::atomic::write_atomic(to, &bytes)?;
        }
        copier.check()?;
        // From here on the game lives in the new place.
        std::fs::remove_file(&plan.src_manifest)
            .with_context(|| format!("could not remove {}", plan.src_manifest.display()))
    })();

    if let Err(e) = done {
        for record in records {
            let _ = std::fs::remove_file(record);
        }
        let mut whole = true;
        for p in placed.iter().rev() {
            let undone = if p.copied { remove_tree(p.to) } else { std::fs::rename(p.to, p.from) };
            if let Err(e) = undone {
                tracing::warn!("could not undo the move of {}: {e}", p.from.display());
                whole = false;
            }
        }
        return Err(if whole { e } else { e.context("some files could not be put back") });
    }
    // Leftovers of the old place do no harm.
    if let Some((record, _)) = &plan.workshop_record {
        let _ = std::fs::remove_file(record);
    }
    for p in placed.iter().filter(|p| p.copied) {
        if let Err(e) = remove_tree(p.from) {
            tracing::warn!("could not remove {}: {e}", p.from.display());
        }
    }
    Ok(())
}

fn remove_tree(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

struct Copier<'a> {
    abort: &'a AtomicBool,
    progress: &'a mut dyn FnMut(u64, &str),
    done: u64,
    buf: Vec<u8>,
}

impl Copier<'_> {
    fn check(&self) -> Result<()> {
        if self.abort.load(Ordering::Relaxed) {
            bail!(TypedError::new(ErrorKind::Cancelled, "the move was cancelled"));
        }
        Ok(())
    }

    fn copy_dir(&mut self, from: &Path, to: &Path) -> Result<()> {
        for entry in WalkDir::new(from) {
            self.check()?;
            let entry = entry?;
            let target = to.join(entry.path().strip_prefix(from)?);
            if entry.file_type().is_dir() {
                std::fs::create_dir_all(&target).with_context(|| format!("failed creating {}", target.display()))?;
            } else {
                // A link to a file becomes that file.
                self.copy_file(entry.path(), &target)
                    .with_context(|| format!("failed copying {}", entry.path().display()))?;
            }
        }
        Ok(())
    }

    fn copy_file(&mut self, from: &Path, to: &Path) -> Result<()> {
        self.buf.resize(4 << 20, 0);
        let mut reader = std::fs::File::open(from)?;
        let meta = reader.metadata()?;
        let mut writer = std::fs::File::create_new(to)?;
        let name = from.file_name().unwrap_or_default().to_string_lossy();
        loop {
            self.check()?;
            let n = reader.read(&mut self.buf)?;
            if n == 0 {
                break;
            }
            writer.write_all(&self.buf[..n])?;
            self.done += n as u64;
            (self.progress)(self.done, &name);
        }
        // The original is deleted soon after: a big file must really be on the disk by then.
        if meta.len() >= 8 << 20 {
            writer.sync_all()?;
        }
        if let Ok(time) = meta.modified() {
            let _ = writer.set_modified(time);
        }
        if meta.permissions().readonly() {
            let _ = writer.set_permissions(meta.permissions());
        }
        Ok(())
    }
}

/// `libraryfolders.vdf` with app `appid` (`size` bytes) listed in the library `to` and in no other.
/// Every other byte stays. None - `to` is not in the list; Steam then puts the app there itself.
pub fn update_libraryfolders_apps(vdf: &str, appid: u32, to: &Path, size: u64) -> Option<String> {
    let same = |a: &str, b: &Path| {
        let plain = |s: &str| s.replace('/', "\\").trim_end_matches('\\').to_lowercase();
        plain(a) == plain(&b.to_string_lossy())
    };
    let wanted = appid.to_string();
    let mut blocks: Vec<&str> = Vec::new();
    let mut key: Option<(usize, &str)> = None;
    // Of the library being read: whether it is `to`, and where its "apps" block opens.
    let (mut is_dest, mut apps_open) = (false, None);
    let mut insert_at = None;
    let mut stale: Vec<std::ops::Range<usize>> = Vec::new();
    for token in vdf_tokens(vdf) {
        match token {
            Tok::Open(at) => {
                let name = key.take().map_or("", |(_, k)| k);
                if blocks.len() == 1 {
                    (is_dest, apps_open) = (false, None);
                } else if blocks.len() == 2 && name.eq_ignore_ascii_case("apps") {
                    apps_open = Some(at);
                }
                blocks.push(name);
            }
            Tok::Close(_) => {
                key = None;
                blocks.pop();
                if blocks.len() == 1 && is_dest {
                    insert_at = insert_at.or(apps_open);
                }
            }
            Tok::Str(at, text) => match key.take() {
                None => key = Some((at, text)),
                Some((_, k)) if blocks.len() == 2 && k.eq_ignore_ascii_case("path") => is_dest = same(&unescape(text), to),
                Some((start, k)) if blocks.len() == 3 && blocks[2].eq_ignore_ascii_case("apps") && k == wanted => {
                    stale.push(start..at + text.len() + 2);
                }
                Some(_) => {}
            },
        }
    }
    let open = insert_at?;

    let line_start = |at: usize| vdf[..at].rfind('\n').map_or(0, |n| n + 1);
    let newline = if vdf.contains("\r\n") { "\r\n" } else { "\n" };
    let indent: String = vdf[line_start(open)..open].chars().take_while(|c| c.is_whitespace()).collect();
    let mut edits = vec![(open + 1..open + 1, format!("{newline}{indent}\t\"{appid}\"\t\t\"{size}\""))];
    for span in stale {
        // The whole line, when nothing else is on it.
        let (start, rest) = (line_start(span.start), &vdf[span.end..]);
        let end = span.end + rest.find('\n').map_or(rest.len(), |n| n + 1);
        let alone = vdf[start..span.start].trim().is_empty() && vdf[span.end..end].trim().is_empty();
        edits.push((if alone { start..end } else { span }, String::new()));
    }
    edits.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    let mut out = vdf.to_string();
    for (span, text) in edits {
        out.replace_range(span, &text);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Libs {
        _dir: tempfile::TempDir,
        a: PathBuf,
        b: PathBuf,
    }

    fn libs() -> Libs {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        for lib in [&a, &b] {
            std::fs::create_dir_all(lib.join("steamapps").join("common")).unwrap();
        }
        Libs { _dir: dir, a, b }
    }

    fn install(lib: &Path, appid: u32, folder: &str) -> PathBuf {
        let game = lib.join("steamapps").join("common").join(folder);
        std::fs::create_dir_all(game.join("data")).unwrap();
        std::fs::write(game.join("game.exe"), [1; 100]).unwrap();
        std::fs::write(game.join("data").join("big.pak"), [2; 5000]).unwrap();
        let manifest = lib.join("steamapps").join(format!("appmanifest_{appid}.acf"));
        std::fs::write(&manifest, format!("\"AppState\" {{ \"appid\" \"{appid}\" \"name\" \"Game {appid}\" \"installdir\" \"{folder}\" }}")).unwrap();
        manifest
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> = WalkDir::new(dir)
            .into_iter()
            .map(|e| e.unwrap())
            .filter(|e| e.file_type().is_file())
            .map(|e| e.path().strip_prefix(dir).unwrap().display().to_string())
            .collect();
        out.sort();
        out
    }

    #[test]
    fn moves_the_game_with_its_mods() {
        let l = libs();
        let manifest = install(&l.a, 5, "Game");
        let workshop = l.a.join("steamapps").join("workshop");
        std::fs::create_dir_all(workshop.join("content").join("5").join("77")).unwrap();
        std::fs::write(workshop.join("content").join("5").join("77").join("mod.vpk"), [3; 10]).unwrap();
        std::fs::write(workshop.join("appworkshop_5.acf"), "x").unwrap();
        let before = files(&l.a);

        let plan = plan(5, &manifest, &l.b).unwrap();
        assert_eq!((plan.game_bytes, plan.total_bytes), (5100, 5110));
        execute(&plan, &AtomicBool::new(false), |_, _| {}).unwrap();
        assert_eq!(files(&l.b), before);
        assert!(files(&l.a).is_empty());
    }

    #[test]
    fn refuses_a_shared_folder_and_a_taken_place() {
        let l = libs();
        let manifest = install(&l.a, 70, "Half-Life");
        install(&l.a, 50, "half-life");
        let err = plan(70, &manifest, &l.b).unwrap_err();
        assert_eq!(crate::core::error::classify(&err).kind, ErrorKind::SharedFolder);
        assert!(err.to_string().contains("Game 50"), "{err}");

        std::fs::remove_file(l.a.join("steamapps").join("appmanifest_50.acf")).unwrap();
        assert!(plan(70, &manifest, &l.a).is_err());
        install(&l.b, 70, "Half-Life");
        let err = plan(70, &manifest, &l.b).unwrap_err();
        assert_eq!(crate::core::error::classify(&err).kind, ErrorKind::AlreadyInstalled);
    }

    #[test]
    fn a_cancelled_move_leaves_everything_as_it_was() {
        let l = libs();
        let manifest = install(&l.a, 5, "Game");
        let before = files(&l.a);
        let plan = plan(5, &manifest, &l.b).unwrap();
        // Renamed at once, cancelled before the record changed hands.
        let err = execute(&plan, &AtomicBool::new(true), |_, _| {}).unwrap_err();
        assert_eq!(crate::core::error::classify(&err).kind, ErrorKind::Cancelled);
        assert_eq!(files(&l.a), before);
        assert!(files(&l.b).is_empty());
    }

    #[test]
    fn a_copy_stops_in_the_middle_of_a_file() {
        let l = libs();
        install(&l.a, 5, "Game");
        let (from, to) = (l.a.join("steamapps").join("common").join("Game"), l.b.join("copy"));
        let abort = AtomicBool::new(false);
        let mut seen = 0;
        let mut progress = |n, _: &str| {
            seen = n;
            abort.store(true, Ordering::Relaxed);
        };
        let mut copier = Copier { abort: &abort, progress: &mut progress, done: 0, buf: Vec::new() };
        assert!(copier.copy_dir(&from, &to).is_err());
        assert!(seen > 0);

        remove_tree(&to).unwrap();
        let off = AtomicBool::new(false);
        let mut copier = Copier { abort: &off, progress: &mut |_, _| {}, done: 0, buf: Vec::new() };
        copier.copy_dir(&from, &to).unwrap();
        assert_eq!((copier.done, files(&to)), (5100, files(&from)));
    }

    #[test]
    fn the_index_changes_only_where_needed() {
        let vdf = "\"libraryfolders\"\r\n{\r\n\t\"0\"\r\n\t{\r\n\t\t\"path\"\t\t\"C:\\\\Steam\"\r\n\t\t\"apps\"\r\n\t\t{\r\n\t\t\t\"5\"\t\t\"100\"\r\n\t\t\t\"55\"\t\t\"7\"\r\n\t\t}\r\n\t}\r\n\t\"1\"\r\n\t{\r\n\t\t\"path\"\t\t\"D:\\\\Games\"\r\n\t\t\"apps\"\r\n\t\t{\r\n\t\t}\r\n\t}\r\n}\r\n";
        let moved = update_libraryfolders_apps(vdf, 5, Path::new("d:/games/"), 200).unwrap();
        assert_eq!(
            moved,
            vdf.replace("\t\t\t\"5\"\t\t\"100\"\r\n", "")
                .replace("\"D:\\\\Games\"\r\n\t\t\"apps\"\r\n\t\t{", "\"D:\\\\Games\"\r\n\t\t\"apps\"\r\n\t\t{\r\n\t\t\t\"5\"\t\t\"200\"")
        );
        let back = update_libraryfolders_apps(&moved, 5, Path::new("C:\\Steam"), 100).unwrap();
        assert_eq!(back, vdf);
        assert_eq!(update_libraryfolders_apps(vdf, 5, Path::new("E:\\None"), 1), None);
        assert_eq!(update_libraryfolders_apps("", 5, Path::new("C:\\Steam"), 1), None);
    }
}
