//! Uninstalling a game from disk: confirmation (from the game menu and from "Properties") and the removal itself.
//!
//! Always the folder shown to the user (local::uninstall_files), never "the game with this number":
//! a game can be installed in two libraries, and an unfinished download is hidden from Steam
//! (see local::stash_manifest).

use crate::util::Locked as _;
use crate::net::{Cmd, NetState};
use crate::{local, LauncherApp};
use eframe::egui;
use std::sync::atomic::Ordering;

impl LauncherApp {
    /// Ask for uninstall confirmation. The size comes from appmanifest, and if it is 0 there
    /// (an unfinished game) - it is counted by the folder.
    pub(crate) fn ask_uninstall(&mut self, appid: u32, name: String) {
        if crate::custom::is_custom(appid) {
            self.uninstall_ask = Some((appid, name, 0));
            return;
        }
        let shared = !self.neighbours(appid).is_empty();
        let Some(g) = self.games.iter().find(|g| g.appid == appid) else { return };
        // A folder shared with other games: its size is not this game's size.
        let size = if (g.size > 0 && g.ready) || shared { g.size } else { crate::downloads::partial_size(g) };
        self.uninstall_ask = Some((appid, name, size));
    }

    /// Confirmation window (on top of the main window).
    pub(crate) fn uninstall_dialog(&mut self, ctx: &egui::Context, net: &NetState) {
        let Some((appid, name, mut size)) = self.uninstall_ask.clone() else { return };
        let custom = crate::custom::is_custom(appid);
        if size == 0 && !custom {
            // An unfinished game: its folder is counted in another thread.
            size = self.games.iter().find(|g| g.appid == appid).filter(|g| !g.ready).map_or(0, crate::downloads::partial_size);
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        let steam_running = !custom && self.steam_running();
        // With Steam open an installed game can be uninstalled; an unfinished one Steam may be downloading itself.
        // Own unfinished one (started in Vaporust) - Steam does not download it, it can be removed.
        let ready = self.games.iter().find(|g| g.appid == appid).is_some_and(|g| g.ready) || self.settings.holding.contains(&appid);
        // Only this game itself blocks it (another running one does not) and Steam closing.
        let this_running = local::RUNNING.locked().as_ref().is_some_and(|r| r.0 == appid);
        let busy = this_running || (!custom && self.closing.load(Ordering::Relaxed));
        let downloading = net.install.as_ref().is_some_and(|i| i.active() && i.appid == appid);
        let neighbours = self.neighbours(appid);
        let mut close = crate::theme::esc(ctx); // Esc - cancel
        let mut go = false;
        crate::theme::win(if custom { tr!("Сторонняя игра", "Non-Steam game") } else { tr!("Удаление игры", "Uninstall game") }, 440.0)
            .show(ctx, |ui| {
                ui.set_max_width(420.0);
                let title = if custom { trf!("Убрать «{name}» из библиотеки?", "Remove \"{name}\" from the library?") } else { trf!("Удалить «{name}»?", "Uninstall \"{name}\"?") };
                ui.label(egui::RichText::new(title).font(crate::theme::semibold(16.0)).color(egui::Color32::WHITE));
                ui.add_space(4.0);
                if custom {
                    ui.label(tr!("Игра пропадет из библиотеки Vaporust. Файлы игры на диске не удаляются.", "The game disappears from the Vaporust library. The game files on disk are not deleted."));
                } else if !neighbours.is_empty() {
                    let names: Vec<&str> = neighbours.iter().map(|(_, n)| n.as_str()).collect();
                    ui.label(trf!(
                        "Эта игра лежит в одной папке с другими: {}. Удалятся только файлы самой «{name}»{}, остальные игры не пострадают. Нужна связь со Steam: он подскажет, какие файлы ее.", "This game shares a folder with others: {}. Only the files of \"{name}\" itself{} are deleted, the other games are not affected. A connection to Steam is needed: it tells which files are its.",
                        names.join(", "),
                        if size > 0 { format!(" ({})", crate::net::fmt_bytes(size)) } else { String::new() }
                    ));
                } else {
                    ui.label(trf!(
                    "С диска будет удалена папка игры ({}). Игра останется на аккаунте, ее можно \
                     установить снова. Сохранения в облаке Steam не пострадают.", "The game folder ({}) will be deleted from the disk. The game stays on the account, it can be installed again. Saves in the Steam cloud are not affected.",
                    crate::net::fmt_bytes(size)
                ));
                }
                let blocked = if steam_running && !ready {
                    Some(tr!("Игра не докачана, и открытый Steam может качать ее сам: сначала закройте Steam.", "The game is not finished, and an open Steam may download it itself: close Steam first."))
                } else if busy {
                    Some(tr!("Сначала дождитесь закрытия игры.", "Wait until the game closes first."))
                } else if downloading {
                    Some(tr!("Игра сейчас качается: сначала нажмите «Пауза» или «Отмена» в «Загрузках».", "The game is downloading now: press \"Pause\" or \"Cancel\" in \"Downloads\" first."))
                } else {
                    None
                };
                if let Some(b) = blocked {
                    ui.add_space(4.0);
                    ui.colored_label(crate::theme::WARN, b);
                }
                if steam_running && ready && blocked.is_none() {
                    ui.weak(tr!("Steam открыт: он заметит удаление после перезапуска.", "Steam is open: it notices the removal after a restart."));
                }
                ui.add_space(8.0);
                crate::theme::dialog_buttons(ui, |ui| {
                    let red = egui::Button::new(egui::RichText::new(if custom { tr!("Убрать", "Remove") } else { tr!("Удалить", "Delete") }).color(egui::Color32::WHITE))
                        .fill(egui::Color32::from_rgb(170, 50, 50));
                    if ui.add_enabled(blocked.is_none(), red).clicked() {
                        go = true;
                    }
                    if ui.button(tr!("Отмена", "Cancel")).clicked() {
                        close = true;
                    }
                });
            });
        if go && custom {
            self.settings.custom_games.retain(|g| g.id != appid);
            if self.lib_page == Some(appid) {
                self.lib_page = None;
            }
            close = true;
        } else if go {
            self.uninstall_game(appid, name);
            close = true;
        }
        if close {
            self.uninstall_ask = None;
        }
    }

    pub(crate) fn uninstall_game(&mut self, appid: u32, name: String) {
        // The section tour only looks: its clicks must not start, download or remove anything.
        if crate::tour::hidden() {
            return;
        }
        let Some(game) = self.games.iter().find(|g| g.appid == appid).cloned() else { return };
        // No longer "our" download: remove from the queue, from the hidden ones and from the interrupted one.
        self.settings.downloads.retain(|q| q.appid != appid);
        self.settings.holding.retain(|a| *a != appid);
        self.settings.staged.remove(&appid);
        crate::gamemisc::remove_shortcuts(appid, &name);
        if self.settings.current_download.as_ref().is_some_and(|q| q.appid == appid) {
            self.settings.current_download = None;
        }
        // Several games share the folder (Counter-Strike, Half-Life, Blue Shift... - common\Half-Life):
        // delete only this game's files, otherwise the neighbors disappear too.
        let others: Vec<u32> = self.neighbours(appid).into_iter().map(|(a, _)| a).collect();
        if !others.is_empty() {
            let _ = self.tx.send(Cmd::UninstallShared { appid, name, dir: game.dir.clone(), others });
            return;
        }
        if game.ready && !game.stashed {
            let _ = self.tx.send(Cmd::Uninstall { game });
            return;
        }
        *self.launch_status.locked() = trf!("Удаляю «{name}»...", "Uninstalling \"{name}\"...");
        let (status, rescan) = (self.launch_status.clone(), self.rescan_needed.clone());
        std::thread::spawn(move || {
            let text = match local::uninstall_files(&game) {
                Ok(()) => trf!("«{name}» удалена.", "\"{name}\" uninstalled."),
                Err(e) => {
                    crate::errlog::write(tr!("удаление", "uninstall"), &format!("{name}: {e}"));
                    trf!("Не удалось удалить «{name}»: {e}", "Could not uninstall \"{name}\": {e}")
                }
            };
            *status.locked() = text;
            rescan.store(true, Ordering::Relaxed);
        });
    }

    /// Other installed games in the same folder (id, name).
    pub(crate) fn neighbours(&self, appid: u32) -> Vec<(u32, String)> {
        let Some(g) = self.games.iter().find(|g| g.appid == appid) else { return Vec::new() };
        let dir = g.dir.to_string_lossy().to_lowercase();
        self.games
            .iter()
            .filter(|o| o.appid != appid && o.dir.to_string_lossy().to_lowercase() == dir)
            .map(|o| (o.appid, o.name.clone()))
            .collect()
    }
}

/// A Steam language name ("schinese", "brazilian") as a word for the interface.
pub fn steam_language_name(code: &str) -> String {
    let n = match code {
        "english" => tr!("Английский", "English"),
        "russian" => tr!("Русский", "Russian"),
        "ukrainian" => tr!("Украинский", "Ukrainian"),
        "german" => tr!("Немецкий", "German"),
        "french" => tr!("Французский", "French"),
        "italian" => tr!("Итальянский", "Italian"),
        "spanish" => tr!("Испанский (Испания)", "Spanish (Spain)"),
        "latam" => tr!("Испанский (Латинская Америка)", "Spanish (Latin America)"),
        "portuguese" => tr!("Португальский (Португалия)", "Portuguese (Portugal)"),
        "brazilian" => tr!("Португальский (Бразилия)", "Portuguese (Brazil)"),
        "polish" => tr!("Польский", "Polish"),
        "czech" => tr!("Чешский", "Czech"),
        "hungarian" => tr!("Венгерский", "Hungarian"),
        "romanian" => tr!("Румынский", "Romanian"),
        "bulgarian" => tr!("Болгарский", "Bulgarian"),
        "greek" => tr!("Греческий", "Greek"),
        "turkish" => tr!("Турецкий", "Turkish"),
        "dutch" => tr!("Нидерландский", "Dutch"),
        "danish" => tr!("Датский", "Danish"),
        "finnish" => tr!("Финский", "Finnish"),
        "norwegian" => tr!("Норвежский", "Norwegian"),
        "swedish" => tr!("Шведский", "Swedish"),
        "schinese" => tr!("Китайский (упрощенный)", "Chinese (Simplified)"),
        "tchinese" => tr!("Китайский (традиционный)", "Chinese (Traditional)"),
        "japanese" => tr!("Японский", "Japanese"),
        "koreana" | "korean" => tr!("Корейский", "Korean"),
        "thai" => tr!("Тайский", "Thai"),
        "vietnamese" => tr!("Вьетнамский", "Vietnamese"),
        "arabic" => tr!("Арабский", "Arabic"),
        "indonesian" => tr!("Индонезийский", "Indonesian"),
        other => return other.to_string(),
    };
    n.to_string()
}
