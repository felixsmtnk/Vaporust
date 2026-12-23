//! Installed games: moving to another library, taking over files that are there already, turning DLCs on and off.

use super::appmanifest::{self, Record};
use super::job::{Job, Phase};
use super::*;
use crate::core::models::DlcState;
use crate::library::relocate::{self, MovePlan};

/// The lists of libraries, in which Steam also keeps what lies where.
fn library_lists() -> Vec<PathBuf> {
    let lists = crate::core::steam::steam_dir().map(|steam| crate::library::index_files(&steam).to_vec());
    lists.unwrap_or_default().into_iter().filter(|f| f.is_file()).collect()
}

/// Steam puts it right by itself when it starts, so an error is no obstacle.
fn list_game(lease: &Lease, lists: &[PathBuf], app: u32, library: &Path, size: u64) {
    for list in lists {
        let listed = lease.edit(list, |raw| Ok(relocate::update_libraryfolders_apps(raw, app, library, size).unwrap_or_else(|| raw.into())));
        if let Err(e) = listed {
            tracing::warn!("{e:#}");
        }
    }
}

impl SteamClient {
    /// Check whether a game can be moved. Counts its files, so it takes a while.
    pub async fn plan_move(&self, app: u32, manifest: &Path, library: &Path) -> Result<MovePlan> {
        let (manifest, library) = (manifest.to_path_buf(), library.to_path_buf());
        tokio::task::spawn_blocking(move || relocate::plan(app, &manifest, &library)).await?
    }

    pub async fn move_install(&self, plan: MovePlan, job: &Arc<Job>) -> Result<()> {
        let lists = library_lists();
        let mut files: Vec<&Path> = vec![&plan.src_manifest, &plan.dest_manifest];
        files.extend(lists.iter().map(PathBuf::as_path));
        let lease = self.lease_steam_files(&files).await?;
        job.begin(Phase::Moving, plan.total_bytes);
        let job = job.clone();
        tokio::task::spawn_blocking(move || {
            relocate::execute(&plan, &job.abort, |done, _| job.set_done(done))?;
            list_game(&lease, &lists, plan.appid, &plan.dest_library, plan.game_bytes);
            Ok(())
        })
        .await?
    }

    /// Tell Steam about a game whose files already lie in `library`. They count as the current
    /// version, so a check has to follow. Returns the new appmanifest.
    pub async fn import_game(&self, app: u32, library: &Path) -> Result<PathBuf> {
        let steamapps = library.join("steamapps");
        let manifest = steamapps.join(format!("appmanifest_{app}.acf"));
        if manifest.exists() {
            bail!("Steam already knows this game: {}", manifest.display());
        }
        let info = self.app_info(app).await?;
        let folder = info.install_dir().with_context(|| format!("Steam does not say what the folder of app {app} is called"))?;
        let root = steamapps.join("common").join(&folder);
        if !root.is_dir() {
            bail!("there are no files of the game in {}", root.display());
        }
        let depots = self.game_depots(app, &info, None).await?;
        let wanted = crate::core::steam::client_language().unwrap_or_default();
        let language = depots.chosen_language(&wanted, false);
        let picks = depots.for_install("public", language.as_deref().unwrap_or("english"), None, &HashMap::new(), &HashMap::new());
        // Whether the files of a DLC are there is not known.
        let depots: Vec<_> = picks.iter().filter(|p| p.required).map(|p| (p.depot, p.manifest, p.size)).collect();
        let lists = library_lists();
        let mut files: Vec<&Path> = vec![&manifest];
        files.extend(lists.iter().map(PathBuf::as_path));
        let lease = self.lease_steam_files(&files).await?;
        let (name, build) = (info.name(), info.build_id("public"));
        lease.rewrite(&manifest, |old| {
            Ok(appmanifest::record(old, &Record {
                appid: app,
                name: name.as_deref().unwrap_or(&folder),
                installdir: &folder,
                depots: &depots,
                buildid: build.as_deref(),
                language: language.as_deref(),
                owner: self.steam_id(),
                ..Default::default()
            }))
        })?;
        let size = tokio::task::spawn_blocking(move || crate::core::fsutil::dir_size(&root)).await?;
        list_game(&lease, &lists, app, library, size);
        Ok(manifest)
    }

    /// Turn a DLC of the game with this appmanifest on or off.
    pub async fn set_dlc_enabled(&self, manifest: &Path, dlc: u32, enabled: bool) -> Result<()> {
        let lease = self.lease_steam_files(&[manifest]).await?;
        lease.edit(manifest, |raw| Ok(appmanifest::with_dlc_enabled(raw, dlc, enabled)))
    }

    /// The DLCs of a game; `manifest` is its appmanifest, if it is installed.
    pub async fn dlc_states(&self, game: u32, manifest: Option<&Path>) -> Result<Vec<DlcState>> {
        let ids = self.app_info(game).await?.dlc_ids();
        let owned = self.owned_dlc(game, &ids).await?;
        let raw = manifest.and_then(|m| std::fs::read_to_string(m).ok()).unwrap_or_default();
        let installed: HashSet<u32> = appmanifest::dlc_depots(&raw).into_values().collect();
        let off = appmanifest::disabled_dlc(&raw);
        let state = |&id: &u32| DlcState { app_id: id, owned: owned.contains(&id), installed: installed.contains(&id), disabled: off.contains(&id) };
        Ok(ids.iter().map(state).collect())
    }

    /// Which of the DLCs the account can use with the game.
    pub(super) async fn owned_dlc(&self, game: u32, dlcs: &[u32]) -> Result<HashSet<u32>> {
        if dlcs.is_empty() {
            return Ok(HashSet::new());
        }
        let connection = self.require_connection()?;
        match licence_list::owned_apps(connection).await {
            Ok(Some(apps)) => return Ok(dlcs.iter().copied().filter(|&dlc| apps.owns_dlc(game, dlc)).collect()),
            Ok(None) => {}
            Err(e) => tracing::warn!("the licences are not read: {e:#}"),
        }
        // Without the list of licences: Steam gives a ticket only for what the account has.
        let mut owned = HashSet::new();
        for some in dlcs.chunks(8) {
            let mut asked = tokio::task::JoinSet::new();
            for &dlc in some {
                let connection = connection.clone();
                asked.spawn(async move { (dlc, client::app_ticket(&connection, dlc).await) });
            }
            while let Some(answer) = asked.join_next().await {
                if let (dlc, Ok(_)) = answer? {
                    owned.insert(dlc);
                }
            }
        }
        Ok(owned)
    }
}
