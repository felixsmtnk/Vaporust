//! "Badges and cards": Steam level, the badges of a person (own or a friend's) with their card sets:
//! which cards are there, how many will still drop, sets that can be crafted into a badge.
//! Level - Web API IPlayerService/GetBadges, cards - the community badges page.

use crate::net::{Cmd, NetState};
use crate::theme::QuietImage;
use crate::{theme, webapi, LauncherApp};
use steam::steam_client::SteamClient;
use eframe::egui::{self, Color32};

/// A row of the badges page: a badge that is there or the set for the next one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Badge {
    /// 0 - not a game badge (years of service, sales...).
    pub appid: u32,
    /// Number of a badge that is not of a game.
    pub badge: u32,
    /// The game or the name of the badge.
    pub name: String,
    pub foil: bool,
    /// The badge that is there: picture, name, "2nd level, 200 XP", "Unlocked 7 Dec".
    pub icon: String,
    pub title: String,
    pub info: String,
    pub unlocked: String,
    /// The badge the set gives, when there is none yet: "Name", "100 XP".
    pub next: String,
    pub next_info: String,
    /// Card pictures and whether the card is there.
    pub cards: Vec<(String, bool)>,
    pub owned: u32,
    pub total: u32,
    /// How many cards will still drop for the game.
    pub drops: u32,
    /// The set is complete - a badge can be crafted.
    pub ready: bool,
    /// "8.8 hrs on record".
    pub hours: String,
}

#[derive(Clone, Debug, Default)]
pub struct Badges {
    pub level: u32,
    pub xp: u32,
    /// XP at which the current level started, and how much is needed for the next one.
    pub xp_level_start: u32,
    pub xp_to_next: u32,
    pub list: Vec<Badge>,
}

use crate::util::between;

fn clean(s: &str) -> String {
    crate::store::plain_text(&s.replace("&nbsp;", " ")).replace('\u{a0}', " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn numbers(s: &str) -> Vec<u32> {
    s.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect()
}

/// The picture of an `<img>`: the page loads it later from another attribute.
fn picture(h: &str) -> String {
    let tag = h.split_once("<img").map_or("", |x| x.1.split('>').next().unwrap_or(""));
    between(tag, "data-delayed-image=\"", "\"").or_else(|| between(tag, "src=\"", "\"")).map(crate::util::html_unescape).filter(|u| u.starts_with("https://")).unwrap_or_default()
}

/// Parse the badges page (any language: only numbers are read from the phrases).
pub fn parse_badges_page(html: &str) -> Vec<Badge> {
    html.split("class=\"badge_row_overlay\" href=\"")
        .skip(1)
        // A badge row ends where the next one begins.
        .filter_map(|row| badge_of(row.split('"').next()?, row.split("badge_row is_link").next().unwrap_or(row)))
        .collect()
}

/// A badge from its row; `href` - the address of its page.
fn badge_of(href: &str, row: &str) -> Option<Badge> {
    let appid = href.split("/gamecards/").nth(1).and_then(|id| id.split(['/', '?']).next()?.parse().ok()).unwrap_or(0);
    if appid == 0 && !href.contains("/badges/") {
        return None;
    }
    let badge = href.split("/badges/").nth(1).and_then(|id| id.split(['/', '?']).next()?.parse().ok()).unwrap_or(0);
    let mut b = Badge {
        appid,
        badge,
        name: between(row, "<div class=\"badge_title\">", "<").map(clean).unwrap_or_default(),
        foil: href.contains("border=1"),
        drops: between(row, "progress_info_bold\">", "<").and_then(|t| numbers(t).first().copied()).unwrap_or(0),
        hours: between(row, "badge_title_stats_playtime\">", "</div>").map(clean).unwrap_or_default(),
        ready: row.contains("badge_craft_button"),
        ..Default::default()
    };
    if let Some([owned, total, ..]) = between(row, "class=\"badge_progress_info\">", "<").map(numbers).as_deref() {
        (b.owned, b.total) = (*owned, *total);
    }
    if let Some(i) = row.split_once("class=\"badge_info\"").map(|x| x.1) {
        b.icon = picture(i);
        if let Some((title, rest)) = i.split_once("badge_info_title\">").and_then(|x| x.1.split_once("</div>")) {
            b.title = clean(title);
            b.info = between(rest, "<div>", "</div>").map(clean).unwrap_or_default();
        }
        b.unlocked = between(i, "badge_info_unlocked\">", "</div>").map(clean).unwrap_or_default();
    }
    let mut next = row.split("badge_empty_name\">").skip(1).filter_map(|t| t.split("</div>").next()).map(clean);
    b.next = next.next().unwrap_or_default();
    b.next_info = next.next().unwrap_or_default();
    b.cards = row
        .split("class=\"badge_progress_card ")
        .skip(1)
        .map(|c| (picture(c), !c.split('"').next().unwrap_or("").contains("unowned")))
        .filter(|c| !c.0.is_empty())
        .collect();
    Some(b)
}

/// Level, XP and all badges of a person (badge pages one by one while there is a next one).
pub async fn load(client: &SteamClient, id: u64) -> Result<Badges, String> {
    let v = webapi::get(client, "IPlayerService/GetBadges/v1", &[("steamid", id.to_string())]).await?;
    let num = |k: &str| v.get(k).and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    let mut b = Badges {
        level: num("player_level"),
        xp: num("player_xp"),
        xp_level_start: num("player_xp_needed_current_level"),
        xp_to_next: num("player_xp_needed_to_level_up"),
        list: Vec::new(),
    };
    let web = webapi::web_session(client).await?;
    for page in 1..=10 {
        let url = format!("https://steamcommunity.com/profiles/{id}/badges/?l={}&p={page}", crate::lang::steam());
        let html = web.get_text(&url).await.map_err(|e| format!("{e:#}"))?;
        b.list.extend(parse_badges_page(&html));
        if !html.contains(&format!("?p={}", page + 1)) {
            break;
        }
    }
    Ok(b)
}

/// Craft a badge from a complete set (spends the set's cards).
pub async fn craft(client: &SteamClient, me: u64, appid: u32, foil: bool) -> Result<(), String> {
    let web = webapi::web_session(client).await?;
    let fields = [
        ("appid", appid.to_string()),
        ("series", "1".to_string()),
        ("border_color", if foil { "1" } else { "0" }.to_string()),
        ("sessionid", web.sessionid().to_string()),
    ];
    let (status, body) = web
        .post_form_text(
            &format!("https://steamcommunity.com/profiles/{me}/ajaxcraftbadge/"),
            &fields,
            &format!("https://steamcommunity.com/profiles/{me}/gamecards/{appid}/"),
        )
        .await
        .map_err(|e| format!("{e:#}"))?;
    let ok = status == 200
        && serde_json::from_str::<serde_json::Value>(&body).ok().and_then(|v| v.get("success")?.as_i64()) == Some(1);
    if ok {
        Ok(())
    } else {
        Err(trf!("Steam не создал значок (код {status}).", "Steam did not create the badge (code {status})."))
    }
}

/// A card of a game: its picture, name, "2 of 7, Series 1" and how many the person has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub image: String,
    pub name: String,
    pub series: String,
    pub have: u32,
    /// Friends who have it: SteamID, name, avatar.
    pub friends: Vec<(u64, String, String)>,
}

/// The page of a game's cards.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameCards {
    pub badge: Badge,
    pub cards: Vec<Card>,
}

pub fn parse_game_cards(html: &str) -> GameCards {
    let mut out = GameCards { badge: badge_of("/badges/0", html.split("badge_card_set_card").next().unwrap_or(html)).unwrap_or_default(), ..Default::default() };
    if out.badge.name.is_empty() {
        out.badge.name = between(html, "<div class=\"badge_title\">", "<").map(clean).unwrap_or_default();
    }
    let (set, left) = html.split_once("badge_card_to_collect_header").unwrap_or((html, ""));
    for c in set.split("class=\"badge_card_set_card ").skip(1) {
        let title = c.split_once("badge_card_set_title").map_or("", |t| t.1);
        let title_end = title.split("<div style=\"clear").next().unwrap_or("");
        let count = between(title_end, "badge_card_set_text_qty\">", "<").map(numbers).and_then(|n| n.first().copied());
        let name = title_end.split_once('>').map_or("", |t| t.1);
        let name = name.rsplit_once("</div>").map_or(name, |n| n.1);
        out.cards.push(Card {
            image: between(c, "class=\"gamecard\" src=\"", "\"").map(crate::util::html_unescape).unwrap_or_default(),
            name: clean(name),
            series: c.rsplit_once("badge_card_set_text ellipsis\">").and_then(|t| t.1.split("</div>").next()).map(clean).unwrap_or_default(),
            have: count.unwrap_or(u32::from(!c.starts_with("unowned"))),
            friends: Vec::new(),
        });
    }
    // "N friends have this card" under each one that is missing.
    for c in left.split("class=\"badge_card_to_collect_info\"").skip(1) {
        let name = c.split_once("badge_card_set_title").and_then(|t| between(t.1, ">", "</div>")).map(clean).unwrap_or_default();
        let friends: Vec<(u64, String, String)> = c
            .split("class=\"badge_friendwithgamecard\"")
            .skip(1)
            .filter_map(|f| {
                let account: u64 = between(f, "data-miniprofile=\"", "\"")?.parse().ok()?;
                let name = f.split_once("class=\"persona").and_then(|t| between(t.1, ">", "</a>")).map(clean)?;
                Some((account + 76561197960265728, name, between(f, "<img src=\"", "\"").unwrap_or("").to_string()))
            })
            .collect();
        if let Some(card) = out.cards.iter_mut().find(|x| x.name == name && x.have == 0) {
            card.friends = friends;
        }
    }
    out
}

pub async fn load_cards(client: &SteamClient, id: u64, app: u32, foil: bool) -> Result<GameCards, String> {
    let web = webapi::web_session(client).await?;
    let border = if foil { "border=1&" } else { "" };
    let html = web.get_text(&format!("https://steamcommunity.com/profiles/{id}/gamecards/{app}/?{border}l={}", crate::lang::steam())).await.map_err(|e| format!("{e:#}"))?;
    let g = parse_game_cards(&html);
    if g.cards.is_empty() {
        return Err(tr!("У этой игры нет карточек, или страница скрыта.", "This game has no cards, or the page is hidden.").into());
    }
    Ok(g)
}

/// Tab state.
#[derive(Default)]
pub struct BadgesUi {
    pub open: bool,
    pub asked: bool,
    /// Set for which badge crafting is being confirmed.
    pub confirm: Option<(u32, bool)>,
    /// The order: 0 - in progress, 1 - completed, 2 - by name, 3 - rarity (the higher badges first).
    pub sort: u8,
    /// The open page of a game's cards: whose, game, foil.
    pub cards: Option<(u64, u32, bool)>,
}

pub enum Act {
    Craft(u32, bool),
    Game(u32),
    Play(u32),
    Cards(u32, bool),
    /// "Booster Pack Creator" of the inventory.
    Boosters,
}

fn dashed(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    p.extend(egui::Shape::dashed_line(&pts, egui::Stroke::new(1.0_f32, c), 5.0, 4.0));
}

/// The dark bar with the level, the XP and the way to the next level.
pub fn level_block(ui: &mut egui::Ui, b: &Badges) {
    egui::Frame::none().fill(Color32::from_black_alpha(90)).inner_margin(egui::Margin::symmetric(14.0, 12.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(tr!("Уровень", "Level")).size(20.0).color(Color32::WHITE));
            crate::levels::badge(ui, b.level, 38.0);
            ui.add_space(10.0);
            ui.label(egui::RichText::new(trf!("Опыт {}", "XP {}", crate::store::group_digits(b.xp as u64))).size(14.0).color(theme::TEXT2));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.vertical(|ui| {
                    ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                        let w = ui.available_width().min(260.0);
                        ui.label(egui::RichText::new(trf!("{} ед. опыта до уровня {}", "{} XP to reach Level {}", b.xp_to_next, b.level + 1)).size(12.5).color(theme::TEXT2));
                        let span = (b.xp + b.xp_to_next).saturating_sub(b.xp_level_start).max(1);
                        let frac = (b.xp.saturating_sub(b.xp_level_start) as f32 / span as f32).clamp(0.0, 1.0);
                        let (r, _) = ui.allocate_exact_size(egui::vec2(w, 10.0), egui::Sense::hover());
                        ui.painter().rect_filled(r, 2.0, Color32::from_black_alpha(140));
                        ui.painter().rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(w * frac, 10.0)), 2.0, theme::ACCENT());
                    });
                });
            });
        });
    });
}

/// The outlined box: the badge that is there, or the dashed circle of the next one.
fn badge_box(ui: &mut egui::Ui, b: &Badge, w: f32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, 96.0), egui::Sense::hover());
    ui.painter().rect(r, 2.0, Color32::from_black_alpha(50), egui::Stroke::new(1.0_f32, Color32::from_white_alpha(24)));
    let ir = egui::Rect::from_min_size(r.min + egui::vec2(10.0, 8.0), egui::vec2(80.0, 80.0));
    if b.icon.is_empty() {
        let n = 40;
        let at = |i: i32| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            ir.center() + egui::vec2(a.cos(), a.sin()) * 34.0
        };
        for i in (0..n).step_by(2) {
            ui.painter().line_segment([at(i), at(i + 1)], egui::Stroke::new(1.5_f32, theme::DIM));
        }
    } else {
        egui::Image::new(b.icon.as_str()).paint_quiet(ui, ir);
    }
    let (title, info) = if b.icon.is_empty() { (&b.next, &b.next_info) } else { (&b.title, &b.info) };
    let color = if b.icon.is_empty() { theme::TEXT2 } else { Color32::WHITE };
    let tw = r.right() - ir.right() - 18.0;
    let mut j = egui::text::LayoutJob::single_section(crate::richtext::fix(ui, title), egui::TextFormat::simple(theme::semibold(13.5), color));
    j.wrap.max_width = tw;
    j.wrap.max_rows = 2;
    let g = ui.painter().layout_job(j);
    let mut y = r.top() + 16.0;
    ui.painter().galley(egui::pos2(ir.right() + 10.0, y), g.clone(), color);
    y += g.size().y + 3.0;
    for (t, c) in [(info, theme::WEAK), (&b.unlocked, theme::DIM)] {
        if !t.is_empty() {
            let g = theme::fit_line(ui, t, egui::FontId::proportional(12.0), c, tw);
            ui.painter().galley(egui::pos2(ir.right() + 10.0, y), g, c);
            y += 17.0;
        }
    }
}

/// A badge as on Steam: the title line with hours and drops, the outlined box, the cards of the set
/// and how many are collected. A click opens the page of the cards.
pub fn badge_row(ui: &mut egui::Ui, b: &Badge, own: bool, confirm: &mut Option<(u32, bool)>, act: &mut Option<Act>) {
    let w = ui.available_width();
    let back = ui.painter().add(egui::Shape::Noop);
    let start = ui.cursor().min;
    // The whole block is a button; the place is known from the last frame, buttons inside come after it.
    let id = ui.id().with("badge");
    let last: Option<egui::Rect> = ui.data(|d| d.get_temp(id));
    let hit = last.map(|r| ui.interact(r, id, egui::Sense::click()));
    let over = hit.as_ref().is_some_and(|h| h.contains_pointer());
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        ui.allocate_ui_with_layout(egui::vec2(w - 28.0, 34.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if own && b.drops > 0 && b.appid != 0 {
                let play = egui::Button::new(egui::RichText::new(tr!("ИГРАТЬ", "PLAY")).font(theme::semibold(12.0)).color(Color32::WHITE)).fill(theme::PLAY);
                if ui.add(play).on_hover_text(tr!("Карточки выпадают, пока игра запущена через Steam", "Cards drop while the game runs through Steam")).clicked() {
                    *act = Some(Act::Play(b.appid));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut line: Vec<String> = Vec::new();
                if !b.hours.is_empty() {
                    line.push(b.hours.clone());
                }
                if b.drops > 0 {
                    line.push(trf!("выпадет карточек: {}", "card drops remaining: {}", b.drops));
                } else if own && b.appid != 0 && !b.cards.is_empty() {
                    line.push(tr!("карточки больше не выпадут", "no card drops remaining").into());
                }
                let l = ui.add(egui::Label::new(egui::RichText::new(line.join("  ·  ")).size(12.0).color(if b.drops > 0 { theme::LINK } else { theme::WEAK })));
                if own && !b.cards.is_empty() {
                    l.on_hover_text(tr!("Карточки выпадают за время в игре, запущенной через Steam (обычное «Играть»). Остальные можно купить на площадке или обменять с друзьями.", "Cards drop for the time in a game launched through Steam (the normal \"Play\"). Get the others on the Market or from friends."));
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let name = crate::richtext::fix(ui, &b.name);
                    ui.add(egui::Label::new(egui::RichText::new(name).size(16.0).color(if over { Color32::WHITE } else { theme::TEXT })).truncate());
                    if b.foil {
                        theme::plate(ui, tr!("металлическая", "foil"));
                    }
                });
            });
        });
    });
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, 1.0), egui::Sense::hover());
    ui.painter().rect_filled(r.shrink2(egui::vec2(14.0, 0.0)), 0.0, Color32::from_white_alpha(20));
    ui.add_space(10.0);
    let narrow = w < 560.0;
    let box_w = if b.cards.is_empty() { (w - 28.0).min(360.0) } else if narrow { w - 28.0 } else { (w * 0.34).clamp(210.0, 300.0) };
    let cards = |ui: &mut egui::Ui, room: f32, confirm: &mut Option<(u32, bool)>, act: &mut Option<Act>| {
        ui.vertical(|ui| {
            ui.set_width(room);
            let n = b.cards.len().min(((room + 8.0) / 71.0).max(1.0) as usize).min(7);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (url, owned) in b.cards.iter().take(n) {
                    let (cr, _) = ui.allocate_exact_size(egui::vec2(63.0, 74.0), egui::Sense::hover());
                    card_picture(ui, cr, url, *owned);
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.set_height(22.0);
                ui.label(egui::RichText::new(trf!("Собрано карточек: {} из {}", "{} of {} cards collected", b.owned, b.total.max(b.cards.len() as u32))).size(12.5).color(theme::TEXT2));
                if own && b.ready {
                    craft_buttons(ui, b, confirm, act);
                }
            });
        });
    };
    ui.horizontal_top(|ui| {
        ui.add_space(14.0);
        badge_box(ui, b, box_w);
        if !b.cards.is_empty() && !narrow {
            ui.add_space(8.0);
            cards(ui, w - box_w - 60.0, confirm, act);
        }
    });
    if !b.cards.is_empty() && narrow {
        ui.add_space(8.0);
        ui.horizontal_top(|ui| {
            ui.add_space(14.0);
            cards(ui, w - 28.0, confirm, act);
        });
    }
    if own && b.ready && b.cards.is_empty() {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            craft_buttons(ui, b, confirm, act);
        });
    }
    ui.add_space(12.0);
    let r = egui::Rect::from_min_max(start, egui::pos2(start.x + w, ui.cursor().min.y));
    ui.painter().set(back, egui::Shape::rect_filled(r, 2.0, if over { Color32::from_black_alpha(100) } else { Color32::from_black_alpha(70) }));
    ui.data_mut(|d| d.insert_temp(id, r));
    if let Some(h) = hit {
        if b.appid != 0 && h.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *act = Some(if b.total > 0 || !b.cards.is_empty() { Act::Cards(b.appid, b.foil) } else { Act::Game(b.appid) });
        }
    }
    ui.add_space(10.0);
}

/// A card: its picture; a missing one is dark, in a dashed frame.
fn card_picture(ui: &egui::Ui, r: egui::Rect, url: &str, owned: bool) {
    if !ui.is_rect_visible(r) {
        return;
    }
    ui.painter().rect_filled(r, 1.0, Color32::from_black_alpha(110));
    egui::Image::new(url).tint(if owned { Color32::WHITE } else { Color32::from_gray(70) }).paint_quiet(ui, r.shrink(if owned { 0.0 } else { 3.0 }));
    if !owned {
        dashed(ui.painter(), r, theme::DIM);
    }
}

fn craft_buttons(ui: &mut egui::Ui, b: &Badge, confirm: &mut Option<(u32, bool)>, act: &mut Option<Act>) {
    if *confirm == Some((b.appid, b.foil)) {
        if theme::accent_button(ui, tr!("Создать", "Craft")).on_hover_text(tr!("Карточки набора будут израсходованы", "The set's cards will be used up")).clicked() {
            *act = Some(Act::Craft(b.appid, b.foil));
            *confirm = None;
        }
        if ui.button(tr!("Нет", "No")).clicked() {
            *confirm = None;
        }
        return;
    }
    let r = theme::accent_button(ui, tr!("Создать значок...", "Craft badge...")).on_hover_text(tr!("Из полного набора карточек: значок, опыт Steam, фон и смайлик игры", "From a full card set: a badge, Steam XP, a background and an emoticon of the game"));
    if crate::exp::clicked(&r, tr!("Создать значок", "Craft a badge")) {
        *confirm = Some((b.appid, b.foil));
    }
}

/// The level, the order and the badges; `own` - with the crafting buttons.
pub fn badges_list(ui: &mut egui::Ui, b: &Badges, own: bool, sort: &mut u8, confirm: &mut Option<(u32, bool)>, act: &mut Option<Act>) {
    level_block(ui, b);
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
        if own && ui.button(tr!("Создание наборов карточек", "Booster Pack Creator")).clicked() {
            *act = Some(Act::Boosters);
        }
        let drops: u32 = b.list.iter().map(|g| g.drops).sum();
        if own && drops > 0 {
            ui.label(egui::RichText::new(trf!("Еще выпадет карточек: {drops}", "Card drops remaining: {drops}")).size(12.5).color(theme::LINK));
        }
    });
    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(tr!("Порядок:", "Sort by")).size(13.0).color(theme::WEAK));
        for (n, t) in [(0u8, tr!("В процессе", "In Progress")), (1, tr!("Полученные", "Completed")), (2, tr!("По названию", "A - Z")), (3, tr!("По опыту", "Rarity"))] {
            theme::tab_value(ui, sort, n, t);
        }
    });
    ui.add_space(10.0);
    // "In progress" - as Steam gives them, sets that are ready and those with drops left first.
    let mut list: Vec<&Badge> = b.list.iter().filter(|b| *sort != 1 || !b.icon.is_empty()).collect();
    match *sort {
        0 if own => list.sort_by_key(|b| (!b.ready, b.drops == 0)),
        2 => list.sort_by_key(|b| b.name.to_lowercase()),
        3 => list.sort_by_key(|b| std::cmp::Reverse(numbers(&b.info).last().copied().unwrap_or(0))),
        _ => {}
    }
    if list.is_empty() {
        theme::empty(ui, theme::icon_shield, tr!("Значков нет", "No badges"), "");
    }
    for (i, g) in list.iter().enumerate() {
        ui.push_id(i, |ui| badge_row(ui, g, own, confirm, act));
    }
}

/// The page of a game's cards: the badge, every card with its number, who among friends has the missing.
fn cards_page(ui: &mut egui::Ui, app: u32, foil: bool, g: &GameCards, own: bool, confirm: &mut Option<(u32, bool)>, act: &mut Option<Act>) {
    let ask = |r: crate::storewin::UiReq| crate::storewin::ask(r);
    egui::Frame::none().fill(Color32::from_black_alpha(70)).inner_margin(egui::Margin::same(16.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let b = &g.badge;
        ui.horizontal_top(|ui| {
            badge_box(ui, b, (ui.available_width() * 0.5).min(340.0));
            ui.vertical(|ui| {
                let have = g.cards.iter().filter(|c| c.have > 0).count();
                ui.label(egui::RichText::new(trf!("Собрано карточек: {have} из {}", "{have} of {} cards collected", g.cards.len())).size(14.0).color(theme::TEXT));
                if !b.hours.is_empty() {
                    ui.label(egui::RichText::new(&b.hours).size(12.5).color(theme::WEAK));
                }
                if own && b.drops > 0 {
                    ui.label(egui::RichText::new(trf!("выпадет карточек: {}", "card drops remaining: {}", b.drops)).size(12.5).color(theme::LINK));
                }
                if own && b.ready {
                    ui.horizontal(|ui| craft_buttons(ui, &Badge { appid: app, foil, ..b.clone() }, confirm, act));
                }
            });
        });
        ui.add_space(12.0);
        let gap = 14.0;
        let cols = ((ui.available_width() + gap) / (140.0 + gap)).floor().max(1.0) as usize;
        ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
        for row in g.cards.chunks(cols) {
            ui.horizontal(|ui| {
                for c in row {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(140.0, 203.0), egui::Sense::hover());
                    let p = egui::Rect::from_min_size(r.min, egui::vec2(140.0, 164.0));
                    card_picture(ui, p, &format!("{}/224fx261f", c.image), c.have > 0);
                    let color = if c.have > 0 { Color32::WHITE } else { theme::WEAK };
                    let t = theme::fit_line(ui, &c.name, theme::semibold(12.5), color, 112.0);
                    ui.painter().galley(p.left_bottom() + egui::vec2(0.0, 5.0), t, color);
                    if c.have > 0 {
                        ui.painter().text(p.right_bottom() + egui::vec2(0.0, 5.0), egui::Align2::RIGHT_TOP, format!("({})", c.have), egui::FontId::proportional(12.0), theme::TEXT2);
                    }
                    ui.painter().text(p.left_bottom() + egui::vec2(0.0, 22.0), egui::Align2::LEFT_TOP, &c.series, egui::FontId::proportional(11.5), theme::WEAK);
                }
            });
        }
    });
    let missing: Vec<&Card> = g.cards.iter().filter(|c| c.have == 0).collect();
    if !own || missing.is_empty() {
        return;
    }
    ui.add_space(16.0);
    big_title(ui, &trf!("Осталось собрать: {}", "{} cards left to collect", missing.len()));
    for c in missing {
        egui::Frame::none().fill(Color32::from_black_alpha(70)).inner_margin(egui::Margin::same(12.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(49.0, 57.0), egui::Sense::hover());
                egui::Image::new(format!("{}/98x115", c.image)).paint_quiet(ui, r);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(&c.name).font(theme::semibold(13.5)).color(Color32::WHITE));
                            ui.label(egui::RichText::new(&c.series).size(12.0).color(theme::WEAK));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let hash = format!("{app}-{}{}", c.name, if foil { " (Foil)" } else { "" });
                            if ui.button(tr!("Найти на площадке", "Search the Market")).clicked() {
                                ask(crate::storewin::UiReq::Link(format!("https://steamcommunity.com/market/listings/753/{}", crate::util::urlencode(&hash))));
                            }
                            if ui.button(tr!("Форум обменов", "Visit Trade Forum")).clicked() {
                                ask(crate::storewin::UiReq::Link(format!("https://steamcommunity.com/app/{app}/tradingforum/")));
                            }
                        });
                    });
                    if !c.friends.is_empty() {
                        ui.label(egui::RichText::new(trf!("Есть у друзей: {}", "Friends who have this card: {}", c.friends.len())).size(12.0).color(theme::TEXT2));
                        ui.horizontal_wrapped(|ui| {
                            for (id, name, avatar) in c.friends.iter().take(12) {
                                let (r, resp) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::click());
                                crate::looks::person(ui, r, *id, avatar);
                                if resp.on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    ask(crate::storewin::UiReq::Person(*id));
                                }
                            }
                        });
                    }
                });
            });
        });
        ui.add_space(8.0);
    }
}

fn big_title(ui: &mut egui::Ui, t: &str) {
    ui.label(egui::RichText::new(t).size(18.0).color(Color32::WHITE));
    ui.add_space(8.0);
}

impl LauncherApp {
    pub(crate) fn open_badges(&mut self) {
        self.close_extras(crate::View::Badges);
        self.badges_ui.open = true;
        self.badges_ui.asked = false;
        self.badges_ui.cards = None;
        self.view = crate::View::Badges;
    }

    /// The cards of a game: own ones or of another person.
    pub(crate) fn open_cards(&mut self, id: u64, app: u32, foil: bool) {
        self.close_extras(crate::View::Badges);
        self.badges_ui.open = true;
        self.badges_ui.cards = Some((id, app, foil));
        self.view = crate::View::Badges;
    }

    pub(crate) fn badges_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        if !self.badges_ui.asked && net.account.is_some() {
            self.badges_ui.asked = true;
            let _ = self.tx.send(Cmd::Badges);
        }
        let me = net.my_id.unwrap_or(0);
        let page = self.badges_ui.cards;
        if let Some(key) = page {
            if key.0 != me && key.0 != 0 && !net.profiles.contains_key(&key.0) && self.social_ui.requested.insert(key.0) {
                let _ = self.tx.send(Cmd::Social(crate::social::SocialCmd::Profile(key.0)));
            }
            if !net.game_cards.contains_key(&key) && net.account.is_some() {
                self.net.locked().game_cards.insert(key, None);
                let _ = self.tx.send(Cmd::GameCards(key.0, key.1, key.2));
            }
        }
        let whose = page.map_or(me, |p| p.0);
        let mut act = None;
        let mut to_profile = false;
        egui::ScrollArea::vertical().id_salt(("badges", page)).auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 1000.0, |ui| {
                ui.add_space(8.0);
                let (name, avatar) = crate::pagekit::who(net, whose, "");
                let game = page.map(|p| net.game_cards.get(&p).and_then(|g| g.as_ref()).and_then(|g| g.as_ref().ok()).map(|g| g.badge.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| self.game_name(p.1 as u64, net)));
                let section = match &game {
                    Some(g) => trf!("Значки  »  {g}", "Badges  »  {g}"),
                    None => tr!("Значки", "Badges").to_string(),
                };
                to_profile = crate::pagekit::owner_head(ui, whose, &name, &avatar, &section, |ui| {
                    if page.is_some() {
                        if ui.button(tr!("Все значки", "All badges")).clicked() {
                            if whose == me {
                                self.badges_ui.cards = None;
                            } else {
                                crate::storewin::ask(crate::storewin::UiReq::PersonPage(whose, Some(crate::person::Tab::Badges)));
                            }
                        }
                    } else if theme::text_link(ui, tr!("Обновить", "Refresh")).clicked() {
                        let _ = self.tx.send(Cmd::Badges);
                    }
                });
                if let Some(m) = &net.badges_msg {
                    ui.label(m);
                }
                if let Some(key) = page {
                    match net.game_cards.get(&key) {
                        None | Some(None) => {
                            crate::spin::spinner(ui);
                        }
                        Some(Some(Err(e))) => theme::empty(ui, theme::icon_shield, tr!("Не удалось загрузить", "Could not load"), e),
                        Some(Some(Ok(g))) => cards_page(ui, key.1, key.2, g, whose == me, &mut self.badges_ui.confirm, &mut act),
                    }
                    ui.add_space(20.0);
                    return;
                }
                match &net.badges {
                    None => {
                        crate::spin::spinner(ui);
                    }
                    Some(Err(e)) => theme::empty(ui, theme::icon_shield, tr!("Не удалось загрузить", "Could not load"), e),
                    Some(Ok(b)) => badges_list(ui, b, true, &mut self.badges_ui.sort, &mut self.badges_ui.confirm, &mut act),
                }
            });
        });
        if to_profile && whose != 0 {
            self.open_profile(whose, net);
        }
        match act {
            Some(Act::Craft(appid, foil)) => {
                let _ = self.tx.send(Cmd::CraftBadge { appid, foil });
            }
            Some(Act::Game(id) | Act::Play(id)) => crate::storewin::ask(crate::storewin::UiReq::Library(id)),
            Some(Act::Cards(app, foil)) => self.badges_ui.cards = Some((me, app, foil)),
            Some(Act::Boosters) => self.open_inventory_tab(2),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rows() {
        let html = r#"
        <div class="badge_row is_link"><a class="badge_row_overlay" href="https://steamcommunity.com/profiles/1/badges/2"></a>
        <div class="badge_title"> Years of Service &nbsp;</div><div class="badge_info"><div class="badge_info_image"><img src="https://a/trans.gif" data-delayed-image="https://a/y.png" class="badge_icon"></div>
        <div class="badge_info_title">Years</div><div> 450 XP </div><div class="badge_info_unlocked"> Unlocked 7 Dec </div></div></div>
        <div class="badge_row is_link"><a class="badge_row_overlay" href="https://steamcommunity.com/profiles/1/gamecards/702050/"></a>
        <div class="badge_title_stats_playtime">&nbsp; 8.8 hrs on record </div>
        <span class="progress_info_bold">Карточек: 3</span>
        <div class="badge_title"> The Song of Saya &nbsp;<span>View details</span></div>
        <div class="badge_progress_info"> 2 of 5 cards collected </div>
        <div class="badge_empty_name">Level one</div><div class="badge_empty_name">100 XP</div>
        <div class="badge_progress_card unowned"><img src="https://a/t.gif" data-delayed-image="https://a/1.png"></div>
        <div class="badge_progress_card owned"><img src="https://a/t.gif" data-delayed-image="https://a/2.png"></div></div>
        <div class="badge_row is_link"><a class="badge_row_overlay" href="https://steamcommunity.com/profiles/1/gamecards/70/?border=1"></a>
        <span class="progress_info_bold">No card drops remaining</span>
        <div class="badge_title">Half-Life</div>
        <a class="badge_craft_button" href="x">Craft</a></div>"#;
        let v = parse_badges_page(html);
        assert_eq!(v.len(), 3);
        assert_eq!((v[0].appid, v[0].icon.as_str(), v[0].title.as_str(), v[0].info.as_str(), v[0].unlocked.as_str()), (0, "https://a/y.png", "Years", "450 XP", "Unlocked 7 Dec"));
        let g = &v[1];
        assert_eq!((g.appid, g.name.as_str(), g.drops, g.owned, g.total, g.ready, g.hours.as_str()), (702050, "The Song of Saya", 3, 2, 5, false, "8.8 hrs on record"));
        assert_eq!(g.cards, [("https://a/1.png".to_string(), false), ("https://a/2.png".to_string(), true)]);
        assert_eq!((g.next.as_str(), g.next_info.as_str(), g.icon.as_str()), ("Level one", "100 XP", ""));
        assert!(v[2].ready && v[2].foil && v[2].drops == 0);
    }

    #[test]
    fn game_cards() {
        let g = parse_game_cards(r#"<div class="badge_title"> Portal 2 &nbsp;</div>
        <div class="badge_card_set_card unowned"> <img class="gamecard" src="https://c/image/A"> <div class="badge_card_set_text badge_card_set_title ellipsis"> Chell <div style="clear: inline-end"></div> </div> <div class="badge_card_set_text ellipsis"> 1 of 2, Series 1 </div> </div>
        <div class="badge_card_set_card owned"> <img class="gamecard" src="https://c/image/B"> <div class="badge_card_set_text badge_card_set_title ellipsis"> <div class="badge_card_set_text_qty">(3)</div> Atlas <div style="clear: inline-end"></div> </div> <div class="badge_card_set_text ellipsis"> 2 of 2, Series 1 </div> </div>
        <div class="badge_card_to_collect_header">1 card left</div><div class="badge_card_to_collect"><div class="badge_card_to_collect_info"> <div class="badge_card_set_text badge_card_set_title ellipsis">Chell</div>
        <div class="badge_friendwithgamecard"> <div data-miniprofile="5"><img src="https://a/f.jpg"></div> <a class="persona offline" href="x">Bob</a></div></div>"#);
        assert_eq!(g.badge.name, "Portal 2");
        assert_eq!(g.cards.len(), 2);
        assert_eq!((g.cards[0].name.as_str(), g.cards[0].have, g.cards[0].series.as_str()), ("Chell", 0, "1 of 2, Series 1"));
        assert_eq!((g.cards[1].name.as_str(), g.cards[1].have, g.cards[1].image.as_str()), ("Atlas", 3, "https://c/image/B"));
        assert_eq!(g.cards[0].friends, [(76561197960265733, "Bob".to_string(), "https://a/f.jpg".to_string())]);
        assert!(parse_game_cards("").cards.is_empty() && parse_game_cards("class=\"badge_card_set_card ").cards[0].name.is_empty());
    }

    #[test]
    #[ignore]
    fn badges_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = SteamClient::new();
            c.restore_session().await.unwrap();
            let me = c.steam_id().unwrap();
            let b = load(&c, me).await.unwrap();
            println!("level {}, rows {}, with cards {}, drops {}", b.level, b.list.len(), b.list.iter().filter(|g| !g.cards.is_empty()).count(), b.list.iter().map(|g| g.drops).sum::<u32>());
            assert!(!b.list.is_empty());
        });
    }
}
