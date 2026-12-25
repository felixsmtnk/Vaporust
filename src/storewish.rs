//! "Options" of a wishlist: what to show of it and how, as on the wishlist page of the store.

use std::collections::HashMap;

use eframe::egui::{self, RichText};
use steam::steam_client::StoreAppInfo;

use crate::libfacts::Facts;
use crate::storewin::look;
use crate::theme;

#[derive(Clone, PartialEq, Default)]
pub struct Opts {
    /// The panel is open.
    pub open: bool,
    pub compact: bool,
    /// Works on macOS / on SteamOS and Linux.
    mac: bool,
    linux: bool,
    /// Chosen types; none - all.
    games: bool,
    programs: bool,
    dlc: bool,
    /// The highest price in the smallest unit; None - any.
    price: Option<i64>,
    /// The smallest discount, percent.
    discount: i32,
    hide_early: bool,
    hide_upcoming: bool,
    hide_vr: bool,
    /// Steam Deck: 0 - any, 2 - playable and verified, 3 - verified only.
    deck: u8,
}

/// Categories of the store: "VR Only" is 54, "VR Supported" 53.
const VR_ONLY: u16 = 54;

impl Opts {
    /// How many conditions are set.
    pub fn count(&self) -> usize {
        [self.mac || self.linux, self.games || self.programs || self.dlc, self.price.is_some(), self.discount > 0, self.hide_early || self.hide_upcoming || self.hide_vr, self.deck > 0].iter().filter(|x| **x).count()
    }

    /// Whether the choice needs data that the price list does not have.
    pub fn needs_facts(&self) -> bool {
        self.hide_vr || self.deck > 0
    }

    pub fn fits(&self, a: &StoreAppInfo, f: Option<&Facts>) -> bool {
        let on = |k: &str| a.platforms.iter().any(|p| p.to_lowercase().contains(k));
        if self.mac && !on("mac") || self.linux && !on("linux") {
            return false;
        }
        if self.games || self.programs || self.dlc {
            let fits = match a.app_type.as_str() {
                "Software" | "Tool" => self.programs,
                "DLC" | "Soundtrack" => self.dlc,
                _ => self.games,
            };
            if !fits {
                return false;
            }
        }
        // A game without a price yet is not "cheaper than".
        if self.price.is_some_and(|max| !a.is_free && a.price_cents.is_none_or(|p| p > max)) {
            return false;
        }
        if a.discount_pct < self.discount || self.hide_early && a.is_early_access || self.hide_upcoming && a.coming_soon {
            return false;
        }
        if self.hide_vr && f.is_some_and(|f| f.cats.contains(&VR_ONLY)) {
            return false;
        }
        self.deck == 0 || f.is_some_and(|f| f.deck >= self.deck)
    }

    /// The panel under the title. `all` - the whole list, for the steps of the price.
    pub(crate) fn panel(&mut self, ui: &mut egui::Ui, all: &[&StoreAppInfo]) {
        egui::Frame::none().fill(look::plate_bg(false)).rounding(3.0).inner_margin(egui::Margin::symmetric(14.0, 10.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Min).with_main_wrap(true), |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(22.0, 10.0);
                // A group: its small title over the switches.
                let group = |ui: &mut egui::Ui, title: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
                    ui.allocate_ui_with_layout(egui::vec2(10.0, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                        ui.label(RichText::new(title.to_uppercase()).size(11.0).color(theme::WEAK));
                        add(ui);
                    });
                };
                group(ui, tr!("Вид", "View"), &mut |ui| {
                    theme::segment(ui, &mut self.compact, &[(false, tr!("Подробный", "Expanded")), (true, tr!("Компактный", "Compact"))]);
                    ui.label(RichText::new(tr!("Скидка", "Discount").to_uppercase()).size(11.0).color(theme::WEAK));
                    theme::segment(ui, &mut self.discount, &[(0, tr!("Все", "All")), (1, tr!("Есть", "Any")), (50, "50%+"), (75, "75%+")]);
                });
                group(ui, tr!("Тип", "Type"), &mut |ui| {
                    theme::switch(ui, true, &mut self.games, tr!("Игры", "Games"));
                    theme::switch(ui, true, &mut self.programs, tr!("Программы", "Software"));
                    theme::switch(ui, true, &mut self.dlc, tr!("Дополнения", "DLC"));
                });
                group(ui, tr!("Система", "Platform"), &mut |ui| {
                    theme::switch(ui, true, &mut self.mac, "macOS");
                    theme::switch(ui, true, &mut self.linux, "SteamOS + Linux");
                });
                group(ui, tr!("Не показывать", "Exclude"), &mut |ui| {
                    theme::switch(ui, true, &mut self.hide_early, tr!("Ранний доступ", "Early Access"));
                    theme::switch(ui, true, &mut self.hide_upcoming, tr!("Еще не вышедшие", "Pre-release"));
                    theme::switch(ui, true, &mut self.hide_vr, tr!("Только для VR", "VR only"));
                });
                group(ui, "Steam Deck", &mut |ui| {
                    theme::segment(ui, &mut self.deck, &[(0, tr!("Любая", "Any")), (2, tr!("Играбельно", "Playable")), (3, tr!("Проверено", "Verified"))]);
                    ui.label(RichText::new(tr!("Цена", "Price").to_uppercase()).size(11.0).color(theme::WEAK));
                    // The steps are the prices of the list itself: they are already written in the right money.
                    let steps = steps(all);
                    let mut at = self.price.and_then(|p| steps.iter().position(|s| s.0 >= p)).unwrap_or(steps.len());
                    ui.spacing_mut().slider_width = 130.0;
                    let text = steps.get(at).map_or(tr!("любая", "any").to_string(), |s| trf!("до {}", "up to {}", s.1));
                    ui.horizontal(|ui| {
                        if ui.add(egui::Slider::new(&mut at, 0..=steps.len()).show_value(false)).changed() {
                            self.price = steps.get(at).map(|s| s.0);
                        }
                        ui.label(RichText::new(text).size(12.5));
                    });
                });
            });
            if self.count() > 0 {
                ui.add_space(6.0);
                if theme::text_link(ui, tr!("Сбросить параметры", "Reset options")).clicked() {
                    *self = Self { open: true, compact: self.compact, ..Default::default() };
                }
            }
        });
    }
}

/// The different prices of the list, cheap first; at most 40.
fn steps(all: &[&StoreAppInfo]) -> Vec<(i64, String)> {
    let mut by: HashMap<i64, String> = HashMap::new();
    for a in all {
        if let (Some(c), Some(p)) = (a.price_cents.filter(|c| *c > 0), &a.price) {
            by.entry(c).or_insert_with(|| p.clone());
        }
    }
    let mut l: Vec<(i64, String)> = by.into_iter().collect();
    l.sort_by_key(|x| x.0);
    let n = l.len().div_ceil(40).max(1);
    let last = l.len().saturating_sub(1);
    l.into_iter().enumerate().filter(|(i, _)| i % n == 0 || *i == last).map(|x| x.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices() {
        let a = StoreAppInfo { app_type: "Game".into(), price: Some("$5".into()), price_cents: Some(500), discount_pct: 60, platforms: vec!["windows".into(), "linux".into()], ..Default::default() };
        let yes = |o: Opts| o.fits(&a, None);
        assert!(yes(Opts::default()));
        assert!(yes(Opts { linux: true, games: true, discount: 50, price: Some(500), ..Default::default() }));
        assert!(!yes(Opts { mac: true, ..Default::default() }));
        assert!(!yes(Opts { dlc: true, ..Default::default() }));
        assert!(!yes(Opts { price: Some(499), ..Default::default() }));
        assert!(!yes(Opts { discount: 75, ..Default::default() }));
        // Without the data a rating cannot be promised, and "VR only" is not known to be wrong.
        assert!(!yes(Opts { deck: 2, ..Default::default() }));
        assert!(yes(Opts { hide_vr: true, ..Default::default() }));
        assert!(!Opts { hide_vr: true, ..Default::default() }.fits(&a, Some(&Facts { cats: vec![54], ..Default::default() })));
        assert_eq!(steps(&[&a, &a]), [(500, "$5".to_string())]);
        assert_eq!(Opts { hide_vr: true, hide_early: true, deck: 3, ..Default::default() }.count(), 2);
    }
}
