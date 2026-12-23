//! Installing, updating and checking games.

use super::appinfo::AppInfo;
use super::appmanifest::{self, Record};
use super::builds::Manifests;
use super::cdn::{Content, Order, cancelled};
use super::depots::{Depots, Pick, drop_failed};
use super::in_place::{self, Target};
use super::job::{Job, Phase};
use super::stage::{self, Takeover};
use super::*;
use crate::core::acf::{AppManifest, installed_depots, parse_app_manifest};
use crate::core::error::{ErrorKind, TypedError};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// What to install and where.
#[derive(Debug, Clone, Default)]
pub struct InstallOptions {
    /// The library folder. A DLC goes to where its game is.
    pub library: PathBuf,
    /// In Steam's words ("german"). None - the one chosen in Steam.
    pub language: Option<String>,
    /// Only these depots; the others stay as they are.
    pub only: Option<Vec<u32>>,
    /// Other than the current versions, usually older; then Steam is asked not to update the game by itself.
    pub versions: HashMap<u32, u64>,
    /// None - the one the game is on.
    pub branch: Option<String>,
}

/// Depot, manifest, size.
type Done = Vec<(u32, u64, u64)>;

/// An installed game, as its appmanifest tells.
struct Installed {
    app: u32,
    manifest: PathBuf,
    raw: String,
    record: AppManifest,
    depots: HashMap<u64, u64>,
    root: PathBuf,
}

impl Installed {
    fn read(manifest: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(manifest).with_context(|| format!("no record of the game: {}", manifest.display()))?;
        let record = parse_app_manifest(&raw);
        let app = record.app_id.context("the record of the game has no number of the app")?;
        let folder = record.install_dir.as_deref().context("the record of the game has no folder")?;
        let steamapps = manifest.parent().context("the record of the game is not in a library")?;
        let root = crate::library::resolve_install_dir(steamapps, folder);
        Ok(Self { app, manifest: manifest.to_path_buf(), depots: installed_depots(&raw), root, record, raw })
    }
}

/// The records of a game in every library: Steam may be downloading it in another one.
async fn records_of(app: u32, manifest: &Path) -> Vec<PathBuf> {
    let name = format!("appmanifest_{app}.acf");
    let others = crate::library::all_library_roots().await.into_iter().map(|root| root.join("steamapps").join(&name));
    std::iter::once(manifest.to_path_buf()).chain(others.filter(|p| p != manifest)).collect()
}

/// Leave out the depots the account has no right to; find out before the download whether Steam
/// still gives out the versions asked for.
async fn check_access(content: &Content, picks: &mut Vec<Pick>) -> Result<()> {
    let mut asked = tokio::task::JoinSet::new();
    for pick in picks.iter().cloned() {
        let content = content.clone();
        asked.spawn(async move {
            let mut result = content.key(pick.app, pick.depot).await.map(|_| ());
            if result.is_ok() && pick.pinned && content.pass(pick.app, pick.depot, pick.manifest).await.is_none() {
                result = Err(anyhow!("Steam does not give out version {} any more: it is too old", pick.manifest));
            }
            (pick.depot, result)
        });
    }
    let mut errors = HashMap::new();
    while let Some(answer) = asked.join_next().await {
        if let (depot, Err(e)) = answer? {
            errors.insert(depot, e);
        }
    }
    drop_failed(picks, &errors)
}

struct Fetch<'a> {
    picks: &'a [Pick],
    to: &'a Path,
    verify: bool,
    only: Option<Arc<HashSet<String>>>,
    /// Lists of files that are read already.
    manifests: &'a Manifests,
}

/// Download, one depot after another: of two with the same file the later one wins.
/// `watch` is asked from time to time whether Steam has taken the game over.
async fn fetch(content: &Content, f: Fetch<'_>, job: &Arc<Job>, watch: impl Fn() -> Option<Takeover>) -> Result<Done> {
    let size = |p: &Pick| f.manifests.get(&(p.depot, p.manifest)).map_or(p.size, |m| m.original_size());
    job.begin(if f.verify { Phase::Verifying } else { Phase::Downloading }, f.picks.iter().map(size).sum());
    let halt = Arc::new(AtomicBool::new(job.aborted()));
    let work = async {
        let mut done = Vec::new();
        for pick in f.picks {
            if halt.load(Relaxed) {
                return Err(cancelled());
            }
            let read;
            let manifest = match f.manifests.get(&(pick.depot, pick.manifest)) {
                Some(manifest) => manifest,
                None => {
                    read = content.manifest(pick.app, pick.depot, pick.manifest).await?;
                    job.correct(pick.size, read.original_size());
                    &read
                }
            };
            let order = Order { app: pick.app, manifest, to: f.to, verify: f.verify, only: f.only.clone() };
            content.download(order, job, &halt).await?;
            done.push((pick.depot, pick.manifest, manifest.original_size()));
        }
        Ok(done)
    };
    let stop = async {
        for turn in 1u32.. {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if job.aborted() {
                return cancelled();
            }
            if turn.is_multiple_of(50)
                && let Some(how) = watch()
            {
                return stage::taken_over(&how);
            }
        }
        unreachable!()
    };
    let mut work = std::pin::pin!(work);
    let why = tokio::select! {
        done = &mut work => return done,
        why = stop => why,
    };
    // Let it finish the pieces it is writing.
    halt.store(true, Relaxed);
    let _ = tokio::time::timeout(Duration::from_secs(5), work).await;
    Err(why)
}

impl SteamClient {
    /// Install a game or a DLC, go on with an interrupted installation, or change the version.
    pub async fn install_game(&self, app: u32, options: InstallOptions, job: &Arc<Job>) -> Result<()> {
        let info = self.app_info(app).await?;
        if let Some(game) = self.dlc_parent(&info).await? {
            return self.install_dlc(game, app, &info, &options.library, job).await;
        }
        let steamapps = options.library.join("steamapps");
        let manifest = steamapps.join(format!("appmanifest_{app}.acf"));
        let old = std::fs::read_to_string(&manifest).ok();
        let record = parse_app_manifest(old.as_deref().unwrap_or(""));
        let common = steamapps.join("common");
        let folder = record
            .install_dir
            .clone()
            .filter(|dir| common.join(dir).is_dir())
            .or_else(|| info.install_dir())
            .with_context(|| format!("Steam does not say what the folder of app {app} is called"))?;
        let records = records_of(app, &manifest).await;
        stage::refuse_while_steam_downloads(&records)?;

        let depots = self.game_depots(app, &info, None).await?;
        let wanted = self.wanted_language(options.language.as_deref(), record.language.as_deref()).await;
        let language = depots.chosen_language(&wanted, options.language.is_some());
        let installed = old.as_deref().map(installed_depots).unwrap_or_default();
        let branch = options.branch.as_deref().unwrap_or(&record.active_branch);
        let mut picks = depots.for_install(branch, language.as_deref().unwrap_or("english"), options.only.as_deref(), &options.versions, &installed);
        let off = old.as_deref().map(appmanifest::disabled_dlc).unwrap_or_default();
        picks.retain(|p| p.pinned || p.dlc.is_none_or(|dlc| !off.contains(&dlc)));
        if picks.is_empty() {
            bail!("the game has no files for Windows");
        }

        let dlc = picks.iter().filter_map(|p| Some((p.depot, p.dlc?))).collect();
        let (name, build) = (info.name().or_else(|| record.display_name()), info.build_id(branch));
        let write = |old: Option<&str>, done: &Done| {
            appmanifest::record(old, &Record {
                appid: app,
                name: name.as_deref().unwrap_or(&folder),
                installdir: &folder,
                depots: done,
                dlc: HashMap::clone(&dlc),
                buildid: build.as_deref(),
                pin: !options.versions.is_empty(),
                language: language.as_deref(),
                owner: self.steam_id(),
                partial: options.only.is_some(),
            })
        };
        self.fetch_and_record(app, &manifest, &common.join(&folder), &records, picks, &depots, write, job).await
    }

    async fn install_dlc(&self, game: u32, dlc: u32, info: &AppInfo, library: &Path, job: &Arc<Job>) -> Result<()> {
        let name = format!("appmanifest_{game}.acf");
        let mut places = vec![library.to_path_buf()];
        places.extend(crate::library::all_library_roots().await);
        let manifest = places.into_iter().map(|root| root.join("steamapps").join(&name)).find(|p| p.is_file());
        let here = Installed::read(&manifest.with_context(|| format!("DLC {dlc} needs its game (app {game}) installed first"))?)?;
        let records = records_of(game, &here.manifest).await;
        stage::refuse_while_steam_downloads(&records)?;

        let tagged = appmanifest::dlc_depots(&here.raw);
        let of_game = here.depots.keys().filter_map(|&d| u32::try_from(d).ok()).filter(|d| !tagged.contains_key(d)).collect();
        let depots = self.dlc_depots(game, dlc, info, &of_game).await?;
        let wanted = self.wanted_language(None, here.record.language.as_deref()).await;
        let language = depots.chosen_language(&wanted, false).unwrap_or_else(|| "english".into());
        let picks = depots.for_install(&here.record.active_branch, &language, None, &HashMap::new(), &here.depots);
        if picks.is_empty() {
            // Its files came with the game.
            let lease = stage::lease_to_apply(self, &here.manifest).await?;
            return lease.edit(&here.manifest, |raw| Ok(appmanifest::with_dlc(raw, dlc, &[])));
        }
        let write = |old: Option<&str>, done: &Done| appmanifest::with_dlc(old.unwrap_or(&here.raw), dlc, done);
        self.fetch_and_record(dlc, &here.manifest, &here.root, &records, picks, &depots, write, job).await
    }

    /// Bring the installed depots of a game up to date.
    pub async fn update_game(&self, manifest: &Path, job: &Arc<Job>) -> Result<()> {
        let here = Installed::read(manifest)?;
        let records = records_of(here.app, manifest).await;
        stage::refuse_while_steam_downloads(&records)?;
        let info = self.app_info(here.app).await?;
        let (depots, picks) = self.current_versions(&here, &info).await?;
        if picks.is_empty() {
            bail!("Steam does not list the installed files of this game any more");
        }
        let same = picks.iter().all(|p| here.depots.get(&u64::from(p.depot)) == Some(&p.manifest));
        if same && here.record.update_pending() {
            // It wants other depots than those installed: of a chosen language, for example.
            bail!(TypedError::new(ErrorKind::SteamConfigMismatch, "the files are current, but Steam wants others: update the game in Steam"));
        }
        let (name, build) = (info.name(), info.build_id(&here.record.active_branch));
        let folder = here.record.install_dir.clone().unwrap_or_default();
        let write = |old: Option<&str>, done: &Done| {
            appmanifest::record(old, &Record {
                appid: here.app,
                name: name.as_deref().unwrap_or(&folder),
                installdir: &folder,
                depots: done,
                buildid: build.as_deref(),
                owner: self.steam_id(),
                partial: true,
                ..Default::default()
            })
        };
        self.fetch_and_record(here.app, manifest, &here.root, &records, picks, &depots, write, job).await
    }

    /// Read every file of a game and download again what is wrong.
    pub async fn verify_game(&self, manifest: &Path, job: &Arc<Job>) -> Result<()> {
        let here = Installed::read(manifest)?;
        let records = records_of(here.app, manifest).await;
        stage::refuse_while_steam_downloads(&records)?;
        let info = self.app_info(here.app).await?;
        let (depots, _) = self.current_versions(&here, &info).await?;
        let mut picks = depots.for_verify(&here.depots);
        mark_dlc(&mut picks, &here.raw);
        if picks.is_empty() {
            bail!("the record of the game names no installed files");
        }
        let content = self.content().await?;
        check_access(&content, &mut picks).await?;
        let work = Fetch { picks: &picks, to: &here.root, verify: true, only: None, manifests: &Manifests::new() };
        fetch(&content, work, job, || stage::steam_at_work(&records)).await.map(|_| ())
    }

    /// The installed depots of a game as they are now on Steam's servers.
    async fn current_versions(&self, here: &Installed, info: &AppInfo) -> Result<(Depots, Vec<Pick>)> {
        let mut depots = self.game_depots(here.app, info, Some(&here.depots)).await?;
        // Some DLCs keep their depots to themselves.
        let known: HashSet<u32> = info.depots().iter().map(|d| d.id).collect();
        let theirs: HashSet<u32> = appmanifest::dlc_depots(&here.raw).into_iter().filter(|(d, _)| !known.contains(d)).map(|(_, dlc)| dlc).collect();
        for dlc in theirs {
            match self.app_info(dlc).await {
                Ok(info) => depots.extend(self.game_depots(dlc, &info, Some(&here.depots)).await?),
                Err(e) => tracing::warn!("DLC {dlc} stays as it is: {e:#}"),
            }
        }
        let mut picks = depots.for_update(&here.depots, &here.record.active_branch);
        mark_dlc(&mut picks, &here.raw);
        Ok((depots, picks))
    }

    #[allow(clippy::too_many_arguments)]
    async fn fetch_and_record(
        &self,
        app: u32,
        manifest: &Path,
        root: &Path,
        records: &[PathBuf],
        mut picks: Vec<Pick>,
        depots: &Depots,
        write: impl Fn(Option<&str>, &Done) -> String,
        job: &Arc<Job>,
    ) -> Result<()> {
        let content = self.content().await?;
        check_access(&content, &mut picks).await?;
        std::fs::create_dir_all(root).with_context(|| format!("no folder {}", root.display()))?;
        let old = std::fs::read_to_string(manifest).ok();
        let none = Manifests::new();
        let installed = old.as_deref().is_some_and(|raw| !installed_depots(raw).is_empty());
        let lease = if !installed {
            // Nothing to spoil yet.
            let work = Fetch { picks: &picks, to: root, verify: false, only: None, manifests: &none };
            let done = fetch(&content, work, job, || stage::steam_at_work(records)).await?;
            let lease = stage::lease_to_apply(self, manifest).await?;
            return lease.rewrite(manifest, |old| Ok(write(old, &done)));
        } else {
            in_place::choose(self, &content, manifest, app, root, &mut picks, depots).await?
        };
        match lease {
            Target::Beside(stage) => {
                let work = Fetch { picks: &picks, to: &stage.dir, verify: false, only: Some(stage.changed.clone()), manifests: &stage.manifests };
                let watch = || stage::steam_at_work(records).or_else(|| stage.takeover(crate::core::steam::is_running));
                let done = fetch(&content, work, job, watch).await?;
                if stage.nothing_to_move() && old.as_deref().is_some_and(|old| write(Some(old), &done) == old) {
                    stage.discard();
                    return Ok(());
                }
                let lease = stage::lease_to_apply(self, manifest).await?;
                let versions: Vec<(u32, u64)> = done.iter().map(|d| (d.0, d.1)).collect();
                let (stage, lease) = tokio::task::spawn_blocking(move || stage.commit(&lease, &versions).map(|()| (stage, lease))).await??;
                lease.rewrite(manifest, |old| Ok(write(old, &done)))?;
                tokio::task::spawn_blocking(move || stage.discard()).await?;
                Ok(())
            }
            Target::Into(mut update) => {
                update.begin()?;
                let work = Fetch { picks: &picks, to: root, verify: false, only: None, manifests: &none };
                let done = fetch(&content, work, job, || stage::steam_at_work(records)).await;
                if job.done() > 0 {
                    update.touch();
                }
                match done {
                    Ok(done) => update.finish(root).rewrite(manifest, |old| Ok(write(old, &done))),
                    Err(e) => {
                        update.give_up();
                        Err(e)
                    }
                }
            }
        }
    }

    /// The language to look for: chosen now, chosen for the game, that of Steam, that of the settings.
    async fn wanted_language(&self, chosen: Option<&str>, of_game: Option<&str>) -> String {
        let steam = || crate::core::steam::client_language();
        let given = chosen.or(of_game).map(str::to_string).filter(|l| !l.trim().is_empty()).or_else(steam);
        match given {
            Some(language) => language,
            None => LauncherConfig::load().await.ok().and_then(|c| c.language).unwrap_or_else(|| "english".into()),
        }
    }

    /// Bytes a game takes on the disk with the DLCs the account has.
    pub async fn estimate_install_size(&self, app: u32, language: Option<&str>) -> Result<u64> {
        let info = self.app_info(app).await?;
        let depots = match self.dlc_parent(&info).await? {
            Some(game) => self.dlc_depots(game, app, &info, &HashSet::new()).await?,
            None => self.game_depots(app, &info, None).await?,
        };
        let wanted = self.wanted_language(language, None).await;
        let language = depots.chosen_language(&wanted, language.is_some()).unwrap_or_else(|| "english".into());
        let picks = depots.for_install("public", &language, None, &HashMap::new(), &HashMap::new());
        let dlcs: Vec<u32> = picks.iter().filter_map(|p| p.dlc).collect();
        let owned = self.owned_dlc(app, &dlcs).await?;
        Ok(picks.iter().filter(|p| p.dlc.is_none_or(|dlc| owned.contains(&dlc))).map(|p| p.size).sum())
    }

    /// The licence agreements of a game.
    pub async fn eulas(&self, app: u32) -> Result<Vec<super::appinfo::Eula>> {
        Ok(self.app_info(app).await?.eulas())
    }

    /// The languages a game can be installed in, and the one an installation takes by itself.
    pub async fn install_languages(&self, app: u32) -> Result<(Vec<String>, String)> {
        let info = self.app_info(app).await?;
        let depots = self.game_depots(app, &info, None).await?;
        let wanted = self.wanted_language(None, None).await;
        Ok((depots.languages(), depots.chosen_language(&wanted, false).unwrap_or_else(|| "english".into())))
    }

    /// Which of the installed games, given by their appmanifests, are not up to date.
    pub async fn games_needing_update(&self, manifests: &[PathBuf]) -> Result<Vec<u32>> {
        let games: Vec<Installed> = manifests.iter().filter_map(|m| Installed::read(m).ok()).collect();
        let infos = self.app_infos(&games.iter().map(|g| g.app).collect::<Vec<_>>()).await?;
        let mut out = Vec::new();
        for game in games {
            let Some(info) = infos.get(&game.app) else { continue };
            let newer = match self.game_depots(game.app, info, Some(&game.depots)).await {
                Ok(depots) => {
                    let current = depots.for_update(&game.depots, &game.record.active_branch);
                    current.iter().any(|p| game.depots.get(&u64::from(p.depot)) != Some(&p.manifest))
                }
                Err(e) => {
                    tracing::warn!("app {}: {e:#}", game.app);
                    game.record.update_pending()
                }
            };
            if newer || (game.record.update_pending() && game.depots.is_empty()) {
                out.push(game.app);
            }
        }
        Ok(out)
    }

    /// The current versions of the depots of a game in a branch, and the number of its build.
    pub async fn latest_depot_versions(&self, app: u32, branch: &str) -> Result<(HashMap<u32, u64>, Option<String>)> {
        let info = self.app_info(app).await?;
        let depots = self.game_depots(app, &info, None).await?;
        Ok((depots.versions(branch), info.build_id(branch)))
    }

    /// The files of a depot in one version, as their paths in the folder of the game.
    pub async fn depot_files(&self, app: u32, depot: u32, manifest: u64) -> Result<Vec<String>> {
        let manifest = self.content().await?.manifest(app, depot, manifest).await?;
        Ok(manifest.files().iter().map(|f| f.full_path()).collect())
    }
}

/// An update or a check goes on without a DLC the account has lost.
fn mark_dlc(picks: &mut [Pick], raw: &str) {
    let tagged = appmanifest::dlc_depots(raw);
    for pick in picks {
        if let Some(&dlc) = tagged.get(&pick.depot) {
            pick.dlc = Some(dlc);
            pick.required = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installed_game_is_read_from_its_record() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("appmanifest_5.acf");
        assert!(Installed::read(&manifest).is_err());
        let write = |folder: &str| {
            let raw = format!("\"AppState\" {{ \"appid\" \"5\" \"installdir\" \"{folder}\" \"InstalledDepots\" {{ \"6\" {{ \"manifest\" \"7\" }} }} }}");
            std::fs::write(&manifest, raw).unwrap();
        };
        write("Game");
        let game = Installed::read(&manifest).unwrap();
        assert_eq!((game.app, game.root, game.depots), (5, dir.path().join("common").join("Game"), HashMap::from([(6, 7)])));
        write("..");
        assert!(Installed::read(&manifest).is_err());
    }

    #[test]
    fn depots_of_a_dlc_can_be_missed() {
        let mut picks = [Pick { depot: 1, required: true, ..Default::default() }, Pick { depot: 2, required: true, ..Default::default() }];
        mark_dlc(&mut picks, "\"AppState\" { \"InstalledDepots\" { \"1\" { \"manifest\" \"1\" } \"2\" { \"manifest\" \"1\" \"dlcappid\" \"9\" } } }");
        assert_eq!(picks.map(|p| (p.required, p.dlc)), [(true, None), (false, Some(9))]);
    }
}
