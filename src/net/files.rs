//! Game files: installing, downloading progress, changing the language, uninstalling a game that shares its folder.

use super::*;
use steam::core::error::{classify, ErrorKind};
use steam::core::paths::remove_files;
use steam::steam_client::{Job, Phase};
use std::path::Path;

#[allow(non_snake_case)]
pub(crate) fn CANCELLED() -> &'static str {
    tr!("Установка отменена. Скачанное сохранено, ее можно продолжить.", "Installation cancelled. What was downloaded is kept, it can be resumed.")
}

pub(crate) async fn run_install(
    client: SteamClient,
    appid: u32,
    library: PathBuf,
    language: Option<String>,
    abort: Arc<AtomicBool>,
    st: &Shared,
    ctx: &egui::Context,
) -> Result<(), String> {
    // Before downloading gigabytes: can the result be written at all?
    if !crate::local::can_write_library(&library) {
        return Err(crate::local::read_only_library(&library));
    }
    // If the download was hidden from Steam (pause/cancel) - put the appmanifest back.
    crate::local::unstash_manifest(&library, appid);
    set_install(st, ctx, |i| i.stage = tr!("Узнаю размер игры...", "Checking the game size...").into());
    let size = client
        .estimate_install_size(appid, language.as_deref())
        .await
        .map_err(|e| trf!("Не удалось узнать размер игры: {e:#}", "Could not get the game size: {e:#}"))?;
    // What is already downloaded (resuming an install) needs no space.
    let game_files = crate::local::installed_size(&library, appid);
    if let Some(e) = space_error(size, game_files, crate::local::free_space(&library)) {
        return Err(e);
    }
    set_install(st, ctx, |i| i.total = size);
    if abort.load(Ordering::Relaxed) {
        return Err(CANCELLED().into());
    }
    let job = Arc::new(Job::new(abort));
    let options = InstallOptions { library, language, ..Default::default() };
    watch(client.install_game(appid, options, &job), &job, CANCELLED(), st, ctx).await
}

/// Why an operation on files failed, in words for the user.
pub(crate) fn explain(e: &anyhow::Error) -> String {
    match classify(e).kind {
        ErrorKind::DiskFull => tr!("На диске не хватает места.", "There is not enough space on the disk.").into(),
        ErrorKind::SteamRunning => tr!("Steam открыт. Закройте его и попробуйте снова.", "Steam is open. Close it and try again.").into(),
        ErrorKind::SteamDownloading => tr!("Эту игру сейчас качает сам Steam.", "Steam itself is downloading this game now.").into(),
        ErrorKind::SharedFolder => tr!(
            "В этой папке лежат файлы и других игр, поэтому отдельно ее не перенести: другие игры перестали бы запускаться.",
            "Other games have files in this folder too, so it cannot be moved alone: the other games would stop working."
        )
        .into(),
        ErrorKind::AlreadyInstalled => tr!("В этой библиотеке уже есть папка или запись этой игры.", "This library already has a folder or a record of this game.").into(),
        ErrorKind::SteamConfigMismatch => tr!(
            "Файлы новые, но у этой игры есть настройки, которые понимает только Steam. Обновите ее через Steam.",
            "The files are current, but this game has settings only Steam understands. Update it through Steam."
        )
        .into(),
        ErrorKind::Offline | ErrorKind::NetworkTimeout | ErrorKind::Timeout => trf!("Нет связи со Steam: {e:#}", "No connection to Steam: {e:#}"),
        _ => trf!("Ошибка: {e:#}", "Error: {e:#}"),
    }
}

/// Wait for an operation of the library and show how it goes. `cancelled` is the text for a cancelled one.
pub(crate) async fn watch(
    work: impl std::future::Future<Output = anyhow::Result<()>>,
    job: &Job,
    cancelled: &str,
    st: &Shared,
    ctx: &egui::Context,
) -> Result<(), String> {
    let mut work = std::pin::pin!(work);
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    // The speed is measured over two seconds and smoothed.
    let (mut since, mut had, mut speed) = (Instant::now(), 0, 0.0);
    let mut phase = Phase::Preparing;
    loop {
        tokio::select! {
            done = &mut work => {
                return done.map_err(|e| if job.aborted() { cancelled.into() } else { explain(&e) });
            }
            _ = tick.tick() => {}
        }
        let fetched = job.fetched();
        if job.phase() != phase || fetched < had {
            (phase, since, had) = (job.phase(), Instant::now(), fetched);
        }
        let passed = since.elapsed().as_secs_f64();
        if passed >= 2.0 {
            let now = (fetched - had) as f64 / passed;
            speed = if speed == 0.0 { now } else { speed * 0.6 + now * 0.4 };
            (since, had) = (Instant::now(), fetched);
        }
        let stage = match phase {
            Phase::Preparing => tr!("Подготовка загрузки...", "Preparing the download..."),
            Phase::Downloading => tr!("Загрузка", "Download"),
            Phase::Verifying => tr!("Проверка файлов", "Verifying files"),
            Phase::Moving => tr!("Перенос файлов", "Moving files"),
        };
        set_install(st, ctx, |i| {
            i.stage = stage.into();
            if phase != Phase::Preparing {
                i.done = job.done();
                i.speed = speed;
            }
            if job.total() > 0 {
                i.total = job.total();
            }
        });
    }
}

/// A long operation on a game in the `install` slot (one at a time): progress bar at the bottom,
/// at the end - the result text and a disk rescan.
pub(crate) fn start_op<F, Fut>(appid: u32, name: String, done_text: &str, st: &Shared, ctx: &egui::Context, f: F)
where
    F: FnOnce(Arc<AtomicBool>) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<(), String>> + Send + 'static,
{
    if let Some(busy) = st.lock().unwrap().install.as_ref().filter(|i| i.active()).map(|i| i.name.clone()) {
        // One file operation at a time: said instead of silently dropping the request.
        crate::popup::push(
            crate::popup::Kind::Info,
            "Vaporust",
            trf!("«{name}»: сначала дождитесь окончания «{busy}» (загрузка или проверка файлов).", "\"{name}\": wait until \"{busy}\" finishes first (a download or a file check)."),
        );
        return;
    }
    let abort = Arc::new(AtomicBool::new(false));
    upd(st, ctx, |s| {
        s.install = Some(Install {
            appid,
            name,
            stage: tr!("Подготовка...", "Preparing...").into(),
            done: 0,
            total: 0,
            speed: 0.0,
            result: None,
            abort: abort.clone(),
            done_text: done_text.into(),
            download: false,
        });
    });
    let (st, ctx) = (st.clone(), ctx.clone());
    let mine = abort.clone();
    tokio::spawn(async move {
        let res = f(abort).await;
        upd(&st, &ctx, |s| {
            // Only into its own operation: after a logout another one may have started meanwhile.
            if let Some(i) = s.install.as_mut().filter(|i| Arc::ptr_eq(&i.abort, &mine)) {
                i.result = Some(res);
                i.speed = 0.0;
            }
            s.disk_changed += 1;
        });
    });
}

/// Load everything for the "Properties" window (in parallel, as it becomes ready).
pub(crate) fn load_props(client: &SteamClient, appid: u32, st: &Shared, ctx: &egui::Context) {
    upd(st, ctx, |s| {
        s.props.insert(appid, PropsData::default());
    });
    let set = move |st: &Shared, ctx: &egui::Context, f: Box<dyn FnOnce(&mut PropsData) + Send>| {
        upd(st, ctx, |s| f(s.props.entry(appid).or_default()));
    };

    {
        let (c, st, ctx) = (client.clone(), st.clone(), ctx.clone());
        spawn_session(async move {
            let info = c.app_info(appid).await.map_err(es);
            let languages = info.as_ref().map(|i| i.languages()).map_err(Clone::clone);
            // Steam does not show private (password) branches anyway until they are unlocked.
            let branches = info.as_ref().map_err(Clone::clone).map(|i| {
                let mut all: Vec<_> =
                    i.branches().into_iter().filter(|b| !b.private).map(|b| (b.name, Some(b.description).filter(|d| !d.is_empty()))).collect();
                if !all.iter().any(|b| b.0 == "public") {
                    all.push(("public".into(), None));
                }
                all
            });
            let depots = info.as_ref().map(|i| i.depots().into_iter().map(|d| (d.id, d)).collect()).map_err(Clone::clone);
            let rules = info.as_ref().map(|i| i.cloud_rules()).unwrap_or_default();
            set(&st, &ctx, Box::new(move |p| {
                (p.languages, p.branches, p.depots, p.cloud_rules) = (Some(languages), Some(branches), Some(depots), Some(rules));
            }));
        });
    }
    {
        let (c, st, ctx) = (client.clone(), st.clone(), ctx.clone());
        spawn_session(async move {
            let r = load_dlc(&c, appid).await;
            set(&st, &ctx, Box::new(move |p| p.dlc = Some(r)));
        });
    }
    {
        let (c, st, ctx) = (client.clone(), st.clone(), ctx.clone());
        spawn_session(async move {
            if let Ok(q) = c.cloud_quota(appid).await {
                set(&st, &ctx, Box::new(move |p| p.cloud_quota = Some(q)));
            }
            let r = cloud_files(&c, appid).await;
            set(&st, &ctx, Box::new(move |p| p.cloud = Some(r)));
        });
    }
}

/// Saves of the game in the cloud, new ones first.
pub(crate) async fn cloud_files(c: &SteamClient, appid: u32) -> Result<Vec<CloudFile>, String> {
    let mut files = c.cloud_saves(appid).await.map_err(es)?;
    files.sort_by_key(|f| std::cmp::Reverse(f.time));
    Ok(files.into_iter().map(|f| CloudFile { name: f.name, size: f.size, time: f.time }).collect())
}

/// The appmanifest of an installed game: in the libraries Steam lists.
pub(crate) async fn installed_manifest(appid: u32) -> Option<PathBuf> {
    let name = format!("appmanifest_{appid}.acf");
    steam::library::all_library_roots().await.into_iter().map(|root| root.join("steamapps").join(&name)).find(|p| p.is_file())
}

pub(crate) async fn load_dlc(c: &SteamClient, appid: u32) -> Result<Vec<DlcRow>, String> {
    let states = c.dlc_states(appid, installed_manifest(appid).await.as_deref()).await.map_err(es)?;
    Ok(states
        .into_iter()
        .map(|s| DlcRow { app_id: s.app_id, owned: s.owned, installed: s.installed, disabled: s.disabled })
        .collect())
}

/// Files of one version of a depot, as paths in the folder of the game.
async fn depot_files(c: &SteamClient, app: u32, depot: u32, manifest: u64) -> Result<Vec<String>, String> {
    c.depot_files(app, depot, manifest)
        .await
        .map_err(|e| trf!("список файлов хранилища {depot}: {e:#}", "file list of depot {depot}: {e:#}"))
}

/// Language change without Steam. `lang` - the new language (as in UserConfig: "russian", "english"...).
///
/// 1. Old-language depots are removed from appmanifest; if there were any - file verification
///    (the old language may have overwritten base files - verification restores the originals).
/// 2. Own new-language depots are downloaded.
///    Shared new-language depots (depotfromapp) - only as a link in SharedDepots, if the owner game
///    is already installed in the same library and has the depot; otherwise refused (Steam can do it).
/// 3. The original appmanifest is restored and edited: depots, language in UserConfig and MountedConfig,
///    StateFlags 4.
pub async fn switch_language(
    c: &SteamClient,
    appid: u32,
    acf: &Path,
    lang: &str,
    abort: &Arc<AtomicBool>,
    st: &Shared,
    ctx: &egui::Context,
) -> Result<(), String> {
    use crate::local;
    let job = Arc::new(Job::new(abort.clone()));
    let info = local::read_acf(acf);
    let branch = if info.user_beta.is_empty() { "public".to_string() } else { info.user_beta.clone() };
    let about = c
        .app_info(appid)
        .await
        .map_err(|e| trf!("Не удалось узнать языковые файлы игры: {e:#}", "Could not get the game's language files: {e:#}"))?;
    let depots: Vec<_> = about.depots().into_iter().filter(|d| !d.language.is_empty()).collect();
    let library = acf.parent().and_then(|p| p.parent()).ok_or(tr!("Не найдена папка библиотеки", "Library folder not found"))?.to_path_buf();
    let installed = local::installed_depots(acf);
    let shared = local::shared_depots(acf);
    let of_other_language = |d: &u32| depots.iter().any(|x| x.id == *d && x.language != lang);

    let mut edit = local::DepotEdit::default();
    // Old language: own depots - remove (with file verification), shared - remove the link.
    edit.remove_installed = installed.keys().copied().filter(of_other_language).collect();
    edit.remove_shared = shared.keys().copied().filter(of_other_language).collect();
    // New language.
    let mut new_own: Vec<u32> = Vec::new();
    for depot in &depots {
        let d = &depot.id;
        // The game itself may stand where a DLC would.
        let of_dlc = depot.dlc != 0 && depot.dlc != appid;
        if depot.language != lang || of_dlc || !depot.for_windows() || installed.contains_key(d) || shared.contains_key(d) {
            continue;
        }
        match depot.from_app {
            None => {
                depot.manifest(&branch).ok_or_else(|| trf!("Нет версии языкового хранилища {d} на ветке {branch}", "No version of language depot {d} on branch {branch}"))?;
                new_own.push(*d);
            }
            Some(owner) => {
                // Shared depot: fits only if the owner game is next to it and has it installed.
                let owner_acf = library.join("steamapps").join(format!("appmanifest_{owner}.acf"));
                if local::installed_depots(&owner_acf).contains_key(d) {
                    edit.add_shared.push((*d, owner));
                } else {
                    return Err(trf!(
                        "Этот язык ставится вместе с другой игрой (appid {owner}), которой нет в этой библиотеке \
                         или в ней нет этого языка. Смените язык через Steam: «Свойства» -> «Обновить через Steam».", "This language is installed with another game (appid {owner}) that is not in this library or lacks this language. Change the language through Steam: \"Properties\" -> \"Update via Steam\"."
                    ));
                }
            }
        }
    }

    let original = std::fs::read_to_string(acf).map_err(|e| trf!("Не удалось прочитать файл игры: {e}", "Could not read the game file: {e}"))?;
    let mut text = std::fs::read_to_string(acf).map_err(|e| trf!("Не удалось прочитать файл игры: {e}", "Could not read the game file: {e}"))?;
    let restore = |t: &str| -> Result<(), String> {
        crate::util::write_atomic(acf, t.as_bytes()).map_err(|e| trf!("Не удалось вернуть файл игры: {e}", "Could not restore the game file: {e}"))
    };
    // Some files are gone or not there yet. The old record with the new language chosen means "update
    // needed": the next try (or Steam) removes the old language and checks everything again.
    let unfinished = || {
        restore(&original)?;
        local::set_user_config(acf, "language", lang)
    };

    // 1. Remove the old language and verify files.
    if !edit.remove_installed.is_empty() {
        // As Steam does: delete old-language files that are not in the game's remaining depots
        // (shared ones included). If some list could not be obtained - delete nothing.
        if let Err(e) = remove_language_files(c, appid, acf, &library, &installed, &shared, &edit.remove_installed).await {
            eprintln!("old language files not removed: {e}");
        }
        local::edit_depot_lists(acf, &local::DepotEdit { remove_installed: edit.remove_installed.clone(), ..Default::default() })?;
        text = std::fs::read_to_string(acf).map_err(|e| trf!("Не удалось прочитать файл игры: {e}", "Could not read the game file: {e}"))?;
        set_install(st, ctx, |i| i.stage = tr!("Проверка файлов (после смены языка)", "Verifying files (after the language change)").into());
        let res = watch(c.verify_game(acf, &job), &job, tr!("Смена языка отменена.", "Language change cancelled."), st, ctx).await;
        if let Err(e) = res {
            unfinished()?;
            return Err(e);
        }
        restore(&text)?;
    }

    // 2. Download own new-language depots.
    if !new_own.is_empty() {
        let options = InstallOptions {
            library: library.clone(),
            language: Some(lang.to_string()),
            only: Some(new_own.clone()),
            branch: Some(branch.clone()).filter(|b| b != "public"),
            ..Default::default()
        };
        let res = watch(c.install_game(appid, options, &job), &job, tr!("Смена языка отменена.", "Language change cancelled."), st, ctx).await;
        if let Err(e) = res {
            unfinished()?;
            return Err(e);
        }
        let (got, sizes) = (local::installed_depots(acf), local::installed_depot_sizes(acf));
        restore(&text)?;
        for d in &new_own {
            let m = *got.get(d).ok_or_else(|| trf!("Языковое хранилище {d} не скачалось", "Language depot {d} was not downloaded"))?;
            edit.add_installed.push((*d, m, sizes.get(d).copied().unwrap_or(0)));
        }
    }

    // 3. Write the changes into the original appmanifest.
    local::edit_depot_lists(acf, &edit)?;
    local::set_user_config(acf, "language", lang)?;
    local::set_mounted_config(acf, "language", lang)?;
    // set_user_config marks "update needed" - the files are already in place.
    local::write_depot_versions(acf, &Default::default(), None, 4)?;
    Ok(())
}

/// Delete files of the `removed` depots that are in none of the game's remaining depots (own and shared).
pub(crate) async fn remove_language_files(
    c: &SteamClient,
    appid: u32,
    acf: &Path,
    library: &Path,
    installed: &std::collections::BTreeMap<u32, u64>,
    shared: &std::collections::BTreeMap<u32, u32>,
    removed: &[u32],
) -> Result<usize, String> {
    let text = std::fs::read_to_string(acf).map_err(es)?;
    let installdir = text
        .lines()
        .find_map(|l| {
            let t = l.trim();
            t.to_lowercase().starts_with("\"installdir\"").then(|| t.rsplit('"').nth(1).unwrap_or("").to_string())
        })
        .filter(|d| !d.is_empty())
        .ok_or(tr!("нет installdir", "no installdir"))?;
    let game_dir = library.join("steamapps").join("common").join(installdir);
    let mut keep = std::collections::HashSet::new();
    for (d, m) in installed.iter().filter(|(d, _)| !removed.contains(d)) {
        keep.extend(depot_files(c, appid, *d, *m).await?.iter().map(|f| file_key(f)));
    }
    for (d, owner) in shared {
        let owner_acf = library.join("steamapps").join(format!("appmanifest_{owner}.acf"));
        let m = *crate::local::installed_depots(&owner_acf)
            .get(d)
            .ok_or(trf!("неизвестна версия общего хранилища {d}", "unknown version of shared depot {d}"))?;
        keep.extend(depot_files(c, *owner, *d, m).await?.iter().map(|f| file_key(f)));
    }
    let mut gone = Vec::new();
    for d in removed {
        let Some(m) = installed.get(d) else { continue };
        // Windows file names do not depend on letter case: compare in one form.
        gone.extend(depot_files(c, appid, *d, *m).await?.into_iter().filter(|f| !keep.contains(&file_key(f))));
    }
    let mut n = 0;
    remove_files(&game_dir, &gone, |p| n += usize::from(std::fs::remove_file(p).is_ok()));
    Ok(n)
}

/// The game's appmanifest in steamapps: normal or hidden from Steam (an unfinished Vaporust download).
pub(crate) fn manifest_of(steamapps: &Path, appid: u32) -> std::path::PathBuf {
    let acf = steamapps.join(format!("appmanifest_{appid}.acf"));
    if acf.exists() {
        return acf;
    }
    steamapps.join(format!("appmanifest_{appid}{}", crate::local::STASH_EXT))
}

/// Uninstall a game that shares its folder with other games (for example Counter-Strike, Half-Life,
/// Blue Shift and Opposing Force live in one common\Half-Life folder). Only files of this game's
/// depots that the neighbor games do not have are deleted; folders left empty are removed too.
/// File lists come from Steam; if even one cannot be obtained - nothing is deleted.
pub(crate) async fn uninstall_shared(
    c: &SteamClient,
    appid: u32,
    game_dir: &Path,
    others: &[u32],
) -> Result<usize, String> {
    let steamapps = game_dir
        .parent()
        .and_then(Path::parent)
        .ok_or(tr!("неверная папка игры", "wrong game folder"))?
        .to_path_buf();
    let remove = shared_remove_list(c, appid, &steamapps, others).await?;
    remove_listed(appid, game_dir, &steamapps, &remove)
}

/// Which files (paths inside the game folder) to delete for a game in a shared folder: its depot files
/// that the neighbors do not have. Deletes nothing.
pub(crate) async fn shared_remove_list(
    c: &SteamClient,
    appid: u32,
    steamapps: &Path,
    others: &[u32],
) -> Result<Vec<String>, String> {
    let steamapps = steamapps.to_path_buf();
    let my_acf = manifest_of(&steamapps, appid);
    let installed = crate::local::installed_depots(&my_acf);
    // Neighbors' files (their own and shared depots) - not touched.
    let mut keep = std::collections::HashSet::new();
    // This game's depots used by neighbors (their SharedDepots) - not touched either.
    let mut protected = std::collections::HashSet::new();
    for &other in others {
        let acf = manifest_of(&steamapps, other);
        for (d, m) in crate::local::installed_depots(&acf) {
            keep.extend(depot_files(c, other, d, m).await?.iter().map(|f| file_key(f)));
        }
        for (d, owner) in crate::local::shared_depots(&acf) {
            if owner == appid {
                protected.insert(d);
            }
            let owner_acf = manifest_of(&steamapps, owner);
            if let Some(m) = crate::local::installed_depots(&owner_acf).get(&d) {
                keep.extend(depot_files(c, owner, d, *m).await?.iter().map(|f| file_key(f)));
            }
        }
    }
    // Collect all lists first, then delete: on a network error the disk stays as it was.
    let mut remove = Vec::new();
    for (d, m) in installed.iter().filter(|(d, _)| !protected.contains(d)) {
        for f in depot_files(c, appid, *d, *m).await? {
            if !keep.contains(&file_key(&f)) {
                remove.push(f);
            }
        }
    }
    Ok(remove)
}

/// Delete the listed files, emptied folders, the unfinished download and the appmanifest.
pub(crate) fn remove_listed(
    appid: u32,
    game_dir: &Path,
    steamapps: &Path,
    remove: &[String],
) -> Result<usize, String> {
    let mut n = 0;
    let mut failed = None;
    // A file in use: the record of the game stays, so the uninstall can be repeated.
    remove_files(game_dir, remove, |p| match std::fs::remove_file(p) {
        Ok(()) => n += 1,
        Err(e) => failed = Some(trf!("не удалось удалить {}: {e}", "could not delete {}: {e}", p.display())),
    });
    if let Some(e) = failed {
        return Err(e);
    }
    let _ = std::fs::remove_dir_all(steamapps.join("downloading").join(appid.to_string()));
    for f in [
        steamapps.join(format!("appmanifest_{appid}.acf")),
        steamapps.join(format!("appmanifest_{appid}{}", crate::local::STASH_EXT)),
    ] {
        if f.exists() {
            std::fs::remove_file(&f).map_err(|e| trf!("не удалось удалить {}: {e}", "could not delete {}: {e}", f.display()))?;
        }
    }
    Ok(n)
}

/// A depot file name in the form used for comparing: lower case, forward slashes
/// (NTFS does not tell "Data/Voice.pak" from "data/voice.pak").
pub(crate) fn file_key(f: &str) -> String {
    f.replace('\\', "/").to_lowercase()
}

#[cfg(test)]
mod path_tests {
    #[test]
    fn depot_paths() {
        assert_eq!(super::file_key(r"Data\Voice.PAK"), "data/voice.pak");
    }
}

/// Runs a file copy off the network thread; `work` reports (copied, total) and the speed is counted here.
pub(crate) async fn blocking_copy(
    st: Shared,
    ctx: egui::Context,
    work: impl FnOnce(&mut dyn FnMut(u64, u64)) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let start = std::time::Instant::now();
        let mut shown = start;
        work(&mut |done, total| {
            let now = std::time::Instant::now();
            if now.duration_since(shown).as_millis() < 250 && done < total {
                return;
            }
            shown = now;
            let speed = done as f64 / start.elapsed().as_secs_f64().max(0.1);
            set_install(&st, &ctx, |i| {
                i.stage = tr!("Копирую файлы...", "Copying files...").into();
                (i.done, i.total, i.speed) = (done, total, speed);
            });
        })
    })
    .await
    .map_err(|e| e.to_string())?
}
