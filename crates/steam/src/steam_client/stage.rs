//! A new build is put together beside the game, and moved in when it is whole. So Steam can stay
//! open while it downloads, and a download that breaks off leaves the game as it was.

use super::builds::{Depot, Kind, Manifests, NoRoom, OldContent, SwitchFiles, is_file, key, rebuild, switch_files};
use super::cdn::Content;
use super::depots::{Depots, Pick, drop_failed};
use super::steam_files::Lease;
use super::*;
use crate::core::acf::{AppManifest, installed_depots, parse_app_manifest};
use crate::core::error::{ErrorKind, TypedError};
use crate::core::paths::{confined, remove_files, resolves_within};
use crate::core::steam;

/// The folder in the game's one where builds are put together.
const STAGING: &str = ".aurelia-staging";

/// Steam did something with the game while it was downloaded here.
#[derive(Debug, PartialEq)]
pub(super) enum Takeover {
    /// It downloads the game itself.
    Downloading,
    /// It installed this very build.
    Installed,
    /// It installed another one.
    InstalledOther,
}

fn read_record(manifest: &Path) -> String {
    std::fs::read_to_string(manifest).unwrap_or_default()
}

/// Whether Steam downloads the game. A closed Steam may leave such marks behind.
fn steam_downloads(manifest: &Path, running: impl Fn() -> bool) -> bool {
    parse_app_manifest(&read_record(manifest)).steam_downloading() && running()
}

/// Steam downloads the game that has one of these records.
pub(super) fn steam_at_work(manifests: &[PathBuf]) -> Option<Takeover> {
    manifests.iter().any(|m| steam_downloads(m, steam::is_running)).then_some(Takeover::Downloading)
}

/// Two programs must not write one game.
pub(super) fn refuse_while_steam_downloads(manifests: &[PathBuf]) -> Result<()> {
    steam_at_work(manifests).map_or(Ok(()), |how| Err(taken_over(&how)))
}

pub(super) fn taken_over(how: &Takeover) -> anyhow::Error {
    let text = match how {
        Takeover::Downloading => "Steam is downloading this game itself",
        Takeover::Installed => "Steam has installed this version itself",
        Takeover::InstalledOther => "Steam has installed another version of the game meanwhile",
    };
    TypedError::new(ErrorKind::SteamDownloading, text).into()
}

/// The right to write down a finished download.
pub(super) async fn lease_to_apply(client: &SteamClient, manifest: &Path) -> Result<Lease> {
    refuse_while_steam_downloads(&[manifest.to_path_buf()])?;
    client.lease_steam_files(&[manifest]).await
}

/// The part of an appmanifest that shows whether Steam touched the game.
#[derive(PartialEq)]
pub(super) struct Snapshot {
    depots: HashMap<u64, u64>,
    /// Without "needs an update", which Steam sets long before it does anything.
    flags: Option<u32>,
    /// Steam's folder for the download of the game is there.
    downloading: bool,
}

impl Snapshot {
    pub(super) fn read(manifest: &Path) -> Self {
        let raw = read_record(manifest);
        let record = parse_app_manifest(&raw);
        Self {
            depots: installed_depots(&raw),
            flags: record.state_flags.map(|f| f & !2),
            downloading: steam_download_dir(manifest, &record).is_some(),
        }
    }
}

fn steam_download_dir(manifest: &Path, record: &AppManifest) -> Option<PathBuf> {
    let dir = manifest.with_file_name("downloading").join(record.app_id?.to_string());
    dir.is_dir().then_some(dir)
}

/// A build being put together.
pub(super) struct Stage {
    /// The changed files, laid out as in the game.
    pub dir: PathBuf,
    root: PathBuf,
    manifest: PathBuf,
    /// The appmanifest as it was at the beginning.
    base: Snapshot,
    target: Vec<(u32, u64)>,
    /// Changed and new files.
    pub changed: Arc<HashSet<String>>,
    dirs: Vec<String>,
    /// Paths only the old build had.
    removed: Vec<String>,
    /// The lists of files of the new build.
    pub manifests: Manifests,
}

/// The lists of files of the installed build and of the new one. Depots with no access leave `picks`.
async fn plan(content: &Content, installed: &HashMap<u64, u64>, picks: &mut Vec<Pick>, depots: &Depots) -> Result<(SwitchFiles, Manifests)> {
    let new: Vec<Depot> = picks.iter().map(|p| (p.app, p.depot, p.manifest)).collect();
    let here = installed.iter().filter_map(|(&d, &m)| u32::try_from(d).ok().map(|d| (depots.source(d), d, m)));
    let (old, mut kept): (Vec<Depot>, Vec<Depot>) = here.partition(|(_, depot, _)| picks.iter().any(|p| p.depot == *depot));
    // They only save files from being deleted, and with no old build nothing is.
    if old.is_empty() {
        kept.clear();
    }
    let (files, manifests) = switch_files(content, &old, &new, &kept).await?;
    drop_failed(picks, &files.unknown)?;
    Ok((files, manifests))
}

/// The files an update written right into the game has to delete at its end.
pub(super) async fn removed_by(content: &Content, manifest: &Path, picks: &mut Vec<Pick>, depots: &Depots) -> Result<Vec<String>> {
    let installed = installed_depots(&read_record(manifest));
    Ok(plan(content, &installed, picks, depots).await?.0.old_only())
}

impl Stage {
    pub(super) async fn prepare(content: &Content, manifest: &Path, app: u32, root: &Path, picks: &mut Vec<Pick>, depots: &Depots) -> Result<Self> {
        let base = Snapshot::read(manifest);
        let (files, manifests) = plan(content, &base.depots, picks, depots).await?;
        let target = picks.iter().map(|p| (p.depot, p.manifest)).collect();
        let free = crate::core::fsutil::available_space(root);
        let (root, manifest) = (root.to_path_buf(), manifest.to_path_buf());
        let built = tokio::task::spawn_blocking(move || Self::build(app, root, manifest, base, target, &files, free)).await?;
        built.map(|stage| Self { manifests, ..stage }).map_err(NoRoom::error)
    }

    /// Find out what changes and put into the stage everything the disk already has of it.
    pub(super) fn build(
        app: u32,
        root: PathBuf,
        manifest: PathBuf,
        base: Snapshot,
        mut target: Vec<(u32, u64)>,
        files: &SwitchFiles,
        free: Option<u64>,
    ) -> Result<Self, NoRoom> {
        target.sort_unstable();
        let dir = location(&root, app);
        // What another version left here must not get into this one.
        let (stamp, wanted) = (dir.with_extension("target"), format!("{target:?}"));
        if !std::fs::read_to_string(&stamp).is_ok_and(|s| s == wanted) {
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&stamp, wanted));
        }
        let old = OldContent::index(&root, &files.old);
        let steam_dir = steam_download_dir(&manifest, &parse_app_manifest(&read_record(&manifest)));
        let (mut changed, mut dirs, mut missing) = (HashSet::new(), Vec::new(), Vec::new());
        let mut needed = 0u64;
        // The last depot with a path wins, as in the download.
        let last: HashMap<String, usize> = files.new.iter().enumerate().map(|(i, f)| (key(&f.path), i)).collect();
        for (i, f) in files.new.iter().enumerate() {
            if last[&key(&f.path)] != i {
                continue;
            }
            match f.kind {
                Kind::File => {}
                Kind::Dir => {
                    dirs.push(f.path.clone());
                    continue;
                }
                // Windows builds have none, and the download makes none here.
                Kind::Link => continue,
            }
            let (Some(live), Some(staged)) = (confined(&root, &f.path), confined(&dir, &f.path)) else { continue };
            let same = std::fs::metadata(&live).is_ok_and(|m| m.len() == f.size)
                && match old.at.get(&key(&f.path)) {
                    Some(&sha) => sha == f.sha,
                    // It may be of a depot whose list could not be read.
                    None => files.old_unread && is_file(&live, f.size, &f.sha),
                };
            if same {
                continue;
            }
            changed.insert(f.path.clone());
            // An earlier try has begun it: the download goes on from there.
            let begun = std::fs::symlink_metadata(&staged).ok().filter(|m| m.is_file()).map(|m| m.len());
            needed += f.size.saturating_sub(begun.unwrap_or(0));
            if begun != Some(f.size) {
                missing.push((f, live, staged, begun.is_none()));
            }
        }
        if let Some(free) = free.filter(|&free| needed > free) {
            return Err(NoRoom { needed, free });
        }
        for (f, live, staged, fresh) in missing {
            // Steam may have downloaded it already.
            let theirs = steam_dir.as_deref().and_then(|d| confined(d, &f.path)).filter(|p| is_file(p, f.size, &f.sha));
            if theirs.is_some_and(|from| copy(&from, &staged)) || !fresh {
                continue;
            }
            if let Err(e) = rebuild(&staged, &live, f, &old.chunks) {
                tracing::warn!("{} is downloaded whole: {e}", f.path);
                let _ = std::fs::remove_file(&staged);
            }
        }
        Ok(Self { dir, root, manifest, base, target, changed: Arc::new(changed), dirs, removed: files.old_only(), manifests: Manifests::new() })
    }

    /// Whether the game has all the files of the new build already.
    pub(super) fn nothing_to_move(&self) -> bool {
        self.changed.is_empty() && self.removed.is_empty() && self.dirs.iter().all(|d| confined(&self.root, d).is_none_or(|p| p.is_dir()))
    }

    pub(super) fn takeover(&self, running: impl Fn() -> bool) -> Option<Takeover> {
        if steam_downloads(&self.manifest, running) {
            return Some(Takeover::Downloading);
        }
        let now = Snapshot::read(&self.manifest);
        if now == self.base || now.downloading || now.flags != Some(4) {
            return None;
        }
        let of = |build: &Snapshot, depot: u32| build.depots.get(&u64::from(depot)).copied();
        // Something else was changed: a DLC, for example.
        if self.target.iter().all(|&(d, _)| of(&now, d) == of(&self.base, d)) {
            return None;
        }
        let same = self.target.iter().all(|&(d, m)| of(&now, d) == Some(m));
        Some(if same { Takeover::Installed } else { Takeover::InstalledOther })
    }

    /// Move the build in. `done` are the downloaded depots. A failure puts everything back.
    pub(super) fn commit(&self, _no_steam: &Lease, done: &[(u32, u64)]) -> Result<()> {
        if Snapshot::read(&self.manifest) != self.base {
            bail!(taken_over(&self.takeover(|| true).unwrap_or(Takeover::InstalledOther)));
        }
        if let Some((depot, _)) = self.target.iter().find(|t| !done.contains(t)) {
            bail!("depot {depot} is not downloaded");
        }
        if let Some(file) = self.changed.iter().find(|f| confined(&self.dir, f).is_none_or(|p| !p.is_file())) {
            bail!("{file} is not downloaded");
        }
        let real = self.root.canonicalize()?;
        for path in self.dirs.iter().chain(self.changed.iter()) {
            let folder = confined(&self.root, path).and_then(|p| Some(p.parent()?.to_path_buf()));
            if folder.is_none_or(|folder| !resolves_within(&real, &folder)) {
                bail!("a link leads {path} out of the folder of the game");
            }
        }
        let mut journal = Journal { aside: self.dir.with_extension("old"), steps: Vec::new() };
        // Left by a move that was cut off.
        let _ = std::fs::remove_dir_all(&journal.aside);
        self.move_in(&mut journal).map_err(|e| {
            if journal.undo() { e } else { e.context("some files could not be put back: check the files of the game") }
        })
    }

    fn move_in(&self, journal: &mut Journal) -> Result<()> {
        // One that cannot be moved stays: a file too many does no harm.
        let emptied = remove_files(&self.root, &self.removed, |path| {
            let _ = journal.set_aside(path);
        });
        journal.steps.extend(emptied.into_iter().map(Step::Removed));
        for path in self.dirs.iter().filter_map(|d| confined(&self.root, d)) {
            if std::fs::symlink_metadata(&path).is_ok_and(|m| !m.is_dir()) {
                journal.set_aside(&path)?;
            }
            journal.make_dir(&path)?;
        }
        for path in self.changed.iter() {
            let (Some(from), Some(to)) = (confined(&self.dir, path), confined(&self.root, path)) else { continue };
            match std::fs::symlink_metadata(&to) {
                Ok(m) if m.is_dir() => journal.remove_empty(&to),
                Ok(_) => journal.set_aside(&to)?,
                Err(_) => {}
            }
            journal.rename(&from, &to)?;
        }
        Ok(())
    }

    pub(super) fn discard(self) {
        remove_at(&self.dir);
    }
}

fn copy(from: &Path, to: &Path) -> bool {
    let copied = to.parent().is_some_and(|p| std::fs::create_dir_all(p).is_ok()) && std::fs::copy(from, to).is_ok();
    if !copied {
        let _ = std::fs::remove_file(to);
    }
    copied
}

/// Where the build of `app` is put together: in the folder of the game, so that it is on the same disk.
fn location(root: &Path, app: u32) -> PathBuf {
    root.join(STAGING).join(app.to_string())
}

/// Delete what was put together for `app`.
pub(super) fn discard_at(root: &Path, app: u32) {
    remove_at(&location(root, app));
}

fn remove_at(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(dir.with_extension("old"));
    let _ = std::fs::remove_file(dir.with_extension("target"));
    // The common folder, if nothing is left in it.
    if let Some(staging) = dir.parent() {
        let _ = std::fs::remove_dir(staging);
    }
}

/// What was done in the folder of the game, in order to undo it.
struct Journal {
    /// Where replaced files wait.
    aside: PathBuf,
    steps: Vec<Step>,
}

#[derive(Debug)]
enum Step {
    Made(PathBuf),
    Moved(PathBuf, PathBuf),
    Removed(PathBuf),
}

impl Journal {
    fn make_dir(&mut self, dir: &Path) -> Result<()> {
        if dir.is_dir() {
            return Ok(());
        }
        if let Some(parent) = dir.parent() {
            self.make_dir(parent)?;
        }
        std::fs::create_dir(dir).with_context(|| format!("no folder {}", dir.display()))?;
        self.steps.push(Step::Made(dir.into()));
        Ok(())
    }

    fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
        if let Some(parent) = to.parent() {
            self.make_dir(parent)?;
        }
        std::fs::rename(from, to).with_context(|| format!("{} cannot be moved to {}", from.display(), to.display()))?;
        self.steps.push(Step::Moved(from.into(), to.into()));
        Ok(())
    }

    /// Numbers instead of names: two files set aside never get into each other's way.
    fn set_aside(&mut self, path: &Path) -> Result<()> {
        let to = self.aside.join(self.steps.len().to_string());
        self.rename(path, &to)
    }

    fn remove_empty(&mut self, dir: &Path) {
        if std::fs::remove_dir(dir).is_ok() {
            self.steps.push(Step::Removed(dir.into()));
        }
    }

    /// Whether everything came back.
    fn undo(self) -> bool {
        let mut all = true;
        for step in self.steps.into_iter().rev() {
            let undone = match &step {
                Step::Made(dir) => std::fs::remove_dir(dir),
                Step::Moved(from, to) => std::fs::rename(to, from),
                Step::Removed(dir) => std::fs::create_dir(dir),
            };
            if let Err(e) = undone {
                tracing::warn!("{step:?} is not undone: {e}");
                all = false;
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::super::builds::ListedFile;
    use super::super::builds::tests::listed;
    use super::*;

    const APP: u32 = 7;

    struct Game {
        _dir: tempfile::TempDir,
        root: PathBuf,
        manifest: PathBuf,
    }

    /// A game of one depot, 71, with the given files.
    fn game(files: &[(&str, &str)]) -> Game {
        let dir = tempfile::tempdir().unwrap();
        let steamapps = dir.path().join("steamapps");
        let root = steamapps.join("common").join("Game");
        std::fs::create_dir_all(&root).unwrap();
        let game = Game { root, manifest: steamapps.join("appmanifest_7.acf"), _dir: dir };
        for (path, text) in files {
            game.write(path, text);
        }
        game.record(4, &[(71, 1)]);
        game
    }

    impl Game {
        fn write(&self, path: &str, text: &str) {
            let path = self.root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        fn record(&self, flags: u32, depots: &[(u32, u64)]) {
            let depots: String = depots.iter().map(|(d, m)| format!("\"{d}\" {{ \"manifest\" \"{m}\" }}\n")).collect();
            let text = format!("\"AppState\"\n{{\n\"appid\" \"7\"\n\"StateFlags\" \"{flags}\"\n\"installdir\" \"Game\"\n\"InstalledDepots\"\n{{\n{depots}}}\n}}\n");
            std::fs::write(&self.manifest, text).unwrap();
        }

        fn stage(&self, files: &SwitchFiles, free: Option<u64>) -> Result<Stage, NoRoom> {
            Stage::build(APP, self.root.clone(), self.manifest.clone(), Snapshot::read(&self.manifest), vec![(71, 2)], files, free)
        }

        fn commit(&self, stage: &Stage) -> Result<()> {
            stage.commit(&Lease::test(&[&self.manifest]), &[(71, 2)])
        }

        fn read(&self, path: &str) -> Option<String> {
            std::fs::read_to_string(self.root.join(path)).ok()
        }

        /// Every file of the game with its text, without the staged ones.
        fn all(&self) -> Vec<(String, String)> {
            let mut out: Vec<_> = walkdir::WalkDir::new(&self.root)
                .into_iter()
                .filter_map(Result::ok)
                .filter(|e| e.file_type().is_file() && !e.path().starts_with(self.root.join(STAGING)))
                .map(|e| (e.path().strip_prefix(&self.root).unwrap().to_string_lossy().replace('\\', "/"), std::fs::read_to_string(e.path()).unwrap()))
                .collect();
            out.sort();
            out
        }
    }

    fn file(path: &str, text: &str) -> ListedFile {
        listed(path, &[text.as_bytes()])
    }

    fn folder(path: &str) -> ListedFile {
        ListedFile { path: path.into(), kind: Kind::Dir, ..Default::default() }
    }

    fn change(old: &[ListedFile], new: &[ListedFile]) -> SwitchFiles {
        SwitchFiles { old: old.to_vec(), new: new.to_vec(), ..Default::default() }
    }

    fn pairs(files: &[(&str, &str)]) -> Vec<(String, String)> {
        files.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn a_whole_update() {
        let g = game(&[("same", "1"), ("data/changed", "old"), ("gone/deep/file", "x"), ("mine.cfg", "settings")]);
        let old = [file("same", "1"), file("data/changed", "old"), file("gone/deep/file", "x")];
        let new = [file("same", "1"), file("Data/Changed", "new!"), file("add/new", "n"), folder("empty")];
        let stage = g.stage(&change(&old, &new), None).unwrap();
        assert_eq!(stage.changed.len(), 2);
        assert!(!stage.nothing_to_move());
        // Not all is there yet.
        assert!(g.commit(&stage).is_err());
        assert_eq!(g.read("data/changed").as_deref(), Some("old"));
        for (path, text) in [("Data/Changed", "new!"), ("add/new", "n")] {
            let path = confined(&stage.dir, path).unwrap();
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        assert!(stage.commit(&Lease::test(&[]), &[]).is_err(), "the depot was left out");
        g.commit(&stage).unwrap();
        let mut now = g.all();
        now.iter_mut().for_each(|(path, _)| *path = path.to_lowercase());
        now.sort();
        assert_eq!(now, pairs(&[("add/new", "n"), ("data/changed", "new!"), ("mine.cfg", "settings"), ("same", "1")]));
        assert!(g.root.join("empty").is_dir() && !g.root.join("gone").exists());
        stage.discard();
        assert!(!g.root.join(STAGING).exists());
    }

    #[test]
    fn pieces_of_the_old_build_are_not_downloaded() {
        let g = game(&[("a", "aaaabbbb")]);
        let old = [listed("a", &[b"aaaa", b"bbbb"])];
        let new = [listed("b", &[b"bbbb", b"cccc"])];
        let stage = g.stage(&change(&old, &new), None).unwrap();
        assert_eq!(std::fs::read(stage.dir.join("b")).unwrap(), b"bbbb\0\0\0\0");
        assert_eq!(stage.removed, ["a"]);
    }

    #[test]
    fn an_interrupted_download_goes_on_and_another_version_starts_anew() {
        let g = game(&[]);
        let files = change(&[], &[listed("a", &[b"aaaa", b"bbbb"])]);
        let stage = g.stage(&files, None).unwrap();
        std::fs::write(stage.dir.join("a"), "aaaa....").unwrap();
        // The same once more: the begun file stays, and no more room is needed.
        let stage = g.stage(&files, Some(0)).unwrap();
        assert_eq!(std::fs::read(stage.dir.join("a")).unwrap(), b"aaaa....");
        let other = Stage::build(APP, g.root.clone(), g.manifest.clone(), Snapshot::read(&g.manifest), vec![(71, 3)], &files, None).unwrap();
        assert!(!other.dir.join("a").exists());
    }

    #[test]
    fn no_room_is_found_out_before_anything_is_written() {
        let g = game(&[("a", "old")]);
        let files = change(&[file("a", "old")], &[file("a", "newer")]);
        assert_eq!(g.stage(&files, Some(4)).err(), Some(NoRoom { needed: 5, free: 4 }));
        assert!(!location(&g.root, APP).join("a").exists());
        assert!(g.stage(&files, Some(5)).is_ok());
    }

    #[test]
    fn files_steam_has_downloaded_are_taken() {
        let g = game(&[("a", "old")]);
        let steam = g.manifest.with_file_name("downloading").join("7");
        std::fs::create_dir_all(&steam).unwrap();
        std::fs::write(steam.join("a"), "new").unwrap();
        // Steam makes files of full size first: this one is not finished.
        std::fs::write(steam.join("b"), "\0\0\0").unwrap();
        let stage = g.stage(&change(&[file("a", "old")], &[file("a", "new"), file("b", "bbb")]), None).unwrap();
        assert_eq!(std::fs::read_to_string(stage.dir.join("a")).unwrap(), "new");
        assert!(!stage.dir.join("b").exists());
    }

    #[test]
    fn a_failure_puts_everything_back() {
        let g = game(&[("a", "old a"), ("gone", "g"), ("sub/keep", "k")]);
        let before = g.all();
        // A file where the player has a folder with files: it cannot be moved in.
        let old = [file("a", "old a"), file("gone", "g")];
        let new = [file("a", "new a"), folder("made"), file("sub", "s")];
        let stage = g.stage(&change(&old, &new), None).unwrap();
        std::fs::write(stage.dir.join("a"), "new a").unwrap();
        std::fs::write(stage.dir.join("sub"), "s").unwrap();
        assert!(g.commit(&stage).is_err());
        assert_eq!(g.all(), before);
        assert!(!g.root.join("made").exists());
        assert!(stage.dir.join("a").is_file(), "the download is kept");
    }

    #[test]
    fn paths_that_lead_out_are_not_touched() {
        let g = game(&[("a", "1")]);
        let outside = g.manifest.with_file_name("outside");
        std::fs::write(&outside, "mine").unwrap();
        let old = [file("a", "1"), file("../../outside", "mine")];
        let new = [file("a", "1"), file("../../evil", "e"), file("a:hidden", "e")];
        let stage = g.stage(&change(&old, &new), None).unwrap();
        assert!(stage.changed.is_empty());
        g.commit(&stage).unwrap();
        assert!(outside.exists() && !g.manifest.with_file_name("evil").exists());
    }

    #[test]
    fn the_last_depot_with_a_file_wins() {
        let g = game(&[("a", "one")]);
        let files = change(&[file("a", "one")], &[file("a", "one"), file("A", "two")]);
        assert_eq!(*g.stage(&files, None).unwrap().changed, HashSet::from(["A".to_string()]));
        let files = change(&[file("a", "one")], &[file("a", "two"), file("A", "one")]);
        assert!(g.stage(&files, None).unwrap().nothing_to_move());
    }

    #[test]
    fn an_unread_old_list_is_made_up_for_by_the_files() {
        let g = game(&[("a", "same"), ("b", "diff")]);
        let mut files = change(&[], &[file("a", "same"), file("b", "here")]);
        files.old_unread = true;
        assert_eq!(*g.stage(&files, None).unwrap().changed, HashSet::from(["b".to_string()]));
    }

    #[test]
    fn steam_at_work_is_noticed() {
        let g = game(&[]);
        let stage = g.stage(&change(&[], &[]), None).unwrap();
        let seen = |flags, depots: &[(u32, u64)]| {
            g.record(flags, depots);
            (stage.takeover(|| true), stage.takeover(|| false))
        };
        assert_eq!(seen(4, &[(71, 1)]), (None, None));
        // It only knows of the update.
        assert_eq!(seen(6, &[(71, 1)]), (None, None));
        assert_eq!(seen(1026, &[(71, 1)]), (Some(Takeover::Downloading), None));
        // Taken out of its queue again.
        assert_eq!(seen(1026 | 512, &[(71, 1)]), (None, None));
        assert_eq!(seen(4, &[(71, 2)]).0, Some(Takeover::Installed));
        assert_eq!(seen(4, &[(71, 3)]).0, Some(Takeover::InstalledOther));
        // A DLC was added.
        assert_eq!(seen(4, &[(71, 1), (90, 5)]).0, None);
        assert!(g.commit(&stage).is_err(), "the record is not the one the stage was made for");
    }
}
