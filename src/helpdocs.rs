//! The "Help" menu of Steam: legal documents (read inside the program) and "System Information".

use crate::util::Locked as _;
use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText};

use crate::net::NetState;
use crate::richtext::{self, Item};
use crate::{theme, LauncherApp, View};

/// Documents of Steam: (name, address, where the text begins).
#[allow(non_snake_case)]
pub fn DOCS() -> [(&'static str, &'static str, &'static str); 4] {
    [
        (tr!("Политика конфиденциальности", "Privacy Policy"), "https://store.steampowered.com/privacy_agreement/", "id=\"newsColumn\""),
        (tr!("Правовая информация", "Legal Information"), "https://store.steampowered.com/legal/", "id=\"main_content\""),
        (tr!("Соглашение подписчика Steam", "Steam Subscriber Agreement"), "https://store.steampowered.com/subscriber_agreement/", "id=\"ssa_body\""),
        (tr!("Правила возврата средств", "Refund policy"), "https://store.steampowered.com/steam_refunds/", "id=\"main_content\""),
    ]
}

/// The text of a document page: plain headings become the program's headings.
pub fn parse(html: &str, start: &str) -> Vec<Item> {
    let Some(at) = html.find(start) else { return Vec::new() };
    let body = &html[at..];
    let body = &body[body.find('>').map_or(0, |i| i + 1)..];
    let body = body.split("id=\"footer").next().unwrap_or(body);
    // The cut tag of the footer.
    let body = body.rfind('<').filter(|i| !body[*i..].contains('>')).map_or(body, |i| &body[..i]);
    let mut text = body.to_string();
    for n in 1..=4 {
        text = text.replace(&format!("<h{n}>"), "<div class=\"bb_h1\">").replace(&format!("<h{n} "), "<div class=\"bb_h1\" ").replace(&format!("</h{n}>"), "</div>");
    }
    richtext::parse(&text)
}

type Loaded = Option<Result<Vec<Item>, String>>;

#[derive(Default)]
pub struct Ui {
    /// The open document: its number in DOCS(); 99 - the system information.
    pub doc: usize,
    loaded: Arc<Mutex<std::collections::HashMap<(usize, &'static str), Loaded>>>,
    system: Arc<Mutex<Option<Vec<(String, Vec<(String, String)>)>>>>,
}

pub const SYSTEM: usize = 99;

/// Windows version, processor, memory, screen, disks.
fn system_info(gpu: String, screen: String) -> Vec<(String, Vec<(String, String)>)> {
    use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};
    let Ok(s) = System::new_with_specifics(RefreshKind::nothing().with_cpu(CpuRefreshKind::everything()).with_memory(MemoryRefreshKind::everything())) else { return Vec::new() };
    let t = |r: &str, v: String| (r.to_string(), v);
    let mut cpu = s.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default();
    if cpu.is_empty() {
        cpu = std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default();
    }
    let mhz = s.cpus().iter().map(|c| c.frequency()).max().unwrap_or(0);
    let cores = std::thread::available_parallelism().map_or(0, |n| n.get());
    let mut out = vec![
        (
            tr!("Компьютер", "Computer").to_string(),
            vec![
                t(tr!("Система", "Operating system"), sysinfo::System::long_os_version().unwrap_or_default()),
                t(tr!("Сборка", "Build"), sysinfo::System::kernel_version().unwrap_or_default()),
                t(tr!("Программа", "Program"), format!("Vaporust {} ({})", env!("CARGO_PKG_VERSION"), if cfg!(target_pointer_width = "64") { "64 bit" } else { "32 bit" })),
            ],
        ),
        (
            tr!("Процессор", "Processor").to_string(),
            vec![
                t(tr!("Модель", "Model"), cpu),
                t(tr!("Частота", "Speed"), format!("{mhz} MHz")),
                t(tr!("Логических ядер", "Logical processors"), cores.to_string()),
            ],
        ),
        (
            tr!("Память", "Memory").to_string(),
            vec![
                t(tr!("Всего", "Total"), crate::net::fmt_bytes(s.total_memory())),
                t(tr!("Свободно", "Available"), crate::net::fmt_bytes(s.available_memory())),
            ],
        ),
        (tr!("Изображение", "Video").to_string(), vec![t(tr!("Видеокарта", "Graphics card"), gpu), t(tr!("Экран", "Screen"), screen)]),
    ];
    let mut disks = Vec::new();
    for c in 'C'..='Z' {
        let p = std::path::PathBuf::from(format!("{c}:\\"));
        if p.exists() {
            if let Some(free) = crate::local::free_space(&p) {
                disks.push((format!("{c}:"), trf!("свободно {}", "{} free", crate::net::fmt_bytes(free))));
            }
        }
    }
    out.push((tr!("Диски", "Drives").to_string(), disks));
    for (_, rows) in &mut out {
        rows.retain(|r| !r.1.trim().is_empty());
    }
    out
}

fn as_text(info: &[(String, Vec<(String, String)>)]) -> String {
    let mut s = String::new();
    for (head, rows) in info {
        s += &format!("{head}:\r\n");
        for (k, v) in rows {
            s += &format!("    {k}: {v}\r\n");
        }
    }
    s
}

impl LauncherApp {
    pub(crate) fn open_help(&mut self, doc: usize) {
        self.help_ui.doc = doc;
        self.close_extras(View::Help);
        self.view = View::Help;
    }

    pub(crate) fn help_contents(&mut self, ui: &mut egui::Ui, _net: &NetState) {
        let docs = DOCS();
        let doc = self.help_ui.doc;
        egui::SidePanel::left("help_docs").resizable(false).exact_width(230.0).frame(egui::Frame::none().inner_margin(egui::Margin { left: 4.0, right: 8.0, top: 14.0, bottom: 0.0 })).show_separator_line(false).show_inside(ui, |ui| {
            theme::caps_title(ui, tr!("Справка", "Help"), None);
            for (i, d) in docs.iter().enumerate() {
                if theme::side_item(ui, doc == i, d.0, None).clicked() {
                    self.help_ui.doc = i;
                }
            }
            ui.add_space(8.0);
            if theme::side_item(ui, doc == SYSTEM, tr!("Сведения о системе", "System Information"), None).clicked() {
                self.help_ui.doc = SYSTEM;
            }
        });
        egui::CentralPanel::default().show_inside(ui, |ui| {
            if doc == SYSTEM {
                self.system_page(ui);
                return;
            }
            let Some((name, url, start)) = docs.get(doc).copied() else { return };
            let key = (doc, crate::lang::steam());
            let known = self.help_ui.loaded.locked().contains_key(&key);
            if !known {
                self.help_ui.loaded.locked().insert(key, None);
                let (slot, ctx) = (self.help_ui.loaded.clone(), ui.ctx().clone());
                std::thread::spawn(move || {
                    let r = crate::http::get(&format!("{url}?l={}", key.1), 4 << 20, &|| true)
                        .map(|b| parse(&String::from_utf8_lossy(&b.0), start))
                        .and_then(|v| if v.is_empty() { Err(tr!("Steam прислал страницу другого вида.", "Steam sent a page of another kind.").to_string()) } else { Ok(v) });
                    slot.locked().insert(key, Some(r));
                    ctx.request_repaint();
                });
            }
            theme::page_head(ui, None, name, |ui| {
                if theme::text_link(ui, tr!("Открыть на сайте", "Open on the site")).clicked() {
                    crate::util::open_url(ui.ctx(), url);
                }
            });
            let slot = self.help_ui.loaded.clone();
            let slot = slot.locked();
            egui::ScrollArea::vertical().id_salt(("help_doc", doc)).auto_shrink([false, false]).show(ui, |ui| {
                theme::centered(ui, 860.0, |ui| {
                    match slot.get(&key) {
                        Some(Some(Ok(items))) => richtext::show(ui, items),
                        Some(Some(Err(e))) => {
                            theme::empty(ui, theme::icon_info, tr!("Не удалось загрузить", "Could not load"), e);
                        }
                        _ => {
                            crate::spin::spinner(ui);
                        }
                    }
                    ui.add_space(20.0);
                });
            });
        });
    }

    fn system_page(&mut self, ui: &mut egui::Ui) {
        let slot = self.help_ui.system.clone();
        let id = egui::Id::new("system_info_asked");
        if !ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false)) {
            ui.data_mut(|d| d.insert_temp(id, true));
            let ppp = ui.ctx().pixels_per_point();
            let screen = ui.input(|i| i.viewport().monitor_size).map(|s| format!("{} x {}, {}%", (s.x * ppp).round(), (s.y * ppp).round(), (ui.ctx().native_pixels_per_point().unwrap_or(1.0) * 100.0).round())).unwrap_or_default();
            let (gpu, slot, ctx) = (self.gpu_name.clone(), slot.clone(), ui.ctx().clone());
            std::thread::spawn(move || {
                let v = system_info(gpu, screen);
                *slot.locked() = Some(v);
                ctx.request_repaint();
            });
        }
        let info = slot.locked().clone();
        theme::page_head(ui, None, tr!("Сведения о системе", "System Information"), |ui| {
            if let Some(i) = &info {
                if ui.button(tr!("Копировать", "Copy")).clicked() {
                    ui.ctx().copy_text(as_text(i));
                }
            }
            if theme::text_link(ui, tr!("Обновить", "Refresh")).clicked() {
                *slot.locked() = None;
                ui.data_mut(|d| d.remove::<bool>(id));
            }
        });
        let Some(info) = info else {
            crate::spin::spinner(ui);
            return;
        };
        egui::ScrollArea::vertical().id_salt("system_info").auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(720.0);
            for (head, rows) in &info {
                theme::caps_title(ui, head, None);
                theme::block(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::Grid::new(("sysinfo", head)).num_columns(2).spacing([18.0, 6.0]).show(ui, |ui| {
                        for (k, v) in rows {
                            ui.scope(|ui| {
                                ui.set_min_width(170.0);
                                ui.label(RichText::new(k).color(theme::WEAK));
                            });
                            ui.label(v);
                            ui.end_row();
                        }
                    });
                });
                ui.add_space(10.0);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_document() {
        let html = "<div id=\"main_content\"> <h2>Rights</h2> Valve <b>Corp</b><br>2026 <h2 class=\"x\">Law</h2><p>Text</p> <div id=\"footer_spacer\">junk";
        let v = parse(html, "id=\"main_content\"");
        assert_eq!(v, vec![Item::Heading("Rights".into()), Item::Text("Valve Corp\n2026".into()), Item::Heading("Law".into()), Item::Text("Text".into())]);
        assert!(parse("<html>login", "id=\"main_content\"").is_empty());
    }
}
