//! What the library filters look at besides the name: the type of a program, player and controller
//! categories, Steam Deck rating, release date and reviews. Asked from the store once per run.

use crate::util::Locked as _;
use std::collections::{BTreeSet, HashMap};

use eframe::egui;

use crate::net::NetState;
use crate::{theme, LauncherApp};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// Type of the store page (0 - game, 6 - program, 11 - soundtrack, 13 - tool...).
    pub kind: u8,
    pub cats: Vec<u16>,
    pub released: u64,
    /// Positive reviews, percent; 0 - no rating yet.
    pub score: u8,
    /// Steam Deck: 1 unsupported, 2 playable, 3 verified.
    pub deck: u8,
}

pub fn parse(v: &serde_json::Value) -> HashMap<u32, Facts> {
    let list = if v["store_items"].is_array() { &v["store_items"] } else { &v["response"]["store_items"] };
    let ids = |v: &serde_json::Value| -> Vec<u16> { v.as_array().into_iter().flatten().filter_map(|x| x.as_u64()).map(|x| x as u16).collect() };
    list.as_array()
        .into_iter()
        .flatten()
        .filter(|x| x["success"] == 1)
        .filter_map(|x| {
            let c = &x["categories"];
            let mut cats = ids(&c["supported_player_categoryids"]);
            cats.extend(ids(&c["feature_categoryids"]));
            cats.extend(ids(&c["controller_categoryids"]));
            let r = &x["release"];
            let released = r["original_release_date"].as_u64().filter(|t| *t > 0).or(r["original_steam_release_date"].as_u64()).or(r["steam_release_date"].as_u64()).unwrap_or(0);
            let vr = &x["platforms"]["vr_support"];
            if vr["vrhmd"] == true && !cats.contains(&53) {
                cats.push(53);
            }
            Some((
                x["appid"].as_u64()? as u32,
                Facts { kind: x["type"].as_u64().unwrap_or(0) as u8, cats, released, score: x["reviews"]["summary_filtered"]["percent_positive"].as_u64().unwrap_or(0) as u8, deck: x["platforms"]["steam_deck_compat_category"].as_u64().unwrap_or(0) as u8 },
            ))
        })
        .collect()
}

/// The store answers about at most this many programs at once.
const PART: usize = 150;

pub async fn load(client: &steam::steam_client::SteamClient, ids: &[u32], cc: &str) -> Result<HashMap<u32, Facts>, String> {
    let mut out = HashMap::new();
    for part in ids.chunks(PART) {
        let q = serde_json::json!({
            "ids": part.iter().map(|i| serde_json::json!({"appid": i})).collect::<Vec<_>>(),
            "context": {"language": "english", "country_code": if cc.is_empty() { "US" } else { cc }},
            "data_request": {"include_release": true, "include_reviews": true, "include_platforms": true}
        });
        out.extend(parse(&crate::webapi::get(client, "IStoreBrowseService/GetItems/v1", &[("input_json", q.to_string())]).await?));
    }
    Ok(out)
}

/// What is chosen in the filter panel. Within a group any choice fits, except the features: a game
/// must have all of them (as in Steam).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Want {
    pub kinds: BTreeSet<u8>,
    /// Some(true) - played, Some(false) - never played.
    pub played: Option<bool>,
    pub cats: BTreeSet<u16>,
    pub deck: BTreeSet<u8>,
}

impl Want {
    pub fn any(&self) -> bool {
        *self != Want::default()
    }

    /// Whether the store data is needed for the choice.
    pub fn needs_facts(&self) -> bool {
        !self.kinds.is_empty() || !self.cats.is_empty() || !self.deck.is_empty()
    }

    /// `f` is None while the data is not loaded, or for a program without a store page.
    pub fn fits(&self, played: bool, f: Option<&Facts>) -> bool {
        if self.played.is_some_and(|p| p != played) {
            return false;
        }
        if !self.needs_facts() {
            return true;
        }
        let Some(f) = f else { return false };
        (self.kinds.is_empty() || self.kinds.contains(&f.kind)) && (self.deck.is_empty() || self.deck.contains(&f.deck)) && self.cats.iter().all(|c| f.cats.contains(c))
    }
}

type Rows = Vec<(u16, &'static str)>;

fn players() -> Rows {
    vec![
        (2, tr!("Для одного игрока", "Single-player")),
        (1, tr!("Для нескольких игроков", "Multi-player")),
        (9, tr!("Кооператив", "Co-op")),
        (38, tr!("Кооператив по сети", "Online Co-op")),
        (49, tr!("Против игроков", "PvP")),
        (24, tr!("Общий экран", "Shared/Split Screen")),
        (27, tr!("Между платформами", "Cross-Platform Multiplayer")),
    ]
}

fn features() -> Rows {
    vec![
        (22, tr!("Достижения", "Steam Achievements")),
        (29, tr!("Карточки", "Trading Cards")),
        (30, tr!("Мастерская", "Workshop")),
        (23, "Steam Cloud"),
        (62, tr!("Семейный доступ", "Family Sharing")),
        (53, tr!("Поддержка VR", "VR Supported")),
        (28, tr!("Контроллер полностью", "Full Controller Support")),
        (18, tr!("Контроллер частично", "Partial Controller Support")),
    ]
}

fn chips<T: Copy + Ord>(ui: &mut egui::Ui, set: &mut BTreeSet<T>, list: &[(T, &'static str)]) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        for (id, name) in list {
            let on = set.contains(id);
            let b = egui::Button::new(egui::RichText::new(*name).size(12.0).color(if on { egui::Color32::WHITE } else { theme::TEXT2 })).fill(if on { theme::ACCENT() } else { theme::BUTTON() }).rounding(2.0);
            if ui.add(b).clicked() && !set.remove(id) {
                set.insert(*id);
            }
        }
    });
    ui.add_space(6.0);
}

impl LauncherApp {
    /// The groups of the filter panel; the data is asked when the panel opens.
    pub(crate) fn want_filters(&mut self, ui: &mut egui::Ui, net: &NetState) {
        self.ask_facts(net);
        let st = net.store.locked();
        let loading = st.facts.is_empty();
        drop(st);
        let w = &mut self.want;
        theme::caps_title(ui, tr!("Тип", "Type"), None);
        chips(ui, &mut w.kinds, &[(0, tr!("Игры", "Games")), (6, tr!("Программы", "Software")), (13, tr!("Инструменты", "Tools")), (11, tr!("Саундтреки", "Soundtracks")), (1, tr!("Демоверсии", "Demos")), (12, tr!("Тестирование", "Playtests"))]);
        theme::caps_title(ui, tr!("Состояние", "Play state"), None);
        let mut played: BTreeSet<bool> = w.played.into_iter().collect();
        let before = played.clone();
        chips(ui, &mut played, &[(true, tr!("Запускались", "Played")), (false, tr!("Ни разу", "Unplayed"))]);
        if played != before {
            w.played = played.iter().find(|p| !before.contains(p)).copied();
        }
        theme::caps_title(ui, tr!("Игроки", "Players"), None);
        chips(ui, &mut w.cats, &players());
        theme::caps_title(ui, tr!("Возможности", "Features"), None);
        chips(ui, &mut w.cats, &features());
        theme::caps_title(ui, "Steam Deck", None);
        chips(ui, &mut w.deck, &[(3, tr!("Проверено", "Verified")), (2, tr!("Играбельно", "Playable"))]);
        if loading && net.account.is_some() {
            crate::spin::spinner(ui);
        }
        if (w.any() || self.genre.is_some() || self.only_installed) && ui.button(tr!("Сбросить фильтры", "Reset filters")).clicked() {
            self.want = Want::default();
            self.genre = None;
            self.only_installed = false;
        }
    }

    /// Asks for what the chosen order of the library goes by, once.
    pub(crate) fn ask_order(&mut self, net: &NetState) {
        use crate::{net::Cmd, settings::Sort};
        let key = match self.settings.sort {
            Sort::Metacritic => "order metacritic",
            Sort::Added => "order added",
            Sort::Achievements => "order achievements",
            Sort::Friends if net.activity.is_none() && !net.activity_busy => "order friends",
            _ => return,
        };
        if net.account.is_none() || net.owned.is_empty() || !net.store.locked().first_ask(key) {
            return;
        }
        match self.settings.sort {
            Sort::Metacritic => drop(self.tx.send(Cmd::Metacritic(self.row_map(net).keys().copied().filter(|id| *id < crate::custom::BASE).collect()))),
            Sort::Added => drop(self.tx.send(Cmd::LibraryDates)),
            Sort::Achievements => self.ask_progress(net),
            _ => self.ask_activity(net),
        }
    }

    /// How far the achievements of the started games are.
    pub(crate) fn ask_progress(&self, net: &NetState) {
        // Only games that were started can have something unlocked.
        let ids: Vec<u32> = net.owned.iter().filter(|g| g.playtime_forever_minutes > 0 && !net.ach_progress.contains_key(&g.app_id)).map(|g| g.app_id).collect();
        for part in ids.chunks(100) {
            let _ = self.tx.send(crate::net::Cmd::AchProgress(part.to_vec()));
        }
    }

    /// Asks the store about all games of the library, once.
    pub(crate) fn ask_facts(&mut self, net: &NetState) {
        if net.account.is_none() || net.owned.is_empty() || !net.store.locked().first_ask("library facts") {
            return;
        }
        let ids: Vec<u32> = self.row_map(net).keys().copied().filter(|id| *id < crate::custom::BASE).collect();
        let _ = self.tx.send(crate::net::Cmd::Store(crate::store::StoreCmd::Facts(ids)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facts_and_filter() {
        let v = serde_json::json!({"response":{"store_items":[
            {"success":1,"appid":550,"type":0,"categories":{"supported_player_categoryids":[2,9],"feature_categoryids":[22]},"reviews":{"summary_filtered":{"percent_positive":97}},"release":{"steam_release_date":1258434000,"original_release_date":0},"platforms":{"steam_deck_compat_category":3}},
            {"success":15,"appid":0}]}});
        let f = parse(&v);
        assert_eq!(f.len(), 1);
        let l4d = &f[&550];
        assert_eq!((l4d.released, l4d.score, l4d.deck), (1258434000, 97, 3));
        let mut w = Want::default();
        assert!(!w.any() && w.fits(false, None));
        w.cats.extend([9, 22]);
        assert!(w.fits(true, Some(l4d)) && !w.fits(true, None));
        w.cats.insert(30);
        assert!(!w.fits(true, Some(l4d)));
        let w = Want { played: Some(false), ..Default::default() };
        assert!(w.fits(false, None) && !w.fits(true, None));
    }
}
