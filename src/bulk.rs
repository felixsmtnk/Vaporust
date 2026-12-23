//! Several games at once from "Storage": moving to another drive and uninstalling, one after another.

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;

use eframe::egui;

use crate::net::{Cmd, NetState};
use crate::{local, theme, LauncherApp};

#[derive(Default)]
pub struct Bulk {
    /// The ticked games of the "Storage" page.
    pub marked: HashSet<u32>,
    /// What is left to do: the game, its name, where to (None - uninstall).
    queue: VecDeque<(u32, String, Option<PathBuf>)>,
    /// The uninstall question is on the screen.
    ask: bool,
    /// The last thing was started at this time: its state needs a moment to appear.
    started: Option<std::time::Instant>,
}

impl LauncherApp {
    /// The bar with actions for the ticked games.
    pub(crate) fn bulk_bar(&mut self, ui: &mut egui::Ui, net: &NetState) {
        self.bulk.marked.retain(|a| self.games.iter().any(|g| g.appid == *a));
        if self.bulk.marked.is_empty() && self.bulk.queue.is_empty() {
            return;
        }
        let games: Vec<(u32, String, u64, PathBuf)> = self.games.iter().filter(|g| self.bulk.marked.contains(&g.appid)).map(|g| (g.appid, g.name.clone(), g.size, g.dir.clone())).collect();
        let busy = net.install.as_ref().is_some_and(|i| i.active()) || !self.bulk.queue.is_empty();
        let steam = self.steam_running();
        let mut to = None;
        theme::block(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                if !self.bulk.queue.is_empty() {
                    crate::spin::spinner(ui);
                    ui.label(trf!("Осталось игр: {}", "Games left: {}", self.bulk.queue.len()));
                    if ui.button(tr!("Остановить", "Stop")).on_hover_text(tr!("Начатая игра закончится, остальные останутся как есть", "The started game finishes, the others stay as they are")).clicked() {
                        self.bulk.queue.clear();
                    }
                    return;
                }
                let size: u64 = games.iter().map(|g| g.2).sum();
                ui.label(egui::RichText::new(trf!("Выбрано: {}, {}", "Selected: {}, {}", games.len(), crate::net::fmt_bytes(size))).color(theme::TEXT));
                let libs: Vec<PathBuf> = self.libraries.iter().filter(|l| games.iter().any(|g| !g.3.starts_with(l))).cloned().collect();
                ui.add_enabled_ui(!busy && !steam && !libs.is_empty() && net.account.is_some(), |ui| {
                    ui.menu_button(tr!("Перенести", "Move"), |ui| {
                        theme::menu_style(ui);
                        for l in libs {
                            let free = local::free_space(&l).unwrap_or(0);
                            let text = trf!("{}  (свободно {})", "{}  ({} free)", l.display(), crate::net::fmt_bytes(free));
                            if theme::menu_item_on(ui, free > size, text) {
                                to = Some(l);
                                ui.close_menu();
                            }
                        }
                    });
                });
                if ui.add_enabled(!busy && !steam, egui::Button::new(tr!("Удалить...", "Uninstall..."))).clicked() {
                    self.bulk.ask = true;
                }
                if theme::text_link(ui, tr!("Снять выбор", "Clear selection")).clicked() {
                    self.bulk.marked.clear();
                }
                if steam {
                    ui.colored_label(theme::WARN, tr!("Сначала закройте Steam.", "Close Steam first."));
                }
            });
        });
        if let Some(l) = to {
            self.bulk.queue = games.into_iter().filter(|g| !g.3.starts_with(&l)).map(|g| (g.0, g.1, Some(l.clone()))).collect();
            self.bulk.marked.clear();
        }
    }

    /// The question before uninstalling, and the next thing of the queue when the previous one is over.
    pub(crate) fn bulk_tick(&mut self, ctx: &egui::Context, net: &NetState) {
        if self.bulk.ask {
            let list: Vec<(u32, String, u64)> = self.games.iter().filter(|g| self.bulk.marked.contains(&g.appid)).map(|g| (g.appid, g.name.clone(), g.size)).collect();
            let (mut go, mut close) = (false, theme::esc(ctx) || list.is_empty());
            theme::dialog(ctx, "bulk_uninstall", tr!("Удаление игр", "Uninstall games"), 440.0, |ui| {
                ui.label(tr!("С диска будут удалены файлы этих игр. Сами игры останутся на аккаунте.", "The files of these games will be deleted from the disk. The games stay on the account."));
                ui.add_space(6.0);
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for (_, name, size) in &list {
                        ui.label(egui::RichText::new(format!("{name}  -  {}", crate::net::fmt_bytes(*size))).color(theme::TEXT));
                    }
                });
                theme::dialog_buttons(ui, |ui| {
                    let red = egui::Button::new(egui::RichText::new(tr!("Удалить", "Delete")).color(egui::Color32::WHITE)).fill(egui::Color32::from_rgb(170, 50, 50));
                    go |= ui.add(red).clicked();
                    close |= ui.button(tr!("Отмена", "Cancel")).clicked();
                });
            });
            if go {
                self.bulk.queue = list.into_iter().map(|g| (g.0, g.1, None)).collect();
                self.bulk.marked.clear();
            }
            if go || close {
                self.bulk.ask = false;
            }
        }
        if self.bulk.queue.is_empty() || net.install.as_ref().is_some_and(|i| i.active()) || self.bulk.started.is_some_and(|t| t.elapsed().as_secs() < 2) {
            return;
        }
        if self.steam_running() {
            // Steam was opened in the middle: nothing is moved or deleted under it.
            self.bulk.queue.clear();
            return;
        }
        let Some((appid, name, dest)) = self.bulk.queue.pop_front() else { return };
        self.bulk.started = Some(std::time::Instant::now());
        match dest {
            // Games in one folder (Half-Life and its neighbours) are not torn apart.
            Some(_) if !self.neighbours(appid).is_empty() => crate::popup::push(crate::popup::Kind::Info, &name, tr!("Не перенесена: папку делят несколько игр.", "Not moved: several games share its folder.")),
            Some(dest) => {
                if let Some(acf) = self.games.iter().find(|g| g.appid == appid).map(crate::local::appmanifest_path) {
                    let _ = self.tx.send(Cmd::Move { appid, name, acf, dest });
                }
            }
            None => self.uninstall_game(appid, name),
        }
        if self.bulk.queue.is_empty() {
            self.storage_win = None;
        }
    }
}
