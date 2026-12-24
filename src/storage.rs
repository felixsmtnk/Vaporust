//! "Storage": how much space games take in each Steam library and what is left
//! of uninstalled games (folders without an install record, unfinished downloads, shader cache
//! and Workshop mods of uninstalled games). Leftovers go to the Recycle Bin and only while Steam is closed.

use crate::util::Locked as _;
use crate::{local, net, LauncherApp};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What is left on disk without a game.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// steamapps\common\<folder> that no appmanifest refers to.
    Folder,
    /// steamapps\downloading\<appid> of a game that is not downloading.
    Download,
    /// steamapps\shadercache\<appid> of an uninstalled game.
    Shaders,
    /// steamapps\workshop\content\<appid> (and appworkshop_<appid>.acf) of an uninstalled game.
    Workshop,
}

impl Kind {
    pub fn label(&self) -> &'static str {
        match self {
            Kind::Folder => tr!("Папка игры без установки", "Game folder without an installation"),
            Kind::Download => tr!("Незаконченная загрузка", "Unfinished download"),
            Kind::Shaders => tr!("Кэш шейдеров удаленной игры", "Shader cache of a removed game"),
            Kind::Workshop => tr!("Моды Мастерской удаленной игры", "Workshop mods of a removed game"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Leftover {
    pub kind: Kind,
    pub path: PathBuf,
    /// One more file deleted together with the folder (appworkshop_<appid>.acf).
    pub extra: Option<PathBuf>,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct GameSize {
    pub appid: u32,
    pub name: String,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct LibInfo {
    pub path: PathBuf,
    pub free: Option<u64>,
    pub total: Option<u64>,
    /// Games by size, descending.
    pub games: Vec<GameSize>,
    pub leftovers: Vec<Leftover>,
    /// Some appmanifest could not be read: leftovers are not searched (a real game could look like one).
    pub unsure: bool,
}

/// Size of the whole folder.
pub fn dir_size(p: &Path) -> u64 {
    let Ok(rd) = fs::read_dir(p) else { return 0 };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(_) => e.metadata().map(|m| m.len()).unwrap_or(0),
            Err(_) => 0,
        })
        .sum()
}

/// Free and total space on the disk where the folder is.
#[cfg(windows)]
pub fn disk_space(dir: &Path) -> (Option<u64>, Option<u64>) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: the path ends with a zero; the place not needed may be null.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
    if ok != 0 {
        (Some(free), Some(total))
    } else {
        (None, None)
    }
}

#[cfg(not(windows))]
pub fn disk_space(_dir: &Path) -> (Option<u64>, Option<u64>) {
    (None, None)
}

/// Library appmanifest records (and those hidden by Vaporust): appid -> (name, installdir, StateFlags, SizeOnDisk).
/// Manifests of a library and whether some of them could not be read (busy file, odd encoding):
/// then the folder of that game would look like a "leftover", so leftovers are not searched.
fn manifests(lib: &Path) -> (HashMap<u32, (String, String, u32, u64)>, bool) {
    let mut out = HashMap::new();
    let mut unreadable = false;
    let Ok(rd) = fs::read_dir(lib.join("steamapps")) else { return (out, false) };
    for e in rd.flatten() {
        let f = e.file_name().to_string_lossy().to_string();
        if !(f.starts_with("appmanifest_") && (f.ends_with(".acf") || f.ends_with(local::STASH_EXT))) {
            continue;
        }
        let Ok(text) = fs::read_to_string(e.path()) else {
            unreadable = true;
            continue;
        };
        let (mut appid, mut name, mut dir, mut flags, mut size) = (None, String::new(), String::new(), 0, 0);
        for (k, v) in text.lines().filter_map(local::kv_pub) {
            match k.as_str() {
                "appid" if appid.is_none() => appid = v.parse::<u32>().ok(),
                "name" if name.is_empty() => name = v,
                "installdir" if dir.is_empty() => dir = v,
                "StateFlags" => flags = v.parse().unwrap_or(0),
                "SizeOnDisk" => size = v.parse().unwrap_or(0),
                _ => {}
            }
        }
        // A whole record: the root block, balanced braces and a usable folder name. A truncated
        // file (appid present, installdir cut off) would make the game's folder look like a leftover.
        let opens = text.matches('{').count();
        let whole = text.trim_start().starts_with("\"AppState\"") && opens > 0 && opens == text.matches('}').count();
        let dir_ok = local::game_folder(&dir).is_some();
        // As the folder is called on the disk.
        let dir = local::game_folder(&dir).unwrap_or(dir);
        if !whole || !dir_ok {
            unreadable = true;
        }
        match appid {
            Some(a) => {
                out.insert(a, (name, dir, flags, size));
            }
            None => unreadable = true,
        }
    }
    (out, unreadable)
}

/// Right before deleting: the folder is still nobody's. The list may be minutes old, and a game
/// could have been installed or its manifest fixed since; any doubt - not deleted.
fn still_leftover(l: &Leftover) -> bool {
    if l.kind != Kind::Folder {
        return true;
    }
    let Some(lib) = l.path.parent().and_then(Path::parent).and_then(Path::parent) else { return false };
    let Some(name) = l.path.file_name().map(|n| n.to_string_lossy().to_lowercase()) else { return false };
    let (m, unsure) = manifests(lib);
    !unsure && !m.values().any(|v| v.1.to_lowercase() == name)
}

/// Steam folders in common that do not belong to games directly - not touched.
const KEEP: [&str; 2] = ["steamworks shared", "steam controller configs"];

/// Inspect all libraries. `busy` - games that are downloading now or waiting in the queue
/// (their unfinished downloads are not leftovers).
pub fn scan(steam_dir: &Path, busy: &HashSet<u32>) -> Vec<LibInfo> {
    let libs = local::library_dirs(steam_dir);
    let read: Vec<_> = libs.iter().map(|l| manifests(l)).collect();
    // Some manifest unreadable - no leftovers at all: deleting a real game is worse than missing junk.
    let unsure = read.iter().any(|(_, u)| *u);
    let all: Vec<HashMap<u32, (String, String, u32, u64)>> = read.into_iter().map(|(m, _)| m).collect();
    let installed: HashSet<u32> = all.iter().flat_map(|m| m.keys().copied()).collect();
    let mut out = Vec::new();
    for (lib, mans) in libs.iter().zip(&all) {
        let apps = lib.join("steamapps");
        if !apps.is_dir() {
            continue;
        }
        let (free, total) = disk_space(lib);
        let mut games: Vec<GameSize> = mans
            .iter()
            .filter(|(a, _)| **a != 228980)
            .map(|(a, (name, _, _, size))| GameSize { appid: *a, name: name.clone(), size: *size })
            .collect();
        games.sort_by(|a, b| b.size.cmp(&a.size));
        let mut leftovers = Vec::new();
        if unsure {
            out.push(LibInfo { path: lib.clone(), free, total, games, leftovers, unsure: true });
            continue;
        }
        // common folders without an appmanifest.
        let dirs: HashSet<String> = mans.values().map(|(_, d, _, _)| d.to_lowercase()).collect();
        if let Ok(rd) = fs::read_dir(apps.join("common")) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_lowercase();
                if e.path().is_dir() && !dirs.contains(&n) && !KEEP.contains(&n.as_str()) {
                    leftovers.push(Leftover { kind: Kind::Folder, size: 0, path: e.path(), extra: None });
                }
            }
        }
        // Unfinished downloads of games that are neither updating nor downloading.
        if let Ok(rd) = fs::read_dir(apps.join("downloading")) {
            for e in rd.flatten() {
                let Ok(a) = e.file_name().to_string_lossy().parse::<u32>() else { continue };
                let waiting = mans.get(&a).is_some_and(|m| m.2 != 4);
                if e.path().is_dir() && !waiting && !busy.contains(&a) {
                    leftovers.push(Leftover { kind: Kind::Download, size: 0, path: e.path(), extra: None });
                }
            }
        }
        // Shader cache and Workshop mods of games that are in no library.
        if let Ok(rd) = fs::read_dir(apps.join("shadercache")) {
            for e in rd.flatten() {
                let Ok(a) = e.file_name().to_string_lossy().parse::<u32>() else { continue };
                if e.path().is_dir() && !installed.contains(&a) && !busy.contains(&a) {
                    leftovers.push(Leftover { kind: Kind::Shaders, size: 0, path: e.path(), extra: None });
                }
            }
        }
        if let Ok(rd) = fs::read_dir(apps.join("workshop").join("content")) {
            for e in rd.flatten() {
                let Ok(a) = e.file_name().to_string_lossy().parse::<u32>() else { continue };
                if e.path().is_dir() && !installed.contains(&a) && !busy.contains(&a) {
                    let acf = apps.join("workshop").join(format!("appworkshop_{a}.acf"));
                    leftovers.push(Leftover {
                        kind: Kind::Workshop,
                        size: 0,
                        path: e.path(),
                        extra: acf.exists().then_some(acf),
                    });
                }
            }
        }
        for l in &mut leftovers {
            l.size = dir_size(&l.path);
        }
        // Empty caches (0 bytes) are not shown - nothing to clean there.
        leftovers.retain(|l| l.size > 0 || l.kind == Kind::Folder);
        leftovers.sort_by(|a, b| b.size.cmp(&a.size));
        out.push(LibInfo { path: lib.clone(), free, total, games, leftovers, unsure: false });
    }
    out
}

/// Send to the Recycle Bin (recoverable). Ok(()) - deleted.
#[cfg(windows)]
pub fn to_recycle_bin(paths: &[&Path]) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW,
    };
    // A list of paths separated by \0, with one more \0 at the end.
    let mut from: Vec<u16> = Vec::new();
    for p in paths {
        from.extend(p.as_os_str().encode_wide());
        from.push(0);
    }
    from.push(0);
    // SAFETY: a plain C structure: all zeros is a valid value of it.
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_ptr();
    // WANTNUKEWARNING: a folder too large for the Recycle Bin would otherwise be deleted for good without a question.
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING) as u16;
    // SAFETY: the list of paths ends with two zeros and outlives the call.
    let r = unsafe { SHFileOperationW(&mut op) };
    if r != 0 || op.fAnyOperationsAborted != 0 {
        return Err(trf!("Windows не удалил (код {r}).", "Windows did not delete it (code {r})."));
    }
    if paths.iter().any(|p| p.exists()) {
        return Err(tr!("Часть файлов осталась на месте (заняты другой программой?).", "Some files stayed in place (used by another program?).").into());
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn to_recycle_bin(_paths: &[&Path]) -> Result<(), String> {
    Err(tr!("Только для Windows.", "Windows only.").into())
}

/// "Storage" tab.
pub struct StorageWin {
    pub result: Arc<Mutex<Option<Vec<LibInfo>>>>,
    /// Which leftover deletion is being confirmed (path).
    pub confirm: Option<PathBuf>,
    pub note: Option<String>,
    /// Moving to the Recycle Bin in its own thread (a big folder, or a question from Windows).
    job: Option<crate::util::Later<String>>,
    /// How many games to show in each library.
    pub show_all: HashSet<PathBuf>,
}

impl LauncherApp {
    /// Open "Storage" (and recount).
    pub(crate) fn open_storage(&mut self) {
        self.close_extras(crate::View::Storage);
        let Some(steam) = self.steam.clone() else { return };
        let busy: HashSet<u32> = self
            .settings
            .downloads
            .iter()
            .map(|q| q.appid)
            .chain(self.settings.holding.iter().copied())
            .chain(self.settings.current_download.as_ref().map(|q| q.appid))
            .collect();
        let result = Arc::new(Mutex::new(None));
        let (r, ctx) = (result.clone(), self.egui_ctx.clone());
        std::thread::spawn(move || {
            let v = scan(&steam.dir, &busy);
            *r.locked() = Some(v);
            ctx.request_repaint();
        });
        let note = self.storage_win.take().and_then(|w| w.note);
        self.storage_win = Some(StorageWin { result, confirm: None, note, job: None, show_all: HashSet::new() });
        self.view = crate::View::Storage;
    }

    pub(crate) fn storage_contents(&mut self, ui: &mut egui::Ui) {
        let steam_open = self.steam_running();
        let ctx = ui.ctx().clone();
        let Some(w) = self.storage_win.as_mut() else { return };
        if let Some(t) = w.job.as_ref().and_then(|j| j.get()).cloned() {
            w.note = Some(t);
            return self.open_storage();
        }
        let data = w.result.locked().clone();
        let mut rescan = false;
        let mut open_game: Option<u32> = None;
        let mut uninstall: Option<(u32, String)> = None;
        crate::theme::page_head(ui, None, tr!("Хранилище", "Storage"), |ui| {
            if crate::theme::text_link(ui, tr!("Пересчитать", "Recount")).clicked() {
                rescan = true;
            }
        });
        if w.job.is_some() {
            crate::spin::spinner(ui);
        }
        if let Some(n) = &w.note {
            ui.label(n);
        }
        let Some(libs) = data else {
            ui.horizontal(|ui| {
                crate::spin::spinner(ui);
                ui.label(tr!("Считаю, сколько занимают игры...", "Counting how much space games take..."));
            });
            return;
        };
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for lib in &libs {
                ui.add_space(8.0);
                crate::theme::block(ui, |ui| {
                    ui.label(egui::RichText::new(lib.path.display().to_string()).font(crate::theme::semibold(15.0)).color(egui::Color32::WHITE));
                    ui.add_space(4.0);
                    let games_total: u64 = lib.games.iter().map(|g| g.size).sum();
                    let left_total: u64 = lib.leftovers.iter().map(|l| l.size).sum();
                    if let (Some(free), Some(total)) = (lib.free, lib.total) {
                        disk_bar(ui, total, games_total + left_total, free);
                    }
                    if left_total > 0 {
                        ui.label(egui::RichText::new(trf!("Из них остатки удаленных игр: {}", "Of this, leftovers of removed games: {}", net::fmt_bytes(left_total))).size(12.0).color(crate::theme::WARN));
                    }
                });
                crate::theme::caps_title(ui, tr!("Игры на этом диске", "Games on this drive"), Some(lib.games.len()));
                {
                    // Games by size.
                    let all = w.show_all.contains(&lib.path);
                    let n = if all { lib.games.len() } else { lib.games.len().min(8) };
                    let max = lib.games.first().map_or(1, |g| g.size).max(1);
                    for g in &lib.games[..n] {
                        let marks = &mut self.bulk.marked;
                        let row = ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 36.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let mut on = marks.contains(&g.appid);
                            if ui.checkbox(&mut on, "").changed() && !marks.remove(&g.appid) {
                                marks.insert(g.appid);
                            }
                            crate::theme::game_bar(ui, g.appid, &g.name, &net::fmt_bytes(g.size), g.size as f32 / max as f32)
                        }).inner;
                        row.context_menu(|ui| {
                            crate::theme::menu_style(ui);
                            if ui.button(tr!("Страница игры", "Game page")).clicked() {
                                open_game = Some(g.appid);
                                ui.close_menu();
                            }
                            if ui.button(tr!("Удалить...", "Uninstall...")).clicked() {
                                uninstall = Some((g.appid, g.name.clone()));
                                ui.close_menu();
                            }
                        });
                        if row.clicked() {
                            open_game = Some(g.appid);
                        }
                    }
                    if lib.games.len() > 8 {
                        let t = if all { tr!("Свернуть", "Collapse").to_string() } else { trf!("Показать все ({})", "Show all ({})", lib.games.len()) };
                        if ui.small_button(t).clicked() {
                            if all {
                                w.show_all.remove(&lib.path);
                            } else {
                                w.show_all.insert(lib.path.clone());
                            }
                        }
                    }
                    if lib.unsure {
                        ui.add_space(8.0);
                        ui.weak(tr!(
                            "Остатки не искались: какой-то файл appmanifest в этой библиотеке не прочитался (занят Steam?). Закройте Steam и откройте раздел снова.",
                            "Leftovers were not searched: some appmanifest file in this library could not be read (busy in Steam?). Close Steam and open the section again."
                        ));
                    }
                }
                    // Leftovers of uninstalled games.
                    if !lib.leftovers.is_empty() {
                        ui.add_space(8.0);
                        crate::theme::block(ui, |ui| {
                        crate::theme::caps_title(ui, tr!("Остатки, которые можно удалить", "Leftovers that can be deleted"), None);
                        if steam_open {
                            ui.colored_label(crate::theme::WARN, tr!("Удаление - при закрытом Steam.", "Deleting works while Steam is closed."));
                        }
                        // As a table: what, folder, size, buttons - in even columns.
                        egui::Grid::new(("leftovers", lib.path.to_string_lossy().to_string())).num_columns(4).striped(true).spacing([14.0, 4.0]).show(ui, |ui| {
                        for l in &lib.leftovers {
                            {
                                let name = l.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                                ui.weak(l.kind.label());
                                ui.label(&name);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(net::fmt_bytes(l.size)));
                                ui.horizontal(|ui| {
                                if ui.small_button(tr!("Открыть", "Open")).clicked() {
                                    local::open_folder(&l.path);
                                }
                                if w.confirm.as_ref() == Some(&l.path) {
                                    ui.label(tr!("В Корзину?", "To the Recycle Bin?"));
                                    if ui.add_enabled(!steam_open && w.job.is_none(), crate::theme::main_button(tr!("Да", "Yes"))).clicked() {
                                        let (l, name) = (l.clone(), name.clone());
                                        w.job = Some(crate::util::Later::new(&ctx, move || {
                                            let mut paths: Vec<&Path> = vec![&l.path];
                                            if let Some(x) = &l.extra {
                                                paths.push(x);
                                            }
                                            match if still_leftover(&l) { to_recycle_bin(&paths) } else { Err(tr!("папка снова принадлежит игре или файл игры не прочитался - ничего не удалено", "the folder belongs to a game again or a game file could not be read - nothing deleted").into()) } {
                                                Ok(()) => trf!("«{name}» в Корзине ({}).", "\"{name}\" is in the Recycle Bin ({}).", net::fmt_bytes(l.size)),
                                                Err(e) => trf!("«{name}» не удален: {e}", "\"{name}\" not deleted: {e}"),
                                            }
                                        }));
                                        w.confirm = None;
                                    }
                                    if ui.button(tr!("Нет", "No")).clicked() {
                                        w.confirm = None;
                                    }
                                } else if ui
                                    .add_enabled(!steam_open, egui::Button::new(tr!("Удалить...", "Uninstall...")))
                                    .on_hover_text(tr!("В Корзину Windows: если нужно, можно восстановить оттуда.", "To the Windows Recycle Bin: you can restore it from there if needed."))
                                    .clicked()
                                {
                                    w.confirm = Some(l.path.clone());
                                }
                                });
                                ui.end_row();
                            }
                        }
                        });
                        ui.weak(
                            tr!("Папка без установки: игра удалена или перенесена, а файлы остались (часто там \
                             сохранения или моды - загляните перед удалением кнопкой «Открыть»).", "A folder without an installation: the game was removed or moved, but the files stayed (often saves or mods are there - look before deleting with the \"Open\" button)."),
                        );
                        });
                    }
                ui.add_space(12.0);
            }
        });
        if rescan {
            self.open_storage();
        }
        if let Some((id, name)) = uninstall {
            self.ask_uninstall(id, name);
        }
        if let Some(a) = open_game {
            self.lib_page = Some(a);
            self.view = crate::View::Library;
        }
    }
}

#[cfg(test)]
mod truncated_manifest_tests {
    use super::*;

    /// A truncated appmanifest (appid kept, installdir cut off or empty) stops the leftover search:
    /// the game's own folder must never be offered for deletion.
    #[test]
    fn truncated_manifest_protects_game() {
        for (i, body) in [
            "\"AppState\"
{
	\"appid\"		\"123\"
",
            "\"AppState\"
{
	\"appid\"		\"123\"
	\"installdir\"		\"\"
}
",
            "\"AppState\"
{
	\"appid\"		\"123\"
	\"installdir\"		\"Ga",
        ]
        .iter()
        .enumerate()
        {
            let root = std::env::temp_dir().join(format!("vaporust_trunc_{}_{i}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            let apps = root.join("steamapps");
            fs::create_dir_all(apps.join("common").join("Game")).unwrap();
            fs::write(apps.join("appmanifest_123.acf"), body).unwrap();
            let (_, unsure) = manifests(&root);
            assert!(unsure, "case {i}");
            let _ = fs::remove_dir_all(&root);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_leftovers() {
        let root = std::env::temp_dir().join(format!("vaporust_storage_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let apps = root.join("steamapps");
        for d in ["common/Game", "common/Old Game", "common/Steamworks Shared", "downloading/70", "downloading/99",
            "shadercache/70", "shadercache/555", "workshop/content/555"]
        {
            fs::create_dir_all(apps.join(d)).unwrap();
        }
        for d in ["common/Old Game", "downloading/70", "shadercache/555", "workshop/content/555"] {
            fs::write(apps.join(d).join("f.bin"), [0u8; 100]).unwrap();
        }
        fs::write(apps.join("downloading/99/f.bin"), [0u8; 10]).unwrap();
        fs::write(apps.join("shadercache/70/f.bin"), [0u8; 10]).unwrap();
        fs::write(
            apps.join("appmanifest_70.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\t\"70\"\n\t\"name\"\t\t\"HL\"\n\t\"installdir\"\t\t\"Game\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"SizeOnDisk\"\t\t\"5\"\n}\n",
        )
        .unwrap();
        let busy: HashSet<u32> = [99].into();
        let libs = scan(&root, &busy);
        assert_eq!(libs.len(), 1);
        let l = &libs[0];
        assert_eq!(l.games.len(), 1);
        let kinds: Vec<(Kind, String)> = l
            .leftovers
            .iter()
            .map(|x| (x.kind.clone(), x.path.file_name().unwrap().to_string_lossy().to_string()))
            .collect();
        // Old Game - a folder without an install; 70 in downloading - the game is ready, no download;
        // 99 - downloading (busy); shaders 70 - the game is installed; 555 - an uninstalled game.
        assert!(kinds.contains(&(Kind::Folder, "Old Game".into())));
        assert!(kinds.contains(&(Kind::Download, "70".into())));
        assert!(kinds.contains(&(Kind::Shaders, "555".into())));
        assert!(kinds.contains(&(Kind::Workshop, "555".into())));
        assert_eq!(kinds.len(), 4, "{kinds:?}");
        assert_eq!(l.leftovers.iter().find(|x| x.kind == Kind::Folder).unwrap().size, 100);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore]
    fn recycle_live() {
        let d = std::env::temp_dir().join(format!("vaporust_recycle_{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("x.txt"), "x").unwrap();
        to_recycle_bin(&[&d]).unwrap();
        assert!(!d.exists());
    }

    /// Live test (read only): what is found on this PC.
    #[test]
    #[ignore]
    fn storage_live() {
        let steam = local::find_steam().unwrap();
        for l in scan(&steam.dir, &HashSet::new()) {
            println!("{} | free {:?} | games {}", l.path.display(), l.free.map(net::fmt_bytes), l.games.len());
            for x in &l.leftovers {
                println!("   {:?} {} {}", x.kind, x.path.display(), net::fmt_bytes(x.size));
            }
        }
    }
}

/// The disk bar of the Steam storage manager: Steam games (blue), other files (grey), free (dark),
/// with a legend under it.
fn disk_bar(ui: &mut egui::Ui, total: u64, games: u64, free: u64) {
    let total = total.max(1);
    let other = total.saturating_sub(free).saturating_sub(games);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 14.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 2.0, crate::theme::BUTTON());
    let mut x = rect.left();
    for (part, color) in [(games, crate::theme::ACCENT()), (other, crate::theme::DIM)] {
        let w = rect.width() * part as f32 / total as f32;
        if w > 0.5 {
            p.rect_filled(egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(w, rect.height())), 0.0, color);
            x += w;
        }
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        for (label, size, color) in [
            (tr!("Игры", "Games"), games, crate::theme::ACCENT()),
            (tr!("Другое", "Other"), other, crate::theme::DIM),
            (tr!("Свободно", "Free"), free, crate::theme::BUTTON()),
        ] {
            let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
            ui.painter().rect_filled(r, 2.0, color);
            ui.painter().rect_stroke(r, 2.0, egui::Stroke::new(1.0_f32, crate::theme::DIM));
            ui.label(egui::RichText::new(format!("{label}: {}", net::fmt_bytes(size))).size(12.0).color(crate::theme::TEXT2));
            ui.add_space(10.0);
        }
    });
    ui.add_space(4.0);
}
