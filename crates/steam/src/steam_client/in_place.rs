//! An update written right into the game, for when there is no room to put it together beside it.
//! Steam has to stay closed, and until the end the files are of two builds at once.

use super::cdn::Content;
use super::depots::{Depots, Pick};
use super::stage::{self, Stage};
use super::steam_files::Lease;
use super::*;
use crate::core::error::{ErrorKind, classify};

/// Where an update of an installed game goes.
pub(super) enum Target {
    Beside(Box<Stage>),
    Into(InPlace),
}

pub(super) struct InPlace {
    lease: Lease,
    manifest: PathBuf,
    /// Paths only the old build has.
    removed: Vec<String>,
    /// The mark is set by this update, not by Steam.
    marked: bool,
    /// Something may have been written.
    touched: bool,
}

/// Beside the game if there is room for it.
pub(super) async fn choose(
    client: &SteamClient,
    content: &Content,
    manifest: &Path,
    app: u32,
    root: &Path,
    picks: &mut Vec<Pick>,
    depots: &Depots,
) -> Result<Target> {
    match Stage::prepare(content, manifest, app, root, picks, depots).await {
        Ok(stage) => return Ok(Target::Beside(Box::new(stage))),
        Err(e) if classify(&e).kind == ErrorKind::DiskFull => tracing::info!("the update goes right into the game: {e:#}"),
        Err(e) => return Err(e),
    }
    let removed = stage::removed_by(content, manifest, picks, depots).await?;
    let lease = stage::lease_to_apply(client, manifest).await?;
    stage::discard_at(root, app);
    Ok(Target::Into(InPlace { lease, manifest: manifest.to_path_buf(), removed, marked: false, touched: false }))
}

impl InPlace {
    fn mark(&self, on: bool) -> Result<()> {
        self.lease.edit(&self.manifest, |raw| Ok(appmanifest::with_update_mark(raw, on)))
    }

    /// Before the first write: if it breaks off, Steam will see that the game needs an update.
    pub(super) fn begin(&mut self) -> Result<()> {
        let raw = std::fs::read_to_string(&self.manifest)?;
        if !crate::core::acf::parse_app_manifest(&raw).update_pending() {
            self.mark(true)?;
            self.marked = true;
        }
        Ok(())
    }

    /// The download has begun to write.
    pub(super) fn touch(&mut self) {
        self.touched = true;
    }

    /// Everything is downloaded: delete what the new build does not have.
    pub(super) fn finish(self, root: &Path) -> Lease {
        crate::core::paths::remove_files(root, &self.removed, |path| {
            if let Err(e) = std::fs::remove_file(path) {
                tracing::warn!("{} is left over: {e}", path.display());
            }
        });
        // The record of the finished update takes the mark away.
        let Self { lease, .. } = self;
        lease
    }

    /// The download did not go through.
    pub(super) fn give_up(self) {
        if self.marked
            && !self.touched
            && let Err(e) = self.mark(false)
        {
            tracing::warn!("the game stays marked as needing an update: {e:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(flags: u32) -> (tempfile::TempDir, InPlace) {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("appmanifest_1.acf");
        std::fs::write(&manifest, format!("\"AppState\"\n{{\n\t\"StateFlags\"\t\t\"{flags}\"\n}}\n")).unwrap();
        let lease = Lease::test(&[&manifest]);
        (dir, InPlace { lease, manifest, removed: vec!["old/file".into(), "../up".into()], marked: false, touched: false })
    }

    fn flags(dir: &tempfile::TempDir) -> Option<u32> {
        crate::core::acf::parse_app_manifest(&std::fs::read_to_string(dir.path().join("appmanifest_1.acf")).unwrap()).state_flags
    }

    #[test]
    fn an_update_that_wrote_nothing_leaves_no_mark() {
        let (dir, mut update) = update(4);
        update.begin().unwrap();
        assert_eq!(flags(&dir), Some(6));
        update.give_up();
        assert_eq!(flags(&dir), Some(4));
    }

    #[test]
    fn a_half_written_game_stays_marked() {
        let (dir, mut update) = update(4);
        update.begin().unwrap();
        update.touch();
        update.give_up();
        assert_eq!(flags(&dir), Some(6));
    }

    #[test]
    fn a_mark_of_steam_stays() {
        let (dir, mut update) = update(6);
        update.begin().unwrap();
        update.give_up();
        assert_eq!(flags(&dir), Some(6));
    }

    #[test]
    fn old_files_go_at_the_end() {
        let (dir, update) = update(4);
        let root = dir.path().join("game");
        std::fs::create_dir_all(root.join("old")).unwrap();
        std::fs::write(root.join("old").join("file"), "x").unwrap();
        std::fs::write(dir.path().join("up"), "x").unwrap();
        update.finish(&root);
        assert!(!root.join("old").exists() && dir.path().join("up").exists());
    }
}
