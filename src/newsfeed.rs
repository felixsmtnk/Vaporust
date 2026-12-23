//! "News" tab: news of all own games in one feed (like Steam's news section).
//! Installed games and the most played ones are taken, a few news items each
//! (public Steam news API), sorted by date.

use crate::net::{Cmd, NetState};
use crate::theme::QuietImage;
use crate::LauncherApp;
use eframe::egui;
use crate::theme;
use std::collections::HashSet;

/// A news item in the feed.
#[derive(Clone, Debug, PartialEq)]
pub struct FeedItem {
    pub appid: u32,
    pub game: String,
    pub title: String,
    pub url: String,
    pub date: u64,
    /// Start of the text without formatting.
    pub excerpt: String,
    /// Full text (Steam BBCode).
    pub body: String,
    /// The picture of the event, or the first one in the text.
    pub image: Option<String>,
    /// Steam's number of the event kind (12 - small update, 13 - update, 14 - major update...).
    pub kind: u32,
    pub likes: u32,
    pub comments: u32,
}

impl FeedItem {
    /// The label over the title, as in Steam: "SMALL UPDATE / PATCH NOTES", "NEWS"...
    pub fn kind_name(&self) -> &'static str {
        match self.kind {
            12 => tr!("Небольшое обновление", "Small update / patch notes"),
            13 => tr!("Обновление", "Regular update"),
            14 => tr!("Крупное обновление", "Major update"),
            10 => tr!("Выход игры", "Game release"),
            15 => tr!("Новое дополнение", "DLC release"),
            20 | 21 => tr!("Скидка", "Sale"),
            11 => tr!("Трансляция", "Livestream"),
            34 | 35 => tr!("Событие в игре", "In-game event"),
            _ => tr!("Новости", "News"),
        }
    }
}

/// The picture of an event: the one drawn for it, otherwise the first in the text.
fn event_image(e: &serde_json::Value, body: &str) -> Option<String> {
    let clan = e["clan_steamid"].as_str().and_then(|s| s.parse::<u64>().ok()).map(|n| n & 0xffff_ffff);
    let data: serde_json::Value = e["jsondata"].as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
    let own = ["localized_capsule_image", "localized_title_image"].iter().find_map(|k| {
        let l = data[*k].as_array()?;
        // The interface language first (Steam's number of the language), then English, then any.
        let at = |i: usize| l.get(i).and_then(|x| x.as_str()).filter(|s| !s.is_empty());
        at(crate::lang::steam_number() as usize).or_else(|| at(0)).or_else(|| l.iter().find_map(|x| x.as_str().filter(|s| !s.is_empty())))
    });
    match (own, clan) {
        (Some(f), Some(c)) => Some(format!("https://clan.fastly.steamstatic.com/images/{c}/{f}")),
        _ => crate::store::description_blocks(body).into_iter().find_map(|b| match b {
            crate::store::Block::Image(u) => Some(u),
            _ => None,
        }),
    }
}

/// News of one game (its page in the store and in the library).
pub async fn of_game(appid: u32, name: &str, count: u32) -> Result<Vec<FeedItem>, String> {
    let mut v = events(appid, count).await?;
    for n in &mut v {
        n.appid = appid;
        n.game = name.to_string();
    }
    Ok(v)
}

/// How many games to query (3 news items each).
const MAX_GAMES: usize = 60;

/// Download the feed: game news in parallel (8 requests at a time), by date descending.
pub async fn load(games: Vec<(u32, String)>) -> Result<Vec<FeedItem>, String> {
    let mut set = tokio::task::JoinSet::new();
    let mut out = Vec::new();
    let mut errors = 0;
    let mut queue = games.into_iter();
    loop {
        while set.len() < 8 {
            let Some((appid, name)) = queue.next() else { break };
            set.spawn(async move { (appid, name, events(appid, 3).await) });
        }
        let Some(done) = set.join_next().await else { break };
        match done {
            Ok((appid, game, Ok(items))) => {
                for mut n in items {
                    n.game = game.clone();
                    n.appid = appid;
                    out.push(n);
                }
            }
            _ => errors += 1,
        }
    }
    if out.is_empty() && errors > 0 {
        return Err(tr!("Steam не ответил (нет связи?).", "Steam did not answer (no connection?).").into());
    }
    let mut seen = HashSet::new();
    out.retain(|n| seen.insert((n.appid, n.title.clone())));
    out.sort_by(|a, b| b.date.cmp(&a.date));
    out.truncate(200);
    Ok(out)
}

/// Game announcements from Steam "events" (the same as the game news section in the Steam client):
/// with l=russian Steam returns the Russian version if the developer wrote one, and the full text.
async fn events(appid: u32, count: u32) -> Result<Vec<FeedItem>, String> {
    partner_events(0, appid, count).await
}

/// Announcements of a community group.
pub async fn clan_events(group: u64, name: &str, count: u32) -> Result<Vec<FeedItem>, String> {
    let mut v = partner_events(group & 0xffff_ffff, 0, count).await?;
    for n in &mut v {
        n.game = name.to_string();
    }
    Ok(v)
}

async fn partner_events(clan: u64, appid: u32, count: u32) -> Result<Vec<FeedItem>, String> {
    let url = format!(
        "https://store.steampowered.com/events/ajaxgetpartnereventspageable/?clan_accountid={clan}&appid={appid}&offset=0&count={count}&l={lang}&origin=https:%2F%2Fstore.steampowered.com",
        lang = crate::lang::steam()
    );
    let http = aurelia::core::net::steam_web_client().map_err(|e| format!("{e:#}"))?;
    let r = http.get(url).send().await.map_err(|e| format!("{e:#}"))?;
    let v: serde_json::Value = r.json().await.map_err(|e| format!("{e:#}"))?;
    Ok(v["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let body = e.get("announcement_body")?;
            let raw = body["body"].as_str().unwrap_or("").replace(r"\[", "[").replace(r"\]", "]");
            let gid = body["gid"].as_str().unwrap_or("").to_string();
            Some(FeedItem {
                appid,
                game: String::new(),
                title: body["headline"].as_str().or(e["event_name"].as_str()).unwrap_or("").to_string(),
                url: if appid == 0 {
                    format!("https://steamcommunity.com/gid/{}/announcements/detail/{gid}", e["clan_steamid"].as_str().unwrap_or_default())
                } else {
                    format!("https://store.steampowered.com/news/app/{appid}/view/{gid}")
                },
                date: body["posttime"].as_u64().unwrap_or(0),
                excerpt: excerpt(&raw),
                image: event_image(e, &raw),
                kind: e["event_type"].as_u64().unwrap_or(0) as u32,
                likes: e["votes_up"].as_u64().unwrap_or(0) as u32,
                comments: e["comment_count"].as_u64().unwrap_or(0) as u32,
                body: raw,
            })
        })
        .collect())
}


/// The first ~300 characters of the news text without markup.
fn excerpt(contents: &str) -> String {
    // In Steam news text square brackets may be escaped with a backslash.
    let raw = contents.replace("\\[", "[").replace("\\]", "]");
    let text = crate::store::plain_text(&raw).replace('\\', "");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > 300 {
        format!("{}...", text.chars().take(300).collect::<String>())
    } else {
        text
    }
}

/// Tab state.
#[derive(Default)]
pub struct NewsUi {
    /// What the feed was asked for: own games known, the language. Asked again when it changes.
    asked: Option<(bool, &'static str)>,
    /// Filter by game (None - all).
    pub game: Option<u32>,
    pub only_installed: bool,
    /// The news item being read (part of the back / forward history, see nav::Place).
    pub reader: Option<std::sync::Arc<FeedItem>>,
}

impl LauncherApp {
    /// Which games to query: installed ones, then the most played.
    fn news_games(&self, net: &NetState) -> Vec<(u32, String)> {
        let mut v: Vec<(u32, String)> = self.games.iter().map(|g| (g.appid, g.name.clone())).collect();
        let mut owned: Vec<_> = net.owned.iter().collect();
        owned.sort_by_key(|g| std::cmp::Reverse(g.playtime_forever_minutes));
        for g in owned {
            if v.len() >= MAX_GAMES {
                break;
            }
            if !v.iter().any(|(a, _)| *a == g.app_id) {
                v.push((g.app_id, g.name.clone()));
            }
        }
        v.retain(|(a, _)| *a != 228980); // Steam service libraries
        v.truncate(MAX_GAMES);
        v
    }

    fn ask_news(&mut self, net: &NetState) {
        let want = Some((!net.owned.is_empty(), crate::lang::steam()));
        if self.news_ui.asked != want && (!net.owned.is_empty() || !self.games.is_empty()) {
            self.news_ui.asked = want;
            let _ = self.tx.send(Cmd::NewsFeed(self.news_games(net)));
        }
    }

    pub(crate) fn news_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        if let Some(n) = self.news_ui.reader.clone() {
            self.news_reader(ui, &n);
            return;
        }
        self.ask_news(net);
        let installed: HashSet<u32> = self.games.iter().map(|g| g.appid).collect();
        let mut open_game = None;
        crate::theme::page_head(ui, None, tr!("Новости", "News"), |ui| {
            if crate::theme::text_link(ui, tr!("Обновить", "Refresh")).clicked() {
                let _ = self.tx.send(Cmd::NewsFeed(self.news_games(net)));
            }
            if net.news_busy {
                crate::spin::spinner(ui);
            }
        });
        let items = match &net.news_feed {
            None => {
                ui.weak(tr!("Загружаю новости...", "Loading news..."));
                return;
            }
            Some(Err(e)) => {
                ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
                return;
            }
            Some(Ok(v)) => v,
        };
        // Filters: game, installed only.
        let mut games: Vec<(u32, String)> = Vec::new();
        for n in items {
            if !games.iter().any(|(a, _)| *a == n.appid) {
                games.push((n.appid, n.game.clone()));
            }
        }
        games.sort_by_key(|g| g.1.to_lowercase());
        let st = &mut self.news_ui;
        ui.horizontal(|ui| {
            let current = st
                .game
                .and_then(|id| games.iter().find(|g| g.0 == id))
                .map(|g| g.1.clone())
                .unwrap_or_else(|| tr!("Все игры", "All games").into());
            egui::ComboBox::from_id_salt("news_game").selected_text(current).height(360.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut st.game, None, tr!("Все игры", "All games"));
                for (id, name) in &games {
                    ui.selectable_value(&mut st.game, Some(*id), name);
                }
            });
            crate::theme::switch(ui, true, &mut st.only_installed, tr!("Только установленные", "Installed only"));
        });
        let mut open: Option<FeedItem> = None;
        let shown: Vec<&FeedItem> = items
            .iter()
            .filter(|n| st.game.is_none_or(|g| g == n.appid))
            .filter(|n| !st.only_installed || installed.contains(&n.appid))
            .collect();
        if shown.is_empty() {
            theme::empty(ui, theme::icon_news, tr!("Новостей нет", "No news"), tr!("Попробуйте другую игру или снимите фильтр.", "Try another game or remove the filter."));
        }
        ui.add_space(6.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 1000.0, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                let mut day = String::new();
                for n in shown {
                    let d = crate::socialwin::fmt_date(n.date);
                    if d != day {
                        ui.add_space(4.0);
                        theme::caps_title(ui, &d, None);
                        day = d;
                    }
                    match news_card(ui, n, true, false) {
                        CardClick::Read => open = Some(n.clone()),
                        CardClick::Game => open_game = Some(n.appid),
                        CardClick::None => {}
                    }
                }
                ui.add_space(12.0);
            });
        });
        if open.is_some() {
            self.news_ui.reader = open.map(std::sync::Arc::new);
        }
        if let Some(a) = open_game {
            self.lib_page = Some(a);
            self.view = crate::View::Library;
        }
    }

    /// Read one news item inside the program (from the news page, a store page or the library).
    pub(crate) fn open_news_item(&mut self, item: FeedItem) {
        self.close_extras(crate::View::News);
        self.view = crate::View::News;
        self.news_ui.reader = Some(std::sync::Arc::new(item));
    }

    /// The open news item in full: the picture, the date and the kind, the text with its pictures.
    fn news_reader(&mut self, ui: &mut egui::Ui, n: &FeedItem) {
        let mut back = false;
        egui::ScrollArea::vertical().id_salt(("news_item", n.appid, n.date)).auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 860.0, |ui| {
                back = theme::page_head(ui, Some(tr!("Назад", "Back")), &n.game, |_| {});
                egui::Frame::none().fill(theme::CARD()).rounding(4.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if let Some(u) = &n.image {
                        let w = ui.available_width();
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(w, (w * 0.42).min(340.0)), egui::Sense::click());
                        cover_image(ui, r, u);
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            crate::viewer::open_one(ui.ctx(), u.clone(), n.title.clone());
                        }
                    }
                    egui::Frame::none().inner_margin(egui::Margin::same(18.0)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(n.kind_name().to_uppercase()).size(11.5).color(theme::LIGHT_BLUE));
                            ui.label(egui::RichText::new(crate::socialwin::fmt_date(n.date)).size(12.0).color(theme::WEAK));
                        });
                        ui.add_space(2.0);
                        let title = crate::richtext::fix(ui, &n.title);
                        ui.add(egui::Label::new(egui::RichText::new(title).font(theme::semibold(22.0)).color(egui::Color32::WHITE)).wrap());
                        ui.add_space(10.0);
                        crate::richtext::show_blocks(ui, &crate::store::description_blocks(&n.body));
                        counters(ui, n);
                    });
                });
                ui.add_space(16.0);
            });
        });
        if back || theme::esc(ui.ctx()) {
            self.step_back();
        }
    }
}

/// What was clicked on a news card.
#[derive(PartialEq)]
pub enum CardClick {
    None,
    Read,
    Game,
}

/// A picture that fills the whole rectangle (its edges are cut), as covers in Steam.
pub fn cover_image(ui: &egui::Ui, r: egui::Rect, url: &str) {
    ui.painter().rect_filled(r, 2.0, egui::Color32::from_black_alpha(70));
    let img = egui::Image::new(crate::imgload::still(&crate::richtext::ugc_small(url, 800)));
    let Some(s) = img.load_for_size(ui.ctx(), r.size()).ok().and_then(|p| p.size()).filter(|s| s.x > 0.0 && s.y > 0.0) else { return };
    let k = (r.width() / s.x).max(r.height() / s.y);
    let part = egui::vec2(r.width() / (s.x * k), r.height() / (s.y * k));
    let uv = egui::Rect::from_center_size(egui::pos2(0.5, 0.5), part);
    img.uv(uv).rounding(2.0).paint_quiet(ui, r);
}

fn counters(ui: &mut egui::Ui, n: &FeedItem) {
    if n.likes + n.comments == 0 {
        return;
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let num = |ui: &mut egui::Ui, icon: theme::Icon, v: u32| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(13.0, 13.0), egui::Sense::hover());
            icon(ui.painter(), r, theme::WEAK);
            ui.label(egui::RichText::new(crate::store::group_digits(v.into())).size(12.0).color(theme::WEAK));
            ui.add_space(8.0);
        };
        num(ui, theme::icon_heart, n.likes);
        num(ui, theme::icon_chat, n.comments);
    });
}

/// A news card, as in Steam: the kind, the title, the start of the text, the picture on the right.
/// `with_date` - the date beside the kind (off where days have their own headers).
pub fn news_card(ui: &mut egui::Ui, n: &FeedItem, with_game: bool, with_date: bool) -> CardClick {
    let mut out = CardClick::None;
    let w = ui.available_width();
    let pic_w = if w >= 520.0 { (w * 0.34).min(320.0) } else { 0.0 };
    let h = 150.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return out;
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.painter().rect_filled(rect, 3.0, if resp.hovered() { theme::BUTTON() } else { theme::CARD() });
    if resp.clicked() {
        out = CardClick::Read;
    }
    if pic_w > 0.0 {
        let pr = egui::Rect::from_min_max(egui::pos2(rect.right() - pic_w, rect.top()), rect.max);
        match &n.image {
            Some(u) => cover_image(ui, pr, u),
            None => theme::game_pic(ui, pr, &format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{}/header.jpg", n.appid), &n.game),
        }
    }
    let inner = egui::Rect::from_min_max(rect.min + egui::vec2(14.0, 11.0), egui::pos2(rect.right() - pic_w - 14.0, rect.bottom() - 9.0));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
    let ui = &mut ui;
    ui.set_clip_rect(inner.expand(3.0).intersect(ui.clip_rect()));
    ui.spacing_mut().item_spacing.y = 4.0;
    if with_game {
        ui.horizontal(|ui| {
            let (r, icon) = ui.allocate_exact_size(egui::vec2(62.0, 23.0), egui::Sense::click());
            theme::game_pic(ui, r, &format!("https://cdn.akamai.steamstatic.com/steam/apps/{}/capsule_184x69.jpg", n.appid), "");
            let name = ui.add(
                egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &n.game)).font(theme::semibold(13.0)).color(theme::TEXT)).truncate().sense(egui::Sense::click()),
            );
            if icon.clicked() || name.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Страница игры в библиотеке", "Game page in the library")).clicked() {
                out = CardClick::Game;
            }
        });
    }
    let kind = if !with_date { n.kind_name().to_uppercase() } else { format!("{}   {}", n.kind_name().to_uppercase(), crate::socialwin::fmt_date(n.date)) };
    ui.label(egui::RichText::new(kind).size(11.0).color(theme::LIGHT_BLUE));
    let title = crate::richtext::fix(ui, &n.title);
    ui.add(egui::Label::new(egui::RichText::new(title).font(theme::semibold(16.0)).color(egui::Color32::WHITE)).truncate());
    let left = inner.bottom() - ui.cursor().top() - if n.likes + n.comments > 0 { 18.0 } else { 0.0 };
    let rows = (left / 17.0).floor().max(1.0) as usize;
    let mut job = egui::text::LayoutJob::simple(crate::richtext::fix(ui, &n.excerpt), egui::FontId::proportional(12.5), theme::WEAK, inner.width());
    job.wrap.max_rows = rows;
    ui.label(job);
    counters(ui, n);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore]
    fn feed_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let v = super::load(vec![(70, "Half-Life".into()), (550, "L4D2".into()), (730, "CS2".into())]).await.unwrap();
            println!("news: {}", v.len());
            for n in v.iter().take(3) {
                println!("{} | {} | {}", n.game, n.title, n.excerpt.chars().take(60).collect::<String>());
            }
            assert!(v.len() >= 3);
            assert!(v.windows(2).all(|w| w[0].date >= w[1].date));
        });
    }
}

impl LauncherApp {
    /// The news of the "What's new" shelf of the library home (empty - no shelf).
    pub(crate) fn whats_new_items(&mut self, net: &NetState) -> Vec<FeedItem> {
        if !self.settings.whats_new || crate::lite::on() {
            return Vec::new();
        }
        self.ask_news(net);
        match &net.news_feed {
            Some(Ok(v)) => v.iter().take(16).cloned().collect(),
            _ => Vec::new(),
        }
    }

    pub(crate) fn whats_new_act(&mut self, act: WhatsNew) {
        match act {
            WhatsNew::Hide => self.settings.whats_new = false,
            WhatsNew::All => {
                self.close_extras(crate::View::News);
                self.view = crate::View::News;
            }
            WhatsNew::Open(n) => self.open_news_item(n),
        }
    }
}

/// What was clicked on the "What's new" shelf.
pub enum WhatsNew {
    Hide,
    All,
    Open(FeedItem),
}

const NEW_GAP: f32 = 12.0;

/// Cards in a line, the card width and the height of the whole shelf for this width.
fn new_size(width: f32) -> (usize, f32, f32) {
    let fit = (((width + NEW_GAP) / (210.0 + NEW_GAP)).floor() as usize).max(1);
    let w = ((width + NEW_GAP) / fit as f32 - NEW_GAP).max(120.0);
    (fit, w, 26.0 + (w * 0.46).min(170.0) + 58.0 + 12.0)
}

pub fn whats_new_height(width: f32) -> f32 {
    new_size(width).2
}

/// "What's new" on the library home, as in Steam: picture cards with arrows to turn the pages.
pub fn whats_new(ui: &mut egui::Ui, items: &[FeedItem], width: f32) -> Option<WhatsNew> {
    let mut out = None;
    let (fit, w, _) = new_size(width);
    let pages = items.len().div_ceil(fit).max(1);
    let key = egui::Id::new("whats_new_page");
    let mut page: usize = ui.data(|d| d.get_temp(key)).unwrap_or(0).min(pages - 1);
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.allocate_ui_with_layout(egui::vec2(width, 26.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        theme::caps_title(ui, tr!("Что нового", "What's New"), None);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::bare_icon(ui, theme::icon_forward, 20.0, page + 1 < pages, false).clicked() {
                page += 1;
            }
            if theme::bare_icon(ui, theme::icon_back, 20.0, page > 0, false).clicked() {
                page = page.saturating_sub(1);
            }
            ui.menu_button("...", |ui| {
                theme::menu_style(ui);
                if ui.button(tr!("Все новости", "All news")).clicked() {
                    out = Some(WhatsNew::All);
                    ui.close_menu();
                }
                if ui.button(tr!("Скрыть эту полку", "Hide this shelf")).on_hover_text(tr!("Вернуть - Настройки, раздел «Библиотека»", "Bring it back - Settings, \"Library\" section")).clicked() {
                    out = Some(WhatsNew::Hide);
                    ui.close_menu();
                }
            });
        });
    });
    ui.data_mut(|d| d.insert_temp(key, page));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = NEW_GAP;
        for it in items.iter().skip(page * fit).take(fit) {
            let ph = (w * 0.46).min(170.0);
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, ph + 58.0), egui::Sense::click());
            ui.painter().rect_filled(rect, 3.0, if resp.hovered() { theme::BUTTON() } else { theme::CARD() });
            let img = egui::Rect::from_min_size(rect.min, egui::vec2(w, ph));
            match &it.image {
                Some(u) => cover_image(ui, img, u),
                None => cover_image(ui, img, &format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{}/header.jpg", it.appid)),
            }
            let text = egui::Rect::from_min_max(egui::pos2(rect.left() + 8.0, img.bottom() + 5.0), rect.max - egui::vec2(8.0, 2.0));
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(text).layout(egui::Layout::top_down(egui::Align::Min)));
            c.spacing_mut().item_spacing.y = 2.0;
            c.add(egui::Label::new(egui::RichText::new(it.kind_name().to_uppercase()).size(10.0).color(theme::LIGHT_BLUE)).truncate());
            c.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &it.title)).font(theme::semibold(12.5)).color(egui::Color32::WHITE)).truncate());
            c.add(egui::Label::new(egui::RichText::new(format!("{} · {}", crate::richtext::fix(ui, &it.game), crate::socialwin::fmt_date(it.date))).size(11.0).color(theme::WEAK)).truncate());
            if resp.on_hover_text(&it.title).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                out = Some(WhatsNew::Open(it.clone()));
            }
        }
    });
    out
}
