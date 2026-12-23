//! "Back up game files..." and "Backup and Restore Games", as in the Steam menus. A copy is a plain
//! folder: the game's appmanifest and its files, so it can be put back by Vaporust or by hand.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui;

use crate::local::{self, Game};
use crate::net::{Cmd, NetState};
use crate::{theme, LauncherApp};

/// A copy found in the folder the user chose.
#[derive(Clone, Debug, PartialEq)]
pub struct Copy {
    pub appid: u32,
    pub name: String,
    pub dir: PathBuf,
    installdir: String,
}

fn plain_dir(d: &str) -> bool {
    !d.is_empty() && !d.contains("..") && !d.contains(['\\', '/', ':'])
}

/// The copy in this folder, if there is one.
pub fn find(dir: &Path) -> Option<Copy> {
    let acf = fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("appmanifest_")) && p.extension().is_some_and(|x| x == "acf"))?;
    let appid = local::acf_top(&acf, "appid")?.parse().ok()?;
    let installdir = local::acf_top(&acf, "installdir").filter(|d| plain_dir(d))?;
    dir.join("common").join(&installdir).is_dir().then(|| Copy { appid, name: local::acf_top(&acf, "name").unwrap_or_else(|| installdir.clone()), dir: dir.to_path_buf(), installdir })
}

/// Copies a folder; `tick` gets the bytes of every written piece.
fn copy_tree(from: &Path, to: &Path, abort: &AtomicBool, tick: &mut dyn FnMut(u64)) -> Result<(), String> {
    let fail = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    fs::create_dir_all(to).map_err(|e| fail(to, e))?;
    for e in fs::read_dir(from).map_err(|e| fail(from, e))? {
        let e = e.map_err(|e| fail(from, e))?;
        let (a, b) = (e.path(), to.join(e.file_name()));
        let kind = e.file_type().map_err(|e| fail(&a, e))?;
        if kind.is_dir() {
            copy_tree(&a, &b, abort, tick)?;
        } else if kind.is_file() {
            let mut r = fs::File::open(&a).map_err(|e| fail(&a, e))?;
            let mut w = fs::File::create(&b).map_err(|e| fail(&b, e))?;
            let mut buf = vec![0u8; 1 << 20];
            loop {
                if abort.load(Ordering::Relaxed) {
                    return Err(tr!("Копирование отменено.", "Copying cancelled.").into());
                }
                let n = r.read(&mut buf).map_err(|e| fail(&a, e))?;
                if n == 0 {
                    break;
                }
                w.write_all(&buf[..n]).map_err(|e| fail(&b, e))?;
                tick(n as u64);
            }
        }
    }
    Ok(())
}

fn room(size: u64, to: &Path) -> Result<(), String> {
    match local::free_space(to) {
        Some(free) if free < size => Err(trf!("Не хватает места: нужно {}, свободно {}.", "Not enough space: {} needed, {} free.", crate::net::fmt_bytes(size), crate::net::fmt_bytes(free))),
        _ => Ok(()),
    }
}

/// Copies an installed game into `<dest>\<name> (<appid>)`.
pub fn save(library: &Path, appid: u32, dest: &Path, abort: &AtomicBool, tick: &mut dyn FnMut(u64, u64)) -> Result<PathBuf, String> {
    let apps = library.join("steamapps");
    let acf = apps.join(format!("appmanifest_{appid}.acf"));
    let installdir = local::acf_top(&acf, "installdir").filter(|d| plain_dir(d)).ok_or(tr!("нет appmanifest игры", "the game has no appmanifest"))?;
    let name = local::acf_top(&acf, "name").unwrap_or_else(|| installdir.clone());
    let from = apps.join("common").join(&installdir);
    let out = dest.join(format!("{} ({appid})", crate::util::safe_filename(&name)));
    if out.starts_with(&from) {
        return Err(tr!("Копию нельзя положить в папку самой игры.", "The copy cannot be put into the game's own folder.").into());
    }
    if out.exists() {
        return Err(trf!("Копия уже есть: {}. Удалите или переименуйте ее.", "A copy already exists: {}. Delete or rename it.", local::pretty_path(&out)));
    }
    let total = local::dir_size(&from);
    room(total, dest)?;
    // Under a temporary name: an interrupted copy never looks like a finished one.
    let tmp = dest.join(format!(".vaporust-copy-{appid}"));
    if tmp.exists() {
        return Err(trf!("Мешает остаток прошлой копии: {}. Удалите эту папку.", "A piece of an earlier copy is in the way: {}. Delete that folder.", tmp.display()));
    }
    let mut done = 0;
    let r = copy_tree(&from, &tmp.join("common").join(&installdir), abort, &mut |n| {
        done += n;
        tick(done, total);
    })
    .and_then(|()| fs::copy(&acf, tmp.join(format!("appmanifest_{appid}.acf"))).map(|_| ()).map_err(|e| e.to_string()))
    .and_then(|()| fs::rename(&tmp, &out).map_err(|e| e.to_string()));
    if let Err(e) = r {
        let _ = fs::remove_dir_all(&tmp);
        return Err(e);
    }
    Ok(out)
}

/// Puts a copy back into a library. Nothing that exists is replaced.
pub fn restore(c: &Copy, library: &Path, abort: &AtomicBool, tick: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
    let apps = library.join("steamapps");
    let acf = apps.join(format!("appmanifest_{}.acf", c.appid));
    let to = apps.join("common").join(&c.installdir);
    if acf.exists() || to.exists() {
        return Err(trf!("«{}» уже есть в этой библиотеке. Сначала удалите ее.", "\"{}\" is already in this library. Uninstall it first.", c.name));
    }
    let from = c.dir.join("common").join(&c.installdir);
    let total = local::dir_size(&from);
    room(total, library)?;
    let tmp = apps.join("common").join(format!(".vaporust-restore-{}", c.appid));
    if tmp.exists() {
        return Err(trf!("Мешает остаток прошлого восстановления: {}. Удалите эту папку.", "A piece of an earlier restore is in the way: {}. Delete that folder.", tmp.display()));
    }
    let mut done = 0;
    let r = copy_tree(&from, &tmp, abort, &mut |n| {
        done += n;
        tick(done, total);
    })
    .and_then(|()| fs::rename(&tmp, &to).map_err(|e| e.to_string()));
    if let Err(e) = r {
        let _ = fs::remove_dir_all(&tmp);
        return Err(e);
    }
    // The manifest last: without it Steam sees no half-restored game.
    fs::copy(c.dir.join(format!("appmanifest_{}.acf", c.appid)), &acf).map(|_| ()).map_err(|e| e.to_string())
}

/// State of the "Backup and Restore Games" window.
#[derive(Default)]
pub struct Ui {
    pub open: bool,
    game: Option<u32>,
    found: Option<Result<Copy, String>>,
    library: usize,
}

impl LauncherApp {
    /// Asks for a folder and starts copying the game there.
    pub(crate) fn backup_game(&mut self, appid: u32) {
        let Some(g) = self.games.iter().find(|g| g.appid == appid && g.ready).cloned() else { return };
        let Some(library) = g.dir.ancestors().nth(3).map(PathBuf::from) else { return };
        let Some(dest) = rfd::FileDialog::new().set_title(tr!("Куда сохранить копию игры", "Where to save the copy of the game")).pick_folder() else { return };
        let _ = self.tx.send(Cmd::CopyGame { appid, name: g.name.clone(), library, dest });
    }

    pub(crate) fn backup_window(&mut self, ctx: &egui::Context, net: &NetState) {
        if !self.backup_ui.open {
            return;
        }
        let mut close = theme::esc(ctx);
        let ready: Vec<Game> = {
            let mut v: Vec<Game> = self.games.iter().filter(|g| g.ready).cloned().collect();
            v.sort_by_key(|g| g.name.to_lowercase());
            v
        };
        let libs = self.steam.as_ref().map(|s| local::library_dirs(&s.dir)).unwrap_or_default();
        let busy = net.install.as_ref().is_some_and(|i| i.active());
        let mut start: Option<u32> = None;
        let mut put: Option<(Copy, PathBuf)> = None;
        let ui_state = &mut self.backup_ui;
        theme::dialog(ctx, "backup_games", tr!("Резервное копирование и восстановление игр", "Backup and Restore Games"), 540.0, |ui| {
            theme::caps_title(ui, tr!("Сохранить копию", "Back up"), None);
            ui.label(egui::RichText::new(tr!("Файлы установленной игры копируются в папку или на другой диск: потом ее не придется качать заново.", "The files of an installed game are copied to a folder or another drive, so it need not be downloaded again.")).size(12.5).color(theme::WEAK));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let name = ui_state.game.and_then(|id| ready.iter().find(|g| g.appid == id)).map_or(tr!("Выберите игру", "Choose a game"), |g| g.name.as_str());
                egui::ComboBox::from_id_salt("backup_game").selected_text(name).width(330.0).height(300.0).show_ui(ui, |ui| {
                    theme::wrap_for(ui, 400.0);
                    for g in &ready {
                        ui.selectable_value(&mut ui_state.game, Some(g.appid), &g.name);
                    }
                });
                if ui.add_enabled(ui_state.game.is_some() && !busy, egui::Button::new(tr!("Копировать...", "Back up..."))).clicked() {
                    start = ui_state.game;
                }
            });
            ui.add_space(14.0);
            theme::caps_title(ui, tr!("Восстановить", "Restore"), None);
            if ui.button(tr!("Выбрать папку с копией...", "Choose the folder of a copy...")).clicked() {
                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                    ui_state.found = Some(find(&d).ok_or_else(|| tr!("В этой папке нет копии игры: нужна папка с файлом appmanifest_....acf.", "There is no game copy in this folder: it must have an appmanifest_....acf file.").to_string()));
                }
            }
            match &ui_state.found {
                Some(Err(e)) => {
                    ui.colored_label(theme::WARN, e);
                }
                Some(Ok(c)) => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(&c.name).font(theme::semibold(14.0)).color(egui::Color32::WHITE));
                        ui.label(egui::RichText::new(tr!("поставить в", "put into")).color(theme::WEAK));
                        let cur = libs.get(ui_state.library).map(|l| local::pretty_path(l)).unwrap_or_default();
                        egui::ComboBox::from_id_salt("restore_lib").selected_text(cur).show_ui(ui, |ui| {
                            for (i, l) in libs.iter().enumerate() {
                                ui.selectable_value(&mut ui_state.library, i, local::pretty_path(l));
                            }
                        });
                        if ui.add_enabled(!busy && !libs.is_empty(), egui::Button::new(tr!("Восстановить", "Restore"))).clicked() {
                            put = libs.get(ui_state.library).map(|l| (c.clone(), l.clone()));
                        }
                    });
                    ui.label(egui::RichText::new(tr!("Если Steam открыт, он увидит игру после перезапуска.", "If Steam is open, it sees the game after a restart.")).size(12.0).color(theme::WEAK));
                }
                None => {}
            }
            if busy {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(tr!("Идет другая операция с файлами: ход виден в «Загрузках».", "Another file operation is running: see \"Downloads\".")).size(12.0).color(theme::WARN));
            }
            theme::dialog_buttons(ui, |ui| {
                if ui.button(tr!("Закрыть", "Close")).clicked() {
                    close = true;
                }
            });
        });
        if close {
            self.backup_ui = Ui::default();
        }
        if let Some(id) = start {
            self.backup_game(id);
        }
        if let Some((copy, library)) = put {
            let _ = self.tx.send(Cmd::RestoreGame { copy, library });
            self.backup_ui = Ui::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backs_up_and_restores() {
        let root = std::env::temp_dir().join(format!("vaporust_copy_{}", std::process::id()));
        let (lib, lib2, dest) = (root.join("lib"), root.join("lib2"), root.join("dest"));
        let game = lib.join("steamapps").join("common").join("Игра").join("data");
        fs::create_dir_all(&game).unwrap();
        fs::create_dir_all(lib2.join("steamapps").join("common")).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::write(game.join("a.bin"), vec![7u8; 3000]).unwrap();
        fs::write(lib.join("steamapps").join("appmanifest_60.acf"), "\"AppState\"\n{\n\t\"appid\"\t\t\"60\"\n\t\"name\"\t\t\"Игра: два\"\n\t\"installdir\"\t\t\"Игра\"\n}\n").unwrap();
        let abort = AtomicBool::new(false);
        let mut last = (0, 0);
        let out = save(&lib, 60, &dest, &abort, &mut |d, t| last = (d, t)).unwrap();
        assert_eq!(last, (3000, 3000));
        assert!(save(&lib, 60, &dest, &abort, &mut |_, _| {}).is_err(), "an existing copy is not replaced");
        let c = find(&out).unwrap();
        assert_eq!((c.appid, c.name.as_str()), (60, "Игра: два"));
        assert!(restore(&c, &lib, &abort, &mut |_, _| {}).is_err(), "an installed game is not replaced");
        restore(&c, &lib2, &abort, &mut |_, _| {}).unwrap();
        assert_eq!(fs::read(lib2.join("steamapps").join("common").join("Игра").join("data").join("a.bin")).unwrap().len(), 3000);
        assert!(lib2.join("steamapps").join("appmanifest_60.acf").exists());
        // A cancelled copy leaves nothing behind.
        abort.store(true, Ordering::Relaxed);
        let d2 = root.join("dest2");
        fs::create_dir_all(&d2).unwrap();
        assert!(save(&lib, 60, &d2, &abort, &mut |_, _| {}).is_err());
        assert_eq!(fs::read_dir(&d2).unwrap().count(), 0);
        assert!(find(&d2).is_none());
        let _ = fs::remove_dir_all(&root);
    }
}
