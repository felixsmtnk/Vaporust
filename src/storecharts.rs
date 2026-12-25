//! The charts of the store, as on store.steampowered.com/charts: the best sellers and the most played
//! now, the most played on Steam Deck, the best sellers of a week, the top releases of a month.

use std::sync::Arc;

use chrono::{Datelike as _, TimeZone as _};
use eframe::egui::{self, Color32, FontId, RichText};

use crate::net::Cmd;
use crate::store::{self, StoreCmd};
use crate::storewin::look::{self, Acts, Mine};
use crate::storewin::{Page, StoreWin};
use crate::theme;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    /// The best sellers of the price region now.
    Top,
    /// Players in the game now.
    Played,
    /// Steam Deck: 1 - a day, 2 - a week, 3 - a month.
    Deck(u8),
    /// The best sellers of the week that starts then; a country code or [0, 0] - the whole world.
    Weekly(u64, [u8; 2]),
    /// The top releases of the month that starts then.
    Monthly(u64),
}

/// How the place changed since the last chart.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Change {
    New,
    Same,
    Up(u32),
    Down(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub appid: u32,
    pub change: Option<Change>,
    /// Weeks in the chart in a row.
    pub weeks: u32,
    /// Players now and the most of them today.
    pub players: u64,
    pub peak: u64,
    /// The month: 1 - gold, 2 - silver, 3 - bronze.
    pub tier: u8,
}

const API: &str = "https://api.steampowered.com";
const DAY: u64 = 86_400;

/// Weeks of the chart start on Tuesday; the last one that is over.
pub fn last_week(now: u64) -> u64 {
    // The first day of the Unix time was a Thursday: Tuesdays have the remainder 5.
    let days = now / DAY;
    (days.saturating_sub(12) / 7 * 7 + 5) * DAY
}

/// The start of the month `back` months before the current one.
pub fn month_start(now: u64, back: u32) -> u64 {
    let d = chrono::Utc.timestamp_opt(now as i64, 0).single().unwrap_or_default();
    let n = d.year() * 12 + d.month0() as i32 - back as i32;
    chrono::Utc.with_ymd_and_hms(n.div_euclid(12), n.rem_euclid(12) as u32 + 1, 1, 0, 0, 0).single().map_or(0, |t| t.timestamp() as u64)
}

/// The month from 1 as a title.
pub fn month(n: u32) -> &'static str {
    let names = [
        tr!("Январь", "January"),
        tr!("Февраль", "February"),
        tr!("Март", "March"),
        tr!("Апрель", "April"),
        tr!("Май", "May"),
        tr!("Июнь", "June"),
        tr!("Июль", "July"),
        tr!("Август", "August"),
        tr!("Сентябрь", "September"),
        tr!("Октябрь", "October"),
        tr!("Ноябрь", "November"),
        tr!("Декабрь", "December"),
    ];
    names[(n as usize).clamp(1, 12) - 1]
}

pub fn month_name(t: u64) -> String {
    let d = chrono::Utc.timestamp_opt(t as i64, 0).single().unwrap_or_default();
    format!("{} {}", month(d.month()), d.year())
}

fn day(t: u64) -> String {
    chrono::Utc.timestamp_opt(t as i64, 0).single().map(|d| d.format("%d.%m").to_string()).unwrap_or_default()
}

fn change(rank: u32, before: i64) -> Change {
    match before {
        b if b <= 0 => Change::New,
        b if b as u32 == rank => Change::Same,
        b if b as u32 > rank => Change::Up(b as u32 - rank),
        b => Change::Down(rank - b as u32),
    }
}

/// The answer of a chart service: the places with the games.
pub fn parse(v: &serde_json::Value, kind: Kind) -> Vec<Row> {
    let r = &v["response"];
    let list = match kind {
        Kind::Monthly(_) => &r["top_combined_app_and_dlc_releases"],
        _ => &r["ranks"],
    };
    let num = |x: &serde_json::Value| x.as_u64().unwrap_or(0);
    let mut seen = std::collections::HashSet::new();
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| {
            let appid = u32::try_from(x["appid"].as_u64()?).ok().filter(|a| *a != 0 && seen.insert(*a))?;
            let rank = num(&x["rank"]) as u32;
            let before = x["last_week_rank"].as_i64().or(x["last_period_rank"].as_i64());
            Some(Row {
                appid,
                change: match kind {
                    Kind::Weekly(..) | Kind::Deck(_) => Some(change(rank, before.unwrap_or(0))),
                    _ => None,
                },
                weeks: num(&x["consecutive_weeks"]) as u32,
                players: num(&x["concurrent_in_game"]),
                peak: num(&x["peak_in_game"]),
                tier: num(&x["app_release_rank"]).min(3) as u8,
            })
        })
        .collect()
}

/// Public requests of the store, no login.
pub async fn load(kind: Kind, cc: &str) -> Result<Vec<Row>, String> {
    let http = steam::core::net::steam_web_client().map_err(|e| e.to_string())?;
    let context = serde_json::json!({ "language": crate::lang::steam(), "country_code": cc });
    let (method, input) = match kind {
        Kind::Top => {
            let ids = store::fetch_top(cc).await?;
            return Ok(ids.into_iter().map(|appid| Row { appid, change: None, weeks: 0, players: 0, peak: 0, tier: 0 }).collect());
        }
        Kind::Played => ("ISteamChartsService/GetGamesByConcurrentPlayers", serde_json::json!({ "context": context })),
        Kind::Deck(p) => ("ISteamChartsService/GetMostPlayedSteamDeckGames", serde_json::json!({ "context": context, "top_played_period": p, "count": 100 })),
        Kind::Weekly(start, c) => {
            let mut q = serde_json::json!({ "context": context, "start_date": start, "page_start": 0, "page_count": 100 });
            if c[0] != 0 {
                q["country_code"] = String::from_utf8_lossy(&c).into();
            }
            ("IStoreTopSellersService/GetWeeklyTopSellers", q)
        }
        Kind::Monthly(start) => ("ISteamChartsService/GetMonthTopAppReleases", serde_json::json!({ "rtime_month": start, "include_dlc": true, "top_results_limit": 50 })),
    };
    let r = http.get(format!("{API}/{method}/v1/")).query(&[("input_json", input.to_string())]).send().await.map_err(|e| e.to_string())?;
    let v: serde_json::Value = r.json().await.map_err(|e| e.to_string())?;
    let rows = parse(&v, kind);
    if rows.is_empty() {
        return Err(tr!("Steam еще не составил этот чарт для выбранной страны и времени.", "Steam has not made this chart for the chosen country and time yet.").into());
    }
    Ok(rows)
}

/// Countries with a chart of their own: (code, name).
pub async fn countries() -> Vec<(String, String)> {
    let Ok(http) = steam::core::net::steam_web_client() else { return Vec::new() };
    let q = serde_json::json!({ "language": crate::lang::steam() }).to_string();
    let Ok(r) = http.get(format!("{API}/IStoreTopSellersService/GetCountryList/v1/")).query(&[("input_json", q)]).send().await else { return Vec::new() };
    let v: serde_json::Value = r.json().await.unwrap_or_default();
    let mut l: Vec<(String, String)> = v["response"]["countries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| Some((c["country_code"].as_str().filter(|s| s.len() == 2)?.to_string(), c["name"].as_str()?.to_string())))
        .collect();
    l.sort_by_key(|c| c.1.to_lowercase());
    l
}

fn title(k: Kind) -> String {
    match k {
        Kind::Top => tr!("Лидеры продаж", "Top sellers").into(),
        Kind::Played => tr!("Больше всего игроков", "Most played").into(),
        Kind::Deck(_) => tr!("Популярное на Steam Deck", "Top played on Steam Deck").into(),
        Kind::Weekly(..) => tr!("Лидеры продаж недели", "Weekly top sellers").into(),
        Kind::Monthly(t) => trf!("Лучшие новинки: {}", "Top releases: {}", month_name(t)),
    }
}

fn about(k: Kind) -> &'static str {
    match k {
        Kind::Top => tr!("Самые продаваемые сейчас в вашем регионе (по выручке, как на странице Steam).", "The best sellers right now in your region (by revenue, as on the Steam page)."),
        Kind::Played => tr!("Игры, в которые прямо сейчас играет больше всего людей.", "Games that the most people are playing right now."),
        Kind::Deck(_) => tr!("100 игр, в которые больше всего играли на Steam Deck.", "The 100 games played the most on Steam Deck."),
        Kind::Weekly(..) => tr!("100 лидеров продаж недели по выручке.", "The top 100 products of the week by revenue."),
        Kind::Monthly(_) => tr!("50 вышедших за месяц игр и дополнений с самой большой выручкой. Внутри группы порядок случайный.", "The 50 products released this month with the highest revenue. The order inside a group is random."),
    }
}

/// The page: the list of charts on the left (over the chart in a narrow window), the chart itself.
pub(crate) fn page(ui: &mut egui::Ui, w: &mut StoreWin, st: &store::StoreState, m: &Mine, acts: &mut Acts) {
    let now = crate::util::unix_now();
    let wide = ui.available_width() > 820.0;
    let menu_w = 200.0;
    let full = ui.available_width().min(1180.0);
    let left = ((ui.available_width() - full) / 2.0).max(0.0);
    egui::ScrollArea::vertical().id_salt(("charts", w.chart)).auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(12.0);
        ui.horizontal_top(|ui| {
            ui.add_space(left);
            ui.spacing_mut().item_spacing.x = 18.0;
            if wide {
                ui.vertical(|ui| {
                    ui.set_width(menu_w);
                    side(ui, w, now);
                });
            }
            ui.vertical(|ui| {
                ui.set_width(full - if wide { menu_w + 18.0 } else { 0.0 } - 10.0);
                if !wide {
                    ui.menu_button(tr!("Другие чарты", "Other charts"), |ui| {
                        theme::menu_style(ui);
                        ui.set_width(menu_w);
                        side(ui, w, now);
                    });
                }
                chart(ui, w, st, m, acts, now);
                ui.add_space(20.0);
            });
        });
    });
}

/// The menu of the charts.
fn side(ui: &mut egui::Ui, w: &mut StoreWin, now: u64) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let cur = w.chart;
    let mut item = |ui: &mut egui::Ui, on: bool, text: &str, k: Kind| {
        if crate::pagekit::side_row(ui, on, text, "").clicked() {
            w.chart = k;
            ui.close_menu();
        }
    };
    crate::pagekit::side_title(ui, tr!("Сейчас", "Live"));
    item(ui, cur == Kind::Top, tr!("Лидеры продаж", "Top sellers"), Kind::Top);
    item(ui, cur == Kind::Played, tr!("Больше всего игроков", "Most played"), Kind::Played);
    item(ui, matches!(cur, Kind::Deck(_)), "Steam Deck", Kind::Deck(2));
    ui.add_space(12.0);
    crate::pagekit::side_title(ui, tr!("Лидеры продаж недели", "Weekly top sellers"));
    let country = if let Kind::Weekly(_, c) = cur { c } else { [0, 0] };
    for i in 0..3 {
        let t = last_week(now) - i * 7 * DAY;
        let on = matches!(cur, Kind::Weekly(x, _) if x == t);
        item(ui, on, &format!("{} - {}", day(t), day(t + 7 * DAY)), Kind::Weekly(t, country));
    }
    ui.add_space(12.0);
    crate::pagekit::side_title(ui, tr!("Лучшие новинки месяца", "Monthly top releases"));
    for i in 1..=3 {
        let t = month_start(now, i);
        item(ui, cur == Kind::Monthly(t), &month_name(t), Kind::Monthly(t));
    }
}

fn chart(ui: &mut egui::Ui, w: &mut StoreWin, st: &store::StoreState, m: &Mine, acts: &mut Acts, now: u64) {
    theme::page_head(ui, None, &title(w.chart), |_| {});
    ui.add(egui::Label::new(RichText::new(about(w.chart)).size(12.5).color(theme::WEAK)).wrap());
    ui.add_space(8.0);
    match w.chart {
        Kind::Deck(mut p) => {
            if theme::segment(ui, &mut p, &[(1, tr!("За день", "Past day")), (2, tr!("За неделю", "Past week")), (3, tr!("За месяц", "Past month"))]) {
                w.chart = Kind::Deck(p);
            }
        }
        Kind::Weekly(t, c) => {
            if st.first_ask("chart countries") {
                acts.cmds.push(Cmd::Store(StoreCmd::ChartCountries));
            }
            ui.horizontal(|ui| {
                let mut to = t;
                if theme::bare_icon(ui, theme::icon_back, 22.0, true, false).on_hover_text(tr!("Неделей раньше", "A week earlier")).clicked() {
                    to = t.saturating_sub(7 * DAY);
                }
                ui.label(RichText::new(format!("{} - {}", day(t), day(t + 7 * DAY))).font(theme::semibold(14.0)).color(Color32::WHITE));
                if theme::bare_icon(ui, theme::icon_forward, 22.0, t < last_week(now), false).on_hover_text(tr!("Неделей позже", "A week later")).clicked() && t < last_week(now) {
                    to = t + 7 * DAY;
                }
                let mut code = if c[0] == 0 { String::new() } else { String::from_utf8_lossy(&c).to_string() };
                let world = tr!("Весь мир", "Global");
                let name = st.chart_countries.iter().find(|x| x.0 == code).map_or(world, |x| x.1.as_str());
                ui.add_space(10.0);
                egui::ComboBox::from_id_salt("chart_country").selected_text(name).width(170.0).height(320.0).show_ui(ui, |ui| {
                    ui.selectable_value(&mut code, String::new(), world);
                    for (id, n) in &st.chart_countries {
                        ui.selectable_value(&mut code, id.clone(), n.as_str());
                    }
                });
                let b = code.as_bytes();
                w.chart = Kind::Weekly(to, if b.len() == 2 { [b[0], b[1]] } else { [0, 0] });
            });
        }
        _ => {}
    }
    ui.add_space(8.0);
    let k = w.chart;
    if !st.charts.contains_key(&k) && st.first_ask(format!("chart {k:?}")) {
        acts.cmds.push(Cmd::Store(StoreCmd::Charts(k)));
    }
    let rows: Arc<Vec<Row>> = match st.charts.get(&k) {
        None => {
            ui.vertical_centered(crate::spin::spinner);
            return;
        }
        Some(Err(e)) => {
            if theme::failed(ui, e) {
                acts.cmds.push(Cmd::Store(StoreCmd::Charts(k)));
            }
            return;
        }
        Some(Ok(r)) => r.clone(),
    };
    if matches!(k, Kind::Monthly(_)) {
        tiers(ui, &rows, st, m, acts);
    } else {
        table(ui, k, &rows, st, m, acts);
    }
}

/// The releases of a month: gold, silver and bronze groups of capsules.
fn tiers(ui: &mut egui::Ui, rows: &[Row], st: &store::StoreState, m: &Mine, acts: &mut Acts) {
    let groups = [
        (1, tr!("Золото", "Gold"), tr!("Места 1-12", "Places 1-12"), Color32::from_rgb(214, 175, 86)),
        (2, tr!("Серебро", "Silver"), tr!("Места 13-24", "Places 13-24"), Color32::from_rgb(178, 190, 202)),
        (3, tr!("Бронза", "Bronze"), tr!("Места 25-50", "Places 25-50"), Color32::from_rgb(190, 128, 88)),
    ];
    for (tier, name, text, color) in groups {
        let ids: Vec<u32> = rows.iter().filter(|r| r.tier == tier).map(|r| r.appid).collect();
        if ids.is_empty() {
            continue;
        }
        ui.add_space(10.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::hover());
        theme::gradient_rect(ui.painter(), r, color.gamma_multiply(0.35), Color32::TRANSPARENT);
        ui.painter().rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(3.0, r.height())), 0.0, color);
        let g = ui.painter().layout_no_wrap(name.to_uppercase(), theme::semibold(15.0), Color32::WHITE);
        let x = r.left() + 14.0;
        ui.painter().galley(egui::pos2(x, r.center().y - g.size().y / 2.0), g.clone(), Color32::WHITE);
        ui.painter().text(egui::pos2(x + g.size().x + 14.0, r.center().y + 1.0), egui::Align2::LEFT_CENTER, text, FontId::proportional(12.0), theme::TEXT2);
        ui.add_space(8.0);
        look::cards(ui, &ids, 214.0, st, m, acts);
    }
}

/// A chart as a table; the columns that do not fit are left out.
fn table(ui: &mut egui::Ui, k: Kind, rows: &[Row], st: &store::StoreState, m: &Mine, acts: &mut Acts) {
    const H: f32 = 58.0;
    let w = ui.available_width();
    let players = k == Kind::Played;
    let (moves, weeks) = (matches!(k, Kind::Weekly(..) | Kind::Deck(_)), matches!(k, Kind::Weekly(..)) && w > 640.0);
    // From the right edge: (title, width).
    let mut cols: Vec<(&str, f32)> = Vec::new();
    if weeks {
        cols.push((tr!("Недель", "Weeks"), 70.0));
    }
    if moves {
        cols.push((tr!("Изменение", "Change"), 96.0));
    }
    if players {
        if w > 640.0 {
            cols.push((tr!("Пик за сутки", "Peak today"), 110.0));
        }
        cols.push((tr!("Играют сейчас", "Current players"), 120.0));
    }
    cols.push((tr!("Цена", "Price"), 130.0));
    ui.spacing_mut().item_spacing.y = 3.0;
    let (head, _) = ui.allocate_exact_size(egui::vec2(w, 20.0), egui::Sense::hover());
    let small = FontId::proportional(11.5);
    ui.painter().text(head.left_center() + egui::vec2(12.0, 0.0), egui::Align2::LEFT_CENTER, tr!("Место", "Rank"), small.clone(), theme::WEAK);
    let mut x = head.right() - 12.0;
    for (t, cw) in &cols {
        ui.painter().text(egui::pos2(x, head.center().y), egui::Align2::RIGHT_CENTER, *t, small.clone(), theme::WEAK);
        x -= cw;
    }
    for (i, row) in rows.iter().enumerate() {
        let (r, resp) = ui.allocate_exact_size(egui::vec2(w, H), egui::Sense::click());
        if !ui.is_rect_visible(r) {
            continue;
        }
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let a = st.apps.get(&row.appid);
        if a.is_none() {
            acts.missing.push(row.appid);
        }
        ui.painter().rect_filled(r, 2.0, look::plate_bg(resp.hovered()));
        let mid = r.center().y;
        ui.painter().text(egui::pos2(r.left() + 28.0, mid), egui::Align2::CENTER_CENTER, (i + 1).to_string(), theme::semibold(16.0), theme::TEXT2);
        let ih = H - 12.0;
        let img = egui::Rect::from_min_size(egui::pos2(r.left() + 54.0, r.top() + 6.0), egui::vec2(ih * 460.0 / 215.0, ih));
        look::picture(ui, img, row.appid, a);
        let mut x = r.right() - 12.0;
        for (n, (_, cw)) in cols.iter().enumerate() {
            let price = n + 1 == cols.len();
            if price {
                if let Some(a) = a.filter(|_| !m.owned.contains(&row.appid)) {
                    look::price_at(ui, egui::pos2(x, mid), a);
                } else if m.owned.contains(&row.appid) {
                    ui.painter().text(egui::pos2(x, mid), egui::Align2::RIGHT_CENTER, tr!("В библиотеке", "In library"), FontId::proportional(12.0), theme::LINK);
                }
            } else {
                let (text, color) = if weeks && n == 0 {
                    (row.weeks.to_string(), theme::TEXT)
                } else if moves {
                    match row.change {
                        Some(Change::New) => (tr!("новое", "NEW").to_string(), theme::ACCENT_HOVER()),
                        Some(Change::Up(d)) => (format!("+{d}"), theme::GOOD),
                        Some(Change::Down(d)) => (format!("-{d}"), theme::WARN),
                        _ => ("-".to_string(), theme::WEAK),
                    }
                } else if cols.len() == 3 && n == 0 {
                    (store::group_digits(row.peak), theme::TEXT2)
                } else {
                    (store::group_digits(row.players), Color32::WHITE)
                };
                ui.painter().text(egui::pos2(x, mid), egui::Align2::RIGHT_CENTER, text, theme::semibold(13.0), color);
            }
            x -= cw;
        }
        if let Some(a) = a {
            let tx = img.right() + 12.0;
            let name = crate::richtext::fix(ui, &a.name);
            let g = theme::fit_line(ui, &name, theme::semibold(14.5), Color32::WHITE, (x - tx).max(30.0));
            ui.painter().galley(egui::pos2(tx, mid - g.size().y / 2.0), g, Color32::WHITE);
            if resp.contains_pointer() {
                look::hover_card(ui, &resp, a);
            }
        }
        if resp.clicked() {
            acts.page = Some(Page::Game(row.appid));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weeks_and_months() {
        // Thursday, 24 December 2026: the last whole week began on Tuesday the 15th.
        let now = 1_798_106_400;
        assert_eq!(last_week(now), 1_797_292_800);
        // A Tuesday itself: the week that ended today.
        assert_eq!(last_week(1_797_292_800), 1_796_688_000);
        assert_eq!(month_start(now, 1), 1_793_491_200);
        assert_eq!(month_start(now, 12), 1_764_547_200);
    }

    #[test]
    fn reads_the_answers() {
        let v = serde_json::json!({"response": {"ranks": [
            {"rank": 1, "appid": 10, "last_week_rank": 3, "consecutive_weeks": 5},
            {"rank": 2, "appid": 20, "last_week_rank": -1},
            {"rank": 3, "appid": 30, "last_week_rank": 1},
            {"rank": 4, "appid": 40, "last_week_rank": 4},
            {"rank": 5, "appid": 10, "last_week_rank": 4}, {"rank": 6}
        ]}});
        let r = parse(&v, Kind::Weekly(0, [0, 0]));
        assert_eq!(r.iter().map(|x| x.change.unwrap()).collect::<Vec<_>>(), [Change::Up(2), Change::New, Change::Down(2), Change::Same]);
        assert_eq!(r[0].weeks, 5);
        let v = serde_json::json!({"response": {"top_combined_app_and_dlc_releases": [{"appid": 7, "app_release_rank": 2}]}});
        assert_eq!(parse(&v, Kind::Monthly(0))[0].tier, 2);
        assert!(parse(&serde_json::json!([]), Kind::Played).is_empty());
    }

    /// Live, no login: every chart comes with games.
    #[test]
    #[ignore]
    fn charts_come_live() {
        let now = crate::util::unix_now();
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            for k in [Kind::Top, Kind::Played, Kind::Deck(2), Kind::Weekly(last_week(now), [0, 0]), Kind::Weekly(last_week(now), *b"DE"), Kind::Monthly(month_start(now, 1))] {
                let r = load(k, "US").await;
                println!("{k:?}: {:?}", r.as_ref().map(|v| v.len()));
                assert!(r.unwrap().len() >= 50, "{k:?}");
            }
            assert!(countries().await.len() > 10);
        });
    }
}
