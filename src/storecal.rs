//! The personal calendar of the store: games picked by Steam for the account that came out lately or
//! come out soon, by days (store.steampowered.com/personalcalendar).

use std::collections::BTreeMap;

use chrono::{Datelike as _, TimeZone as _};
use eframe::egui::{self, Color32, FontId, RichText};
use steam::steam_client::SteamClient;

use crate::net::Cmd;
use crate::store::{self, StoreCmd};
use crate::storewin::look::{self, Acts, Mine};
use crate::storewin::Page;
use crate::theme;

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub appid: u32,
    pub date: u64,
    /// The place in Steam's list for this account, 0 is the best.
    pub rank: u32,
    pub wished: bool,
    pub owned: bool,
    pub early: bool,
}

/// What is chosen on the page.
#[derive(Clone, PartialEq)]
pub struct Opts {
    tag: u32,
    count: usize,
    /// 0 - all, 1 - only from the wishlist, 2 - without them.
    wish: u8,
    hide_owned: bool,
    hide_early: bool,
    find: String,
}

impl Default for Opts {
    fn default() -> Self {
        Self { tag: 0, count: 100, wish: 0, hide_owned: false, hide_early: false, find: String::new() }
    }
}

const BACK: u32 = 30;
const FORWARD: u32 = 42;

pub fn parse(v: &serde_json::Value) -> Vec<Item> {
    let yes = |x: &serde_json::Value| x.as_bool().unwrap_or(false) || x.as_u64() == Some(1);
    let mut l: Vec<Item> = v["arrAppInfos"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| {
            Some(Item {
                appid: u32::try_from(x["nAppID"].as_u64()?).ok().filter(|a| *a != 0)?,
                date: x["nReleaseDate"].as_u64()?,
                rank: x["nRank"].as_u64().unwrap_or(9999) as u32,
                wished: yes(&x["bIsWishlisted"]),
                owned: yes(&x["bIsOwned"]),
                early: yes(&x["bIsEarlyAccess"]),
            })
        })
        .collect();
    l.sort_by_key(|x| x.rank);
    l
}

pub async fn load(client: &SteamClient, tag: u32) -> Result<Vec<Item>, String> {
    let web = crate::webapi::web_session(client).await?;
    let t = web
        .get_text(&format!("https://store.steampowered.com/personalcalendardata?tag={tag}&days_backward={BACK}&days_forward={FORWARD}"))
        .await
        .map_err(|e| format!("{e:#}"))?;
    let v: serde_json::Value = serde_json::from_str(&t).map_err(|_| tr!("Steam не прислал календарь", "Steam did not send the calendar").to_string())?;
    let l = parse(&v);
    if l.is_empty() {
        // "success" with an empty list: nothing fits the tag.
        let why = v["strResultMessage"].as_str().filter(|s| !s.is_empty() && *s != "success");
        return why.map_or(Ok(l), |s| Err(crate::store::plain_text(s)));
    }
    Ok(l)
}

/// The best `count` games that fit the choice.
fn pick<'a>(l: &'a [Item], o: &Opts, m: &Mine) -> Vec<&'a Item> {
    l.iter()
        .filter(|x| match o.wish {
            1 => x.wished || m.wish.contains(&x.appid),
            2 => !x.wished && !m.wish.contains(&x.appid),
            _ => true,
        })
        .filter(|x| !o.hide_owned || !x.owned && !m.owned.contains(&x.appid))
        .filter(|x| !o.hide_early || !x.early)
        .take(o.count)
        .collect()
}

fn local(t: u64) -> chrono::NaiveDate {
    chrono::Local.timestamp_opt(t as i64, 0).single().map(|d| d.date_naive()).unwrap_or_default()
}

pub(crate) fn page(ui: &mut egui::Ui, o: &mut Opts, st: &store::StoreState, m: &Mine, acts: &mut Acts) {
    egui::ScrollArea::vertical().id_salt("calendar").auto_shrink([false, false]).show(ui, |ui| {
        theme::centered(ui, 1180.0, |ui| {
            theme::page_head(ui, None, tr!("Ваш календарь", "Personal calendar"), |_| {});
            let text = trf!(
                "Подборка из {} игр для вас: они вышли недавно или скоро выйдут.",
                "A personalized list of {} games that have released recently or are coming soon.",
                o.count
            );
            ui.add(egui::Label::new(RichText::new(text).size(12.5).color(theme::WEAK)).wrap());
            ui.add_space(8.0);
            options(ui, o, st, acts);
            if !st.calendar.contains_key(&o.tag) && st.first_ask(format!("calendar {}", o.tag)) {
                acts.cmds.push(Cmd::Store(StoreCmd::Calendar(o.tag)));
            }
            let all = match st.calendar.get(&o.tag) {
                None => {
                    ui.add_space(40.0);
                    ui.vertical_centered(crate::spin::spinner);
                    return;
                }
                Some(Err(e)) => {
                    if theme::failed(ui, e) {
                        acts.cmds.push(Cmd::Store(StoreCmd::Calendar(o.tag)));
                    }
                    return;
                }
                Some(Ok(l)) => l.clone(),
            };
            let now = crate::util::unix_now();
            let list = pick(&all, o, m);
            if list.is_empty() {
                theme::empty(ui, theme::icon_clock, tr!("Ничего не подошло", "Nothing fits"), tr!("Выберите другую метку или снимите фильтры.", "Choose another tag or remove the filters."));
                return;
            }
            let week = now.saturating_sub(7 * 86_400);
            let past = |from: u64, to: u64| list.iter().filter(|x| x.date >= from && x.date < to).map(|x| x.appid).collect::<Vec<u32>>();
            for (title, ids, rows) in [
                (tr!("Вышли за последний месяц", "Released in the last month"), past(0, week), 2),
                (tr!("Вышли за последние 7 дней", "Released in the last 7 days"), past(week, now), 2),
            ] {
                if !ids.is_empty() {
                    look::shelf(ui, title, &Some(Ok(ids)), rows, false, st, m, acts);
                }
            }
            look::heading(ui, tr!("Скоро выйдут", "Upcoming"), None);
            weeks(ui, &list, local(now), st, m, acts);
            ui.add_space(24.0);
        });
    });
}

/// Tag, number of games, wishlisted games, two switches.
fn options(ui: &mut egui::Ui, o: &mut Opts, st: &store::StoreState, acts: &mut Acts) {
    if st.tags.is_empty() && st.first_ask("tags") {
        acts.cmds.push(Cmd::Store(StoreCmd::Tags));
    }
    egui::Frame::none().fill(look::plate_bg(false)).rounding(3.0).inner_margin(egui::Margin::symmetric(12.0, 9.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 7.0);
            let label = |ui: &mut egui::Ui, t: &str| ui.label(RichText::new(t).size(12.0).color(theme::WEAK));
            label(ui, tr!("Метка", "Tag"));
            let any = tr!("любая", "any");
            let name = st.tags.iter().find(|t| t.0 == o.tag).map_or(any, |t| t.1.as_str()).to_string();
            egui::ComboBox::from_id_salt("cal_tag").selected_text(name).width(150.0).height(340.0).show_ui(ui, |ui| {
                theme::search_field(ui, &mut o.find, tr!("Найти метку", "Find a tag"), 150.0);
                let q = o.find.trim().to_lowercase();
                ui.selectable_value(&mut o.tag, 0, any);
                for (id, n) in st.tags.iter().filter(|t| q.is_empty() || t.1.to_lowercase().contains(&q)) {
                    ui.selectable_value(&mut o.tag, *id, n.as_str());
                }
            });
            label(ui, tr!("Игр", "Games"));
            theme::segment(ui, &mut o.count, &[(25, "25"), (50, "50"), (100, "100"), (250, "250"), (500, "500")]);
            label(ui, tr!("Из желаемого", "Wishlisted"));
            theme::segment(ui, &mut o.wish, &[(0, tr!("Показать", "Show")), (2, tr!("Скрыть", "Hide")), (1, tr!("Только они", "Only"))]);
            theme::switch(ui, true, &mut o.hide_owned, tr!("Скрыть купленные", "Hide owned"));
            theme::switch(ui, true, &mut o.hide_early, tr!("Скрыть ранний доступ", "Hide Early Access"));
        });
    });
}

/// Weeks from today on: a column for every working day, the weekend only if something comes out then.
fn weeks(ui: &mut egui::Ui, list: &[&Item], today: chrono::NaiveDate, st: &store::StoreState, m: &Mine, acts: &mut Acts) {
    let mut days: BTreeMap<chrono::NaiveDate, Vec<&Item>> = BTreeMap::new();
    for x in list {
        let d = local(x.date);
        if d >= today {
            days.entry(d).or_default().push(x);
        }
    }
    let Some((last, _)) = days.last_key_value() else {
        ui.label(RichText::new(tr!("Среди подобранных игр нет тех, что скоро выйдут.", "None of the picked games comes out soon.")).color(theme::WEAK));
        return;
    };
    let last = *last;
    const GAP: f32 = 8.0;
    let mut monday = today - chrono::Days::new(today.weekday().num_days_from_monday() as u64);
    let names = [tr!("Пн", "Mon"), tr!("Вт", "Tue"), tr!("Ср", "Wed"), tr!("Чт", "Thu"), tr!("Пт", "Fri"), tr!("Сб", "Sat"), tr!("Вс", "Sun")];
    // A narrow window: the days with games one after another.
    let narrow = ui.available_width() < 700.0;
    while monday <= last {
        let week: Vec<chrono::NaiveDate> = (0..7).map(|i| monday + chrono::Days::new(i)).collect();
        monday = monday + chrono::Days::new(7);
        if !week.iter().any(|d| days.contains_key(d)) {
            continue;
        }
        let shown: Vec<chrono::NaiveDate> = week.iter().copied().enumerate().filter(|(i, d)| if narrow { days.contains_key(d) } else { *i < 5 || days.contains_key(d) }).map(|x| x.1).collect();
        let columns = if narrow { 1 } else { shown.len() };
        let cw = (ui.available_width() + GAP) / columns as f32 - GAP;
        for line in shown.chunks(columns) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for d in line {
                    ui.vertical(|ui| {
                        ui.set_width(cw);
                        ui.spacing_mut().item_spacing.y = 6.0;
                        let (r, _) = ui.allocate_exact_size(egui::vec2(cw, 26.0), egui::Sense::hover());
                        let now = *d == today;
                        ui.painter().rect_filled(r, 2.0, if now { theme::ACCENT() } else { look::plate_bg(false) });
                        let c = if now { Color32::WHITE } else if *d < today { theme::DIM } else { theme::TEXT2 };
                        let name = if now { tr!("Сегодня", "Today") } else { names[d.weekday().num_days_from_monday() as usize] };
                        ui.painter().text(r.left_center() + egui::vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, name, theme::semibold(12.5), c);
                        ui.painter().text(r.right_center() - egui::vec2(8.0, 0.0), egui::Align2::RIGHT_CENTER, d.format("%d.%m").to_string(), FontId::proportional(12.0), c);
                        for x in days.get(d).into_iter().flatten() {
                            let a = st.apps.get(&x.appid);
                            if a.is_none() {
                                acts.missing.push(x.appid);
                            }
                            if look::card(ui, x.appid, a, cw.min(300.0), m).clicked() {
                                acts.page = Some(Page::Game(x.appid));
                            }
                        }
                    });
                }
            });
            ui.add_space(6.0);
        }
        ui.add_space(6.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_picks() {
        let v = serde_json::json!({"strResultMessage": "success", "arrAppInfos": [
            {"nAppID": 3, "nReleaseDate": 30, "nRank": 2, "bIsWishlisted": true},
            {"nAppID": 1, "nReleaseDate": 10, "nRank": 0, "bIsOwned": true},
            {"nAppID": 2, "nReleaseDate": 20, "nRank": 1, "bIsEarlyAccess": true},
            {"nAppID": 0, "nReleaseDate": 20}, {"nAppID": 9}
        ]});
        let l = parse(&v);
        assert_eq!(l.iter().map(|x| x.appid).collect::<Vec<_>>(), [1, 2, 3]);
        let none = Default::default();
        let m = Mine { owned: &none, installed: &none, wish: &none, minutes: &Default::default(), people: &Default::default() };
        let ids = |o: &Opts| pick(&l, o, &m).iter().map(|x| x.appid).collect::<Vec<_>>();
        assert_eq!(ids(&Opts { count: 2, ..Default::default() }), [1, 2]);
        assert_eq!(ids(&Opts { hide_owned: true, hide_early: true, ..Default::default() }), [3]);
        assert_eq!(ids(&Opts { wish: 1, ..Default::default() }), [3]);
        assert_eq!(ids(&Opts { wish: 2, ..Default::default() }), [1, 2]);
        assert!(parse(&serde_json::json!({})).is_empty());
    }
}
