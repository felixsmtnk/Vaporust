//! Launching games through Steam, updating them, stopping a game, closing Steam.

use crate::util::Locked as _;
use crate::*;

impl LauncherApp {
    /// Result messages (uninstalled, closed, launch error) - as a popup notification:
    /// the status bar at the bottom is gone, and launch progress is shown on the game page.
    pub(crate) fn status_popup(&mut self) {
        let st = self.launch_status.locked().clone();
        if st == self.status_seen {
            return;
        }
        let busy = self.launching.load(Ordering::Relaxed) || self.closing.load(Ordering::Relaxed);
        // While a game runs the text is launch progress (shown on the game page): it is not marked as
        // seen, so the result written just before "launching" turns off still pops up a frame later.
        if busy {
            return;
        }
        // "Удаляю...", "Прошу закрыться..." are progress, not a result: not shown.
        let in_progress = st.ends_with("...") || st.ends_with('…');
        if !busy && !in_progress && !st.is_empty() && st != tr!("Готово.", "Done.") {
            // The game in quotes - its image on the left, a click opens its page.
            // Russian texts use «», English ones "".
            let game = st
                .split_once('«')
                .and_then(|(_, rest)| rest.split_once('»'))
                .or_else(|| st.split_once('"').and_then(|(_, rest)| rest.split_once('"')))
                .map(|(name, _)| name)
                .and_then(|name| {
                    self.games
                        .iter()
                        .find(|g| g.name == name)
                        .map(|g| g.appid)
                });
            let kind = game.map_or(popup::Kind::Info, popup::Kind::Game);
            popup::push(kind, "Vaporust", st.clone());
        }
        self.status_seen = st;
    }

    /// Close the running game: gently (like the window's close button) or forcefully.
    pub(crate) fn stop_running(&mut self, appid: u32, force: bool) {
        let Some((id, name, dir)) = local::RUNNING.locked().clone() else { return };
        if id != appid {
            return;
        }
        // A non-Steam game: only its own process tree; a Steam game: the processes from its folder.
        let root = (*local::RUNNING_ROOT.locked()).filter(|(a, _)| *a == appid).map(|(_, p)| p);
        let n = match root {
            Some(pid) => local::stop_tree(pid, force),
            None if crate::custom::is_custom(appid) => 0,
            None => local::stop_game(&dir, force),
        };
        if !force {
            self.stop_asked = Some((appid, std::time::Instant::now()));
        }
        match (force, n > 0) {
            // Results are said right away: while the game runs the status line is launch progress.
            (true, _) => popup::push(popup::Kind::Info, "Vaporust", trf!("«{name}» закрыта принудительно.", "\"{name}\" was force-closed.")),
            (false, true) => *self.launch_status.locked() = trf!("Прошу «{name}» закрыться...", "Asking \"{name}\" to close..."),
            (false, false) => popup::push(popup::Kind::Info, "Vaporust", tr!("Процессы игры не найдены.", "Game processes not found.")),
        }
    }

    pub(crate) fn steam_running(&mut self) -> bool {
        let now = std::time::Instant::now();
        match self.steam_check {
            // A process snapshot costs ~5-7 ms - at most once per 5 s (when idle this is the main load).
            Some((t, v)) if now.duration_since(t) < std::time::Duration::from_secs(5) => v,
            _ => {
                let v = local::steam_running();
                self.steam_check = Some((now, v));
                v
            }
        }
    }

    /// Offline mode: clear Steam's offline flag when Steam is closed; without a connection -
    /// try to log in again once a minute.
    pub(crate) fn offline_tick(&mut self, net: &NetState) {
        if self.settings.steam_offline_set
            && !self.launching.load(Ordering::Relaxed)
            && !self.closing.load(Ordering::Relaxed)
            && !self.steam_running()
        {
            if let Some(s) = self.steam.clone() {
                if local::set_steam_offline(&s.dir, false).is_ok() {
                    self.settings.steam_offline_set = false;
                }
            }
        }
        if net.offline && !net.stay_offline && net.account.is_none() && !net.busy && !self.settings.local_mode {
            let due = self.offline_retry.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(60));
            if due {
                self.offline_retry = Some(std::time::Instant::now());
                let _ = self.tx.send(Cmd::Restore);
            }
        }
    }

    /// "Go online" after "Go offline".
    pub(crate) fn go_online(&mut self) {
        self.net.locked().stay_offline = false;
        self.offline_retry = Some(std::time::Instant::now());
        let _ = self.tx.send(Cmd::Restore);
    }

    pub(crate) fn close_steam(&mut self, ctx: &egui::Context) {
        let Some(steam) = self.steam.clone() else {
            return;
        };
        self.closing.store(true, Ordering::Relaxed);
        let (status, closing, ctx) = (self.launch_status.clone(), self.closing.clone(), ctx.clone());
        thread::spawn(move || {
            let set = |s: &str| {
                *status.locked() = s.to_string();
                ctx.request_repaint();
            };
            local::close_steam(&steam, &set);
            set(tr!("Steam закрыт.", "Steam closed."));
            closing.store(false, Ordering::Relaxed);
        });
        self.steam_check = None;
    }

    pub(crate) fn start(&mut self, appid: u32, ctx: &egui::Context) {
        // The section tour only looks: its clicks must not start, download or remove anything.
        if crate::tour::hidden() {
            return;
        }
        self.status_app = Some(appid);
        if custom::is_custom(appid) {
            self.launch_custom(appid);
            return;
        }
        // The library greys the button out, but a game is also started from the store, a desktop shortcut,
        // the gamepad mode, a plugin: files that are being written must not be played.
        if self.net.locked().install.as_ref().is_some_and(|i| i.active()) {
            popup::push(popup::Kind::Game(appid), "Vaporust", tr!("Недоступно, пока идет запуск или установка", "Unavailable while a launch or installation is in progress"));
            return;
        }
        // A shared game whose copies are all taken: the hidden Steam would show its message where nobody
        // sees it. The second press starts anyway (the list may be late).
        let busy = {
            let n = self.net.locked();
            family_busy(&n, appid).map(|ids| member_names(&n, &ids))
        };
        if let Some(who) = busy {
            if !self.family_warned.is_some_and(|(a, at)| a == appid && at.elapsed().as_secs() < 60) {
                self.family_warned = Some((appid, std::time::Instant::now()));
                popup::push(
                    popup::Kind::Game(appid),
                    tr!("Семейная копия занята", "The family copy is in use"),
                    trf!("Сейчас играет: {who}. Нажмите «Играть» еще раз, чтобы все равно попробовать.", "Playing now: {who}. Press Play again to try anyway."),
                );
                return;
            }
        }
        self.family_warned = None;
        self.steam_task(appid, ctx, false);
    }

    /// "Update" in the library: without Steam when possible; otherwise via the hidden Steam.
    pub(crate) fn start_update(&mut self, appid: u32, ctx: &egui::Context) {
        // The section tour only looks: its clicks must not start, download or remove anything.
        if crate::tour::hidden() {
            return;
        }
        if self.launching.load(Ordering::Relaxed) || self.closing.load(Ordering::Relaxed) {
            return; // Steam may be about to start: its files are not touched
        }
        let Some(game) = self.games.iter().find(|g| g.appid == appid).cloned() else { return };
        let acf = local::appmanifest_path(&game);
        let info = local::read_acf(&acf);
        // Waiting for a language change (chosen in "Properties") - Vaporust switches it itself (switch_language).
        let switching = info.language_pending();
        // Beta change - without Steam: the versions of the chosen branch for the installed depots.
        let beta = (info.user_beta != info.mounted_beta).then(|| info.user_beta.clone());
        let logged_in = self.net.locked().account.is_some();
        if self.settings.update_via_steam || !logged_in || self.settings.pinned.contains_key(&appid) {
            self.steam_task(appid, ctx, true);
            return;
        }
        if self.steam_running() {
            popup::push(popup::Kind::Game(appid), "Vaporust", tr!("Сначала закройте Steam (меню «Vaporust» - «Закрыть Steam»), потом нажмите «Обновить» еще раз.", "Close Steam first (\"Vaporust\" menu - \"Close Steam\"), then press \"Update\" again."));
            return;
        }
        if self.net.locked().install.as_ref().is_some_and(|i| i.active()) {
            popup::push(popup::Kind::Game(appid), "Vaporust", tr!("Сейчас идет другая загрузка - обновите игру, когда она закончится.", "Another download is running - update the game when it finishes."));
            return;
        }
        self.install_note.clear();
        if switching {
            // Language first (the beta, if also chosen, on the next "Update" click).
            let _ = self.tx.send(Cmd::SetLanguage { appid, name: game.name.clone(), acf, lang: info.user_language.clone() });
            return;
        }
        let _ = self.tx.send(Cmd::UpdateDirect { appid, name: game.name.clone(), acf, beta });
    }

    /// Update via the hidden Steam (as before).
    pub(crate) fn start_update_steam(&mut self, appid: u32, ctx: &egui::Context) {
        self.steam_task(appid, ctx, true);
    }

    /// "Play" or "Update": both tasks start the hidden Steam, so they go one at a time.
    pub(crate) fn steam_task(&mut self, appid: u32, ctx: &egui::Context, update: bool) {
        if self.launching.load(Ordering::Relaxed) || self.closing.load(Ordering::Relaxed) {
            return;
        }
        self.steam_closed_tick(true);
        // A game without Steam protection - launch directly (checkbox in "Properties").
        let (family, restricted) = {
            let net = self.net.locked();
            (is_family_only(&net, appid), net.restricted)
        };
        // Joining a friend goes through Steam even for such a game: only Steam passes the lobby on. A
        // request that did not lead to a launch is forgotten, so the next game is not sent there.
        let join = self.join_url.as_ref().is_some_and(|(a, _, at)| *a == appid && at.elapsed().as_secs() < 90);
        if !join {
            self.join_url = None;
        }
        if !update && !join && self.settings.no_steam.contains(&appid) && !family && !restricted {
            let net = self.net.locked().clone();
            self.direct_launch(appid, &net);
            return;
        }
        // A pinned version cannot be updated, and it must be prepared before launch.
        if self.settings.pinned.contains_key(&appid) {
            if update {
                *self.launch_status.locked() = tr!("Версия игры закреплена - открепите ее в «Свойствах», чтобы обновить.", "The game version is pinned - unpin it in \"Properties\" to update.").into();
                return;
            }
            let net = self.net.locked().clone();
            if !self.pin_gate(appid, &net) {
                return;
            }
        }
        let Some(steam) = self.steam.clone() else {
            return;
        };
        let Some(game) = self.games.iter().find(|g| g.appid == appid).cloned() else {
            return;
        };
        // No connection to Steam: let the hidden Steam start offline right away (without a question window).
        // The flag is cleared when Steam is closed again (offline_tick).
        if self.net.locked().offline && !self.steam_running() {
            match local::set_steam_offline(&steam.dir, true) {
                Ok(_) => self.settings.steam_offline_set = true,
                Err(e) => *self.launch_status.locked() = trf!("Автономный режим Steam не включен: {e}", "Steam offline mode was not turned on: {e}"),
            }
        }
        let opts = local::LaunchOptions {
            freeze_webhelper: self.freeze_webhelper,
            freeze_soft: self.settings.freeze_soft,
            freeze_exit: self.settings.freeze_exit && crate::exp::on(),
            steam_args: self.settings.steam_args.clone(),
            url: if update { None } else { self.join_url.take().map(|(_, url, _)| url) },
        };
        self.launching.store(true, Ordering::Relaxed);
        self.cancel.store(false, Ordering::Relaxed);
        let status = self.launch_status.clone();
        let launching = self.launching.clone();
        let cancel = self.cancel.clone();
        let rescan = self.rescan_needed.clone();
        let script = self.settings.scripts.get(&appid).cloned().unwrap_or_default();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let set = |s: &str| {
                *status.locked() = s.to_string();
                ctx.request_repaint();
            };
            let res = if update {
                local::update_via_steam(&steam, &game, opts, &cancel, &set)
            } else {
                // Launch scripts: a command before launch (we wait for it), after exit (we do not wait).
                if !script.before.trim().is_empty() {
                    set(tr!("Выполняю команду перед запуском...", "Running the pre-launch command..."));
                }
                let warn = scripts::run_before(&script, game.appid, &game.name, &game.dir, &cancel);
                let res = local::run_chain(&steam, &game, opts, &cancel, &set);
                let after = if res.is_ok() && !cancel.load(Ordering::Relaxed) {
                    scripts::run_after(&script, game.appid, &game.name, &game.dir)
                } else {
                    None
                };
                match (warn.or(after), res) {
                    (Some(w), Ok(msg)) => Ok(format!("{msg} {w}")),
                    (_, r) => r,
                }
            };
            match res {
                Ok(msg) => set(&msg),
                Err(e) => {
                    crate::errlog::write(if update { tr!("обновление", "update") } else { tr!("запуск", "launch") }, &format!("{}: {e}", game.name));
                    set(&e)
                }
            }
            launching.store(false, Ordering::Relaxed);
            // Steam may have updated games - rescan the disk and check for updates again.
            rescan.store(true, Ordering::Relaxed);
            ctx.request_repaint();
        });
    }
}
