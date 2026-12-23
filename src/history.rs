//! The purchase history of the account (store.steampowered.com/account/history) as a page: search,
//! choice of the kind, what was paid and how the wallet changed. View only.

use eframe::egui;

use crate::net::{Cmd, NetState};
use crate::wallet::WalletRow;
use crate::{theme, LauncherApp, View};

#[derive(Default)]
pub struct Ui {
    asked: bool,
    find: String,
    /// The chosen kind ("Purchase", "Refund", "Market Transaction"...); empty - all.
    kind: String,
}

/// The first word group of the kind: "Purchase Steam Wallet" is a purchase paid from the wallet.
fn base_kind(all: &[WalletRow], r: &WalletRow) -> String {
    // "3 transactions (purchase/sale)" of the market: the number is not a kind of its own.
    if r.kind.starts_with(|c: char| c.is_ascii_digit()) {
        if let Some(k) = crate::util::between(&r.kind, "(", ")") {
            return k.to_string();
        }
    }
    // The shortest kind that begins the text is the kind itself, the rest is the way of payment.
    all.iter().map(|x| x.kind.as_str()).filter(|k| !k.is_empty() && r.kind.starts_with(k)).min_by_key(|k| k.len()).unwrap_or(&r.kind).to_string()
}

fn kinds(all: &[WalletRow]) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for r in all {
        let k = base_kind(all, r);
        if !k.is_empty() && !v.contains(&k) {
            v.push(k);
        }
    }
    v
}

impl LauncherApp {
    pub(crate) fn open_history(&mut self) {
        self.close_extras(View::History);
        self.history_ui = Ui::default();
        self.view = View::History;
    }

    pub(crate) fn history_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let u = &mut self.history_ui;
        let mut again = !u.asked;
        theme::page_head(ui, None, tr!("История покупок", "Purchase History"), |ui| {
            again |= theme::text_link(ui, tr!("Обновить", "Refresh")).clicked();
        });
        if again && net.account.is_some() {
            u.asked = true;
            let _ = self.tx.send(Cmd::WalletHistory);
        }
        let rows = match &net.wallet_history {
            None => {
                crate::spin::spinner(ui);
                return;
            }
            Some(Err(e)) => {
                theme::empty(ui, theme::icon_clock, tr!("Не удалось загрузить", "Could not load"), e);
                return;
            }
            Some(Ok(r)) => r,
        };
        let demo = crate::demo::on();
        ui.horizontal_wrapped(|ui| {
            theme::search_field(ui, &mut u.find, tr!("Поиск по покупкам", "Search purchases"), 240.0);
            let all = tr!("Все операции", "All transactions");
            egui::ComboBox::from_id_salt("history_kind").width(220.0).truncate().selected_text(if u.kind.is_empty() { all } else { &u.kind }).show_ui(ui, |ui| {
                ui.selectable_value(&mut u.kind, String::new(), all);
                for k in kinds(rows) {
                    ui.selectable_value(&mut u.kind, k.clone(), k);
                }
            });
        });
        ui.add_space(6.0);
        let find = u.find.trim().to_lowercase();
        let shown: Vec<&WalletRow> = rows
            .iter()
            .filter(|r| find.is_empty() || r.items.to_lowercase().contains(&find) || r.date.to_lowercase().contains(&find))
            .filter(|r| u.kind.is_empty() || base_kind(rows, r) == u.kind)
            .collect();
        if shown.is_empty() {
            theme::empty(ui, theme::icon_search, tr!("Ничего не найдено", "Nothing found"), "");
            return;
        }
        // Columns: the date, what, how, paid, the wallet.
        let w = ui.available_width() - 14.0;
        let wide = w > 700.0;
        let (d, t, c, b) = (104.0, 96.0, 96.0, if wide { 96.0 } else { 0.0 });
        let kind_w = if wide { 190.0 } else { 0.0 };
        let what = (w - d - t - c - b - kind_w).max(120.0);
        let cell = |ui: &egui::Ui, r: egui::Rect, x: f32, cw: f32, text: &str, color: egui::Color32, right: bool, font: egui::FontId| {
            if cw <= 0.0 {
                return;
            }
            let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(cw - 12.0);
            let g = ui.painter().layout_job(job);
            let gx = if right { r.left() + x + cw - 12.0 - g.size().x } else { r.left() + x + 8.0 };
            ui.painter().galley(egui::pos2(gx, r.center().y - g.size().y / 2.0), g, color);
        };
        let line = |ui: &egui::Ui, r: egui::Rect, v: [&str; 6], color: [egui::Color32; 6], font: egui::FontId| {
            let mut x = 0.0;
            for (i, cw) in [d, what, kind_w, t, c, b].into_iter().enumerate() {
                cell(ui, r, x, cw, v[i], color[i], i > 2, font.clone());
                x += cw;
            }
        };
        let (r, _) = ui.allocate_exact_size(egui::vec2(w, 24.0), egui::Sense::hover());
        line(ui, r, [tr!("ДАТА", "DATE"), tr!("ПРЕДМЕТЫ", "ITEMS"), tr!("ТИП", "TYPE"), tr!("СУММА", "TOTAL"), tr!("КОШЕЛЕК", "WALLET"), tr!("БАЛАНС", "BALANCE")], [theme::SECTION; 6], theme::semibold(11.5));
        ui.spacing_mut().item_spacing.y = 2.0;
        egui::ScrollArea::vertical().id_salt("history").auto_shrink([false, false]).show_rows(ui, 34.0, shown.len(), |ui, range| {
            for r in &shown[range] {
                let (q, resp) = ui.allocate_exact_size(egui::vec2(w, 34.0), egui::Sense::hover());
                ui.painter().rect_filled(q, 2.0, if resp.hovered() { theme::BUTTON() } else { theme::CARD() });
                let hide = |s: &'_ str| if demo { "-".to_string() } else { s.to_string() };
                let change = hide(&r.change);
                let tone = if r.change.starts_with('+') { theme::GOOD } else { theme::TEXT2 };
                line(
                    ui,
                    q,
                    [&r.date, &r.items, &if r.kind.starts_with(|c: char| c.is_ascii_digit()) { base_kind(rows, r) } else { r.kind.clone() }, &hide(&r.total), &change, &hide(&r.balance)],
                    [theme::WEAK, theme::TEXT, theme::WEAK, theme::TEXT, tone, theme::WEAK],
                    egui::FontId::proportional(13.0),
                );
                resp.on_hover_text(format!("{}\n{}", r.items, r.kind));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_without_the_way_of_payment() {
        let row = |k: &str| WalletRow { kind: k.into(), ..Default::default() };
        let all = [row("Purchase Steam Wallet"), row("Purchase"), row("Refund"), row("Purchase Visa")];
        assert_eq!(kinds(&all), vec!["Purchase".to_string(), "Refund".to_string()]);
    }
}
