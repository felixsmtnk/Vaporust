//! "Statistics": playtime. Steam keeps only "total" and "two weeks", so
//! Vaporust records the daily history itself: on every library refresh it compares
//! each game's total time with the previous one and attributes the difference to today.
//! File: <Vaporust data folder>\playtime_<SteamID>.json - each account has its own history.

use crate::util::Locked as _;
use crate::net::{Cmd, NetState};
use crate::LauncherApp;
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Default, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct History {
    /// Whose history (SteamID). Each account has its own file: otherwise the second account's total time
    /// would count as "played today".
    pub owner: u64,
    /// The old shared history is already merged into this one (merging again would double the hours).
    pub legacy_imported: bool,
    /// Day recording started (YYYY-MM-DD).
    pub since: String,
    /// Last known total time: appid -> minutes.
    pub last: BTreeMap<u32, u32>,
    /// Day -> (appid -> minutes played that day).
    pub days: BTreeMap<String, BTreeMap<u32, u32>>,
}

fn data_dir() -> Option<PathBuf> {
    if crate::portable::enabled() { crate::portable::data_dir() } else { crate::portable::normal_dir() }
}

fn file_for(owner: u64) -> Option<PathBuf> {
    data_dir().map(|d| d.join(format!("playtime_{owner}.json")))
}

fn read(p: &std::path::Path) -> Option<History> {
    std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str(&t).ok())
}

/// History of account `owner` (own file). The old shared history (playtime.json from versions before
/// the per-account split) is not given to anyone by the program itself: whose it is cannot be known reliably.
/// The user moves it in "Statistics" (take_legacy) or declines (decline_legacy).
pub fn load_for(owner: u64) -> History {
    file_for(owner).and_then(|p| read(&p)).map(|h| History { owner, ..h }).unwrap_or(History { owner, ..Default::default() })
}

fn legacy_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join("playtime.json"))
}

/// The old shared history, if not moved and not declined yet.
pub fn legacy() -> Option<History> {
    legacy_path().and_then(|p| read(&p))
}

/// Move the old history into the history of account `owner` (at the user's request): days
/// are added to those already recorded, the last known times are taken from the new one. The old file
/// is renamed only after a successful write.
/// Returns the history and a warning (if the move succeeded but the old file could not be removed).
pub fn take_legacy(owner: u64, current: &History) -> Result<(History, Option<String>), String> {
    let old_path = legacy_path().ok_or(tr!("нет папки данных", "no data folder"))?;
    let old = read(&old_path).ok_or(tr!("старой истории больше нет", "the old history is gone"))?;
    if current.legacy_imported {
        // Already moved (for example the old file could not be removed last time) - do not add it twice.
        let _ = std::fs::rename(&old_path, old_path.with_extension("json.migrated"));
        return Ok((current.clone(), None));
    }
    let mut h = current.clone();
    h.owner = owner;
    h.legacy_imported = true;
    for (day, games) in old.days {
        let d = h.days.entry(day).or_default();
        for (app, min) in games {
            *d.entry(app).or_default() += min;
        }
    }
    if h.since.is_empty() || (!old.since.is_empty() && old.since < h.since) {
        h.since = old.since;
    }
    for (app, total) in old.last {
        h.last.entry(app).or_insert(total);
    }
    // First write the moved history (marked legacy_imported), then remove the old file.
    // If removal fails - the move still happened, and the mark prevents adding the hours twice.
    save(&h)?;
    let warn = std::fs::rename(&old_path, old_path.with_extension("json.migrated"))
        .err()
        .map(|e| trf!("История перенесена, но старый файл убрать не удалось ({e}). Повторно часы не сложатся.", "The history was moved, but the old file could not be removed ({e}). The hours will not be added twice."));
    Ok((h, warn))
}


/// Whether the old shared file looks like the history of an account with these games: at least 80% of the file's games
/// are owned, and none has more time in the file than now (playtime does not decrease).
pub fn adopt_legacy(h: &History, totals: &[(u32, u32)]) -> bool {
    if h.last.is_empty() {
        return false;
    }
    let now: std::collections::HashMap<u32, u32> = totals.iter().copied().collect();
    let mine = h.last.keys().filter(|id| now.contains_key(id)).count();
    let consistent = h.last.iter().all(|(id, old)| now.get(id).is_none_or(|cur| old <= cur));
    mine * 10 >= h.last.len() * 8 && consistent
}

fn save(h: &History) -> Result<(), String> {
    let p = file_for(h.owner).filter(|_| h.owner != 0).ok_or(tr!("нет папки данных", "no data folder"))?;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string(h).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())
}

/// Take new total times (appid, minutes) into account. Returns true if something changed.
/// The first time it only remembers (otherwise all past hours would land on one day).
pub fn record(h: &mut History, today: &str, totals: &[(u32, u32)]) -> bool {
    if h.since.is_empty() {
        h.since = today.to_string();
        h.last = totals.iter().copied().collect();
        return true;
    }
    let mut changed = false;
    for &(appid, total) in totals {
        let prev = h.last.get(&appid).copied();
        match prev {
            Some(p) if total > p => {
                *h.days.entry(today.to_string()).or_default().entry(appid).or_default() += total - p;
                h.last.insert(appid, total);
                changed = true;
            }
            None => {
                // A new game on the account: its past time is not attributed to today.
                h.last.insert(appid, total);
                changed = true;
            }
            _ => {}
        }
    }
    changed
}

/// Minutes per day for the last `n` days (oldest first): (day, minutes).
pub fn per_day(h: &History, today: chrono::NaiveDate, n: i64) -> Vec<(chrono::NaiveDate, u32)> {
    (0..n)
        .rev()
        .map(|i| {
            let d = today - chrono::Duration::days(i);
            let key = d.format("%Y-%m-%d").to_string();
            (d, h.days.get(&key).map(|m| m.values().sum()).unwrap_or(0))
        })
        .collect()
}

#[derive(Default)]
pub struct StatsUi {
    pub open: bool,
    pub asked: bool,
    /// 0 - playtime, 1 - achievements.
    pub tab: u8,
    pub ach_asked: bool,
    pub history: Option<History>,
    /// The last accounted game list (shows that the library was refreshed).
    pub seen: usize,
    pub seen_sum: u64,
    /// When we last asked to refresh the library for the statistics.
    pub refresh_at: Option<std::time::Instant>,
    /// For which account the old shared history was already checked and whether it exists.
    pub legacy_checked: Option<u64>,
    pub legacy_present: bool,
}

fn hours(min: u32) -> String {
    if min < 60 {
        trf!("{min} мин", "{min} min")
    } else {
        trf!("{:.1} ч", "{:.1} h", min as f32 / 60.0)
    }
}

impl LauncherApp {
    pub(crate) fn open_stats(&mut self) {
        self.close_extras(crate::View::Stats);
        self.stats_ui.open = true;
        self.stats_ui.asked = false;
        self.view = crate::View::Stats;
    }

    /// Every frame (cheap): the library was refreshed - record the time difference.
    /// Every 30 minutes while Vaporust is open and logged in - refresh the library (playtime).
    pub(crate) fn stats_tick(&mut self, net: &NetState) {
        if net.account.is_none() || net.owned.is_empty() {
            return;
        }
        let Some(me) = net.my_id else { return };
        // The account changed - its own history and "what is already accounted" from scratch.
        if self.stats_ui.history.as_ref().is_some_and(|h| h.owner != me) {
            self.stats_ui.history = None;
            self.stats_ui.seen = 0;
            self.stats_ui.seen_sum = 0;
        }
        let sum: u64 = net.owned.iter().map(|g| g.playtime_forever_minutes as u64).sum();
        if self.stats_ui.seen != net.owned.len() || self.stats_ui.seen_sum != sum {
            self.stats_ui.seen = net.owned.len();
            self.stats_ui.seen_sum = sum;
            let h = self.stats_ui.history.get_or_insert_with(|| load_for(me));
            let today = chrono::Local::now().format("%Y-%m-%d").to_string();
            let totals: Vec<(u32, u32)> = net.owned.iter().map(|g| (g.app_id, g.playtime_forever_minutes)).collect();
            if record(h, &today, &totals) {
                if let Err(e) = save(h) {
                    crate::errlog::write(tr!("статистика", "statistics"), &trf!("не записана: {e}", "not written: {e}"));
                }
            }
        }
        let due = self.stats_ui.refresh_at.get_or_insert_with(std::time::Instant::now).elapsed() >= std::time::Duration::from_secs(1800);
        if due && !net.busy {
            self.stats_ui.refresh_at = Some(std::time::Instant::now());
            let _ = self.tx.send(Cmd::RefreshLibrary);
        }
    }

    /// The old shared history (from versions before the per-account split): ask whose it is.
    fn legacy_offer(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let Some(me) = net.my_id else { return };
        // A refusal is per account: the offer stays for the real owner.
        if self.settings.legacy_declined.contains(&me) || self.stats_ui.history.as_ref().is_some_and(|h| h.legacy_imported) {
            return;
        }
        if self.stats_ui.legacy_checked == Some(me) && !self.stats_ui.legacy_present {
            return;
        }
        if self.stats_ui.legacy_checked != Some(me) {
            self.stats_ui.legacy_checked = Some(me);
            self.stats_ui.legacy_present = legacy().is_some();
        }
        let Some(old) = legacy() else {
            self.stats_ui.legacy_present = false;
            return;
        };
        let totals: Vec<(u32, u32)> = net.owned.iter().map(|g| (g.app_id, g.playtime_forever_minutes)).collect();
        let likely = adopt_legacy(&old, &totals);
        egui::Frame::none().fill(crate::theme::CARD()).rounding(4.0).inner_margin(10.0).show(ui, |ui| {
            ui.label(egui::RichText::new(tr!("Найдена история времени из прошлых версий Vaporust", "Playtime history from earlier Vaporust versions found")).strong());
            ui.label(trf!(
                "Ведется с {}, дней с записями: {}. Раньше она была общей для всех аккаунтов на этом ПК, поэтому Vaporust не знает, чья она.", "Kept since {}, days with records: {}. It used to be shared by all accounts on this PC, so Vaporust does not know whose it is.",
                if old.since.is_empty() { "?" } else { &old.since },
                old.days.len()
            ));
            if !likely {
                ui.colored_label(crate::theme::WARN, tr!("Похоже, это история другого аккаунта: игры или время в ней не совпадают с этим аккаунтом.", "This looks like another account's history: its games or times do not match this account."));
            }
            ui.horizontal(|ui| {
                if ui.button(tr!("Это моя история - перенести", "This is my history - move it")).clicked() {
                    let cur = self.stats_ui.history.clone().unwrap_or(History { owner: me, ..Default::default() });
                    match take_legacy(me, &cur) {
                        Ok((h, warn)) => {
                            self.stats_ui.history = Some(h);
                            self.stats_ui.legacy_present = false;
                            if let Some(w) = warn {
                                crate::popup::push(crate::popup::Kind::Info, tr!("Статистика", "Statistics"), w);
                            }
                        }
                        Err(e) => crate::popup::push(crate::popup::Kind::Info, tr!("Статистика", "Statistics"), trf!("Не перенесено: {e}", "Not moved: {e}")),
                    }
                }
                if ui.button(tr!("Это не моя", "It is not mine")).clicked() {
                    // Only for this account: the file stays, other accounts will see the offer.
                    self.settings.legacy_declined.push(me);
                }
            });
        });
        ui.add_space(8.0);
    }

    /// Progress in achievements over the whole library: what is close to 100% comes first.
    fn stats_achievements(&mut self, ui: &mut egui::Ui, net: &NetState) {
        if !self.stats_ui.ach_asked && !net.owned.is_empty() {
            self.stats_ui.ach_asked = true;
            // Only games that were started can have something unlocked.
            let ids: Vec<u32> = net.owned.iter().filter(|g| g.playtime_forever_minutes > 0 && !net.ach_progress.contains_key(&g.app_id)).map(|g| g.app_id).collect();
            for part in ids.chunks(100) {
                let _ = self.tx.send(Cmd::AchProgress(part.to_vec()));
            }
        }
        let mut list: Vec<(u32, &str, u32, u32, u32)> = net
            .owned
            .iter()
            .filter_map(|g| net.ach_progress.get(&g.app_id).filter(|p| p.1 > 0).map(|p| (g.app_id, g.name.as_str(), p.0, p.1, g.playtime_forever_minutes)))
            .collect();
        if list.is_empty() {
            if net.ach_progress.is_empty() && net.account.is_some() {
                crate::spin::spinner(ui);
            } else {
                crate::theme::empty(ui, crate::theme::icon_shield, tr!("Достижений пока нет", "No achievements yet"), tr!("Они появятся здесь, когда вы поиграете в игры с достижениями.", "They appear here when you play games with achievements."));
            }
            return;
        }
        let frac = |x: &(u32, &str, u32, u32, u32)| x.2 as f32 / x.3 as f32;
        let done: u32 = list.iter().map(|x| x.2).sum();
        let perfect = list.iter().filter(|x| x.2 >= x.3).count();
        let started: Vec<f32> = list.iter().filter(|x| x.2 > 0).map(frac).collect();
        let average = if started.is_empty() { 0.0 } else { started.iter().sum::<f32>() / started.len() as f32 * 100.0 };
        let mut open = None;
        egui::ScrollArea::vertical().id_salt("stats_ach").auto_shrink([false, false]).show(ui, |ui| {
            crate::theme::number_plates(
                ui,
                &[
                    (done.to_string(), tr!("достижений получено", "achievements unlocked")),
                    (perfect.to_string(), tr!("игр пройдено на 100%", "perfect games")),
                    (format!("{average:.0}%"), tr!("в среднем по начатым играм", "average game completion")),
                    (list.len().to_string(), tr!("игр с достижениями", "games with achievements")),
                ],
            );
            ui.add_space(14.0);
            list.sort_by(|a, b| frac(b).total_cmp(&frac(a)).then(b.4.cmp(&a.4)));
            let groups: [(&str, Vec<&(u32, &str, u32, u32, u32)>); 4] = [
                (tr!("Осталось немного", "Almost there"), list.iter().filter(|x| x.2 < x.3 && (frac(x) >= 0.7 || x.3 - x.2 <= 3) && x.2 > 0).collect()),
                (tr!("В процессе", "In progress"), list.iter().filter(|x| x.2 > 0 && frac(x) < 0.7 && x.3 - x.2 > 3).collect()),
                (tr!("Пройдено на 100%", "Perfect games"), list.iter().filter(|x| x.2 >= x.3).collect()),
                (tr!("Не начато", "Not started"), list.iter().filter(|x| x.2 == 0).collect()),
            ];
            for (title, games) in groups.iter().filter(|g| !g.1.is_empty()) {
                crate::theme::caps_title(ui, title, Some(games.len()));
                for x in games {
                    if crate::theme::game_bar(ui, x.0, x.1, &format!("{} / {}", x.2, x.3), frac(x)).on_hover_text(trf!("{:.0}%, в игре {}", "{:.0}%, played {}", frac(x) * 100.0, hours(x.4))).clicked() {
                        open = Some((x.0, x.1.to_string()));
                    }
                }
                ui.add_space(12.0);
            }
        });
        if let Some((id, name)) = open {
            self.open_achievements(id, name);
        }
    }

    pub(crate) fn stats_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        if !self.stats_ui.asked && net.account.is_some() {
            self.stats_ui.asked = true;
            let _ = self.tx.send(Cmd::MyRecent);
        }
        let h = match (net.my_id, self.stats_ui.history.as_ref()) {
            (Some(me), Some(h)) if h.owner == me => h.clone(),
            (Some(me), _) => self.stats_ui.history.insert(load_for(me)).clone(),
            _ => History::default(),
        };
        crate::theme::page_head(ui, None, tr!("Статистика", "Statistics"), |_| {});
        ui.horizontal(|ui| {
            for (i, t) in [tr!("Время в играх", "Playtime"), tr!("Достижения", "Achievements")].into_iter().enumerate() {
                if crate::theme::tab(ui, self.stats_ui.tab == i as u8, t).clicked() {
                    self.stats_ui.tab = i as u8;
                }
            }
        });
        ui.add_space(8.0);
        if self.stats_ui.tab == 1 {
            self.stats_achievements(ui, net);
            return;
        }
        self.legacy_offer(ui, net);
        let mut open: Option<u32> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let total: u32 = net.owned.iter().map(|g| g.playtime_forever_minutes).sum();
            let played = net.owned.iter().filter(|g| g.playtime_forever_minutes > 0).count();
            ui.add_space(4.0);
            crate::theme::number_plates(
                ui,
                &[
                    (hours(total), tr!("всего в играх", "total play time")),
                    (net.owned.len().to_string(), tr!("игр на аккаунте", "games on the account")),
                    (played.to_string(), tr!("запускали", "launched")),
                    ((net.owned.len() - played).to_string(), tr!("ни разу не запускали", "never launched")),
                ],
            );
            ui.add_space(14.0);

            // By day - our own record.
            crate::theme::caps_title(ui, tr!("По дням (последние 30)", "By day (last 30)"), None);
            let today = chrono::Local::now().date_naive();
            let days = per_day(&h, today, 30);
            let max = days.iter().map(|d| d.1).max().unwrap_or(0).max(60);
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 130.0), egui::Sense::hover());
            let p = ui.painter();
            p.rect_filled(rect, 3.0, crate::theme::CARD());
            let w = rect.width() / days.len() as f32;
            let mut hover_day = None;
            for (i, (d, m)) in days.iter().enumerate() {
                let x = rect.left() + i as f32 * w;
                let hgt = (rect.height() - 4.0) * (*m as f32 / max as f32);
                let r = egui::Rect::from_min_max(egui::pos2(x + 1.0, rect.bottom() - hgt), egui::pos2(x + w - 1.0, rect.bottom()));
                p.rect_filled(r, 1.0, crate::theme::ACCENT());
                if resp.hover_pos().is_some_and(|pos| pos.x >= x && pos.x < x + w) {
                    hover_day = Some((*d, *m));
                }
            }
            if days.iter().all(|d| d.1 == 0) {
                p.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    tr!("Пока пусто: график наполнится, когда вы поиграете", "Empty for now: the chart fills up as you play"),
                    egui::FontId::proportional(13.0),
                    ui.visuals().weak_text_color(),
                );
            }
            if let Some((d, m)) = hover_day {
                resp.on_hover_text(format!("{}: {}", d.format("%d.%m.%Y"), hours(m)));
            }
            if h.since.is_empty() {
                ui.weak(tr!("История начнет записываться после входа в аккаунт.", "The history starts recording after you log in."));
            } else {
                ui.weak(trf!(
                    "Vaporust записывает историю с {} (Steam хранит только общее время). Учитывается время, которое \
                     Steam засчитал, в том числе при игре на других ПК.", "Vaporust records the history since {} (Steam keeps only the total time). The time Steam counted is included, also when playing on other PCs.",
                    chrono::NaiveDate::parse_from_str(&h.since, "%Y-%m-%d").map_or(h.since.clone(), |d| d.format("%d.%m.%Y").to_string())
                ));
            }
            ui.add_space(10.0);

            // The last two weeks - from Steam.
            crate::theme::caps_title(ui, tr!("Последние две недели (по данным Steam)", "Last two weeks (Steam data)"), None);
            match &net.my_recent {
                None => {
                    crate::spin::spinner(ui);
                }
                Some(Err(e)) => {
                    ui.weak(trf!("Не удалось узнать: {e}", "Could not find out: {e}"));
                }
                Some(Ok(v)) if v.is_empty() => {
                    ui.weak(tr!("За две недели игр не было.", "No games in the last two weeks."));
                }
                Some(Ok(v)) => {
                    let max = v.iter().map(|g| g.two_weeks).max().unwrap_or(1).max(1);
                    for g in v {
                        if crate::theme::game_bar(ui, g.appid, &g.name, &hours(g.two_weeks), g.two_weeks as f32 / max as f32).clicked() {
                            open = Some(g.appid);
                        }
                    }
                }
            }
            ui.add_space(10.0);

            // The most hours of all time.
            crate::theme::caps_title(ui, tr!("Больше всего часов", "Most hours"), None);
            let mut top: Vec<_> = net.owned.iter().filter(|g| g.playtime_forever_minutes > 0).collect();
            top.sort_by_key(|g| std::cmp::Reverse(g.playtime_forever_minutes));
            let max = top.first().map(|g| g.playtime_forever_minutes).unwrap_or(1).max(1);
            for g in top.into_iter().take(20) {
                if crate::theme::game_bar(ui, g.app_id, &g.name, &hours(g.playtime_forever_minutes), g.playtime_forever_minutes as f32 / max as f32).clicked() {
                    open = Some(g.app_id);
                }
            }
            ui.add_space(12.0);
        });
        if let Some(id) = open {
            crate::storewin::UI_REQ.locked().push(crate::storewin::UiReq::Library(id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_deltas() {
        let mut h = History::default();
        assert!(record(&mut h, "2026-11-13", &[(70, 600), (10, 0)]));
        assert!(h.days.is_empty(), "the first time - only remember");
        assert!(!record(&mut h, "2026-11-13", &[(70, 600), (10, 0)]));
        assert!(record(&mut h, "2026-11-13", &[(70, 660), (10, 0), (20, 300)]));
        assert_eq!(h.days["2026-11-13"].get(&70), Some(&60));
        assert_eq!(h.days["2026-11-13"].get(&20), None, "a new game is not counted as played today");
        record(&mut h, "2026-11-14", &[(70, 700), (20, 330)]);
        let today = chrono::NaiveDate::from_ymd_opt(2026, 11, 14).unwrap();
        let d = per_day(&h, today, 3);
        assert_eq!(d.iter().map(|x| x.1).collect::<Vec<_>>(), vec![0, 60, 70]);
    }

    /// QA-04: the old shared file goes to an account only if these are its games.
    #[test]
    fn legacy_file_owner() {
        let mut h = History::default();
        record(&mut h, "2026-11-13", &[(70, 10), (10, 5), (20, 1), (30, 0), (40, 0)]);
        assert!(adopt_legacy(&h, &[(70, 12), (10, 5), (20, 1), (30, 0), (40, 0), (50, 3)]), "all games are ours, time did not decrease");
        assert!(adopt_legacy(&h, &[(70, 10), (10, 5), (20, 1), (30, 0)]), "4 of 5 = 80%");
        assert!(!adopt_legacy(&h, &[(70, 10), (10, 5), (99, 1)]), "another account");
        assert!(!adopt_legacy(&h, &[(70, 3), (10, 5), (20, 1), (30, 0), (40, 0)]), "the file has more time than now - another account's file");
        assert!(!adopt_legacy(&History::default(), &[(70, 1)]), "empty file");
    }
}
