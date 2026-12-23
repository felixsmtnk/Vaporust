//! "Badges and cards": Steam level, the badges of a person (own or a friend's) with their card sets:
//! which cards are there, how many will still drop, sets that can be crafted into a badge.
//! Level - Web API IPlayerService/GetBadges, cards - the community badges page.

use crate::net::{Cmd, NetState};
use crate::theme::QuietImage;
use crate::{theme, webapi, LauncherApp};
use aurelia::steam_client::SteamClient;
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
    pub badges_count: usize,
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
        .filter_map(|row| {
            let href = row.split('"').next()?;
            // A badge row ends where the next one begins.
            let row = row.split("badge_row is_link").next().unwrap_or(row);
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
        })
        .collect()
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
        badges_count: v.get("badges").and_then(|x| x.as_array()).map_or(0, |a| a.len()),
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

/// Tab state.
#[derive(Default)]
pub struct BadgesUi {
    pub open: bool,
    pub asked: bool,
    /// Set for which badge crafting is being confirmed.
    pub confirm: Option<(u32, bool)>,
    /// 0 - everything, 1 - in progress, 2 - earned.
    pub filter: u8,
}

pub enum Act {
    Craft(u32, bool),
    Game(u32),
}

/// Level circle, XP and the way to the next level.
pub fn level_block(ui: &mut egui::Ui, b: &Badges) {
    theme::block(ui, |ui| {
        ui.horizontal(|ui| {
            crate::profile_extra::level_badge_sized(ui, b.level, 46.0);
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(trf!("Уровень {}", "Level {}", b.level)).font(theme::semibold(16.0)).color(Color32::WHITE));
                    ui.label(egui::RichText::new(trf!("{} ед. опыта, значков: {}", "{} XP, badges: {}", crate::store::group_digits(b.xp as u64), b.badges_count)).size(12.5).color(theme::TEXT2));
                });
                let span = (b.xp + b.xp_to_next).saturating_sub(b.xp_level_start).max(1);
                let done = b.xp.saturating_sub(b.xp_level_start);
                let w = ui.available_width().min(420.0);
                theme::progress(ui, done as f32 / span as f32, w, Some(trf!("{} ед. опыта до уровня {}", "{} XP to reach level {}", b.xp_to_next, b.level + 1)));
            });
        });
    });
}

/// A badge row as on Steam: the title bar, the badge (or the empty circle of the next one), the cards.
pub fn badge_row(ui: &mut egui::Ui, b: &Badge, own: bool, confirm: &mut Option<(u32, bool)>, act: &mut Option<Act>) {
    let w = ui.available_width();
    let back = ui.painter().add(egui::Shape::Noop);
    let start = ui.cursor().min;
    ui.spacing_mut().item_spacing.y = 0.0;
    // The title: the game on the left, hours and drops on the right.
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, 30.0), egui::Sense::hover());
    ui.painter().rect_filled(r, egui::Rounding { nw: 2.0, ne: 2.0, sw: 0.0, se: 0.0 }, theme::BUTTON().gamma_multiply(0.55));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(r.shrink2(egui::vec2(12.0, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
        if b.drops > 0 {
            ui.label(egui::RichText::new(trf!("выпадет карточек: {}", "card drops remaining: {}", b.drops)).size(12.0).color(theme::LIGHT_BLUE));
        }
        if !b.hours.is_empty() {
            ui.label(egui::RichText::new(&b.hours).size(12.0).color(theme::WEAK));
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let name = crate::richtext::fix(ui, &b.name);
            let l = ui.add(egui::Label::new(egui::RichText::new(name).font(theme::semibold(13.5)).color(Color32::WHITE)).truncate().sense(if b.appid != 0 { egui::Sense::click() } else { egui::Sense::hover() }));
            if b.appid != 0 && l.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                *act = Some(Act::Game(b.appid));
            }
        });
    });
    ui.add_space(9.0);
    let left_w = if b.cards.is_empty() { w - 24.0 } else { (w * 0.36).clamp(190.0, 300.0) };
    ui.horizontal_top(|ui| {
        ui.add_space(12.0);
        ui.allocate_ui_with_layout(egui::vec2(left_w, 72.0), egui::Layout::left_to_right(egui::Align::Min), |ui| {
            ui.set_width(left_w);
            let (ir, _) = ui.allocate_exact_size(egui::vec2(66.0, 66.0), egui::Sense::hover());
            if ui.is_rect_visible(ir) {
                if b.icon.is_empty() {
                    ui.painter().circle_stroke(ir.center(), 30.0, egui::Stroke::new(1.5_f32, theme::DIM));
                    theme::icon_shield(ui.painter(), ir.shrink(20.0), theme::DIM);
                } else {
                    egui::Image::new(b.icon.as_str()).paint_quiet(ui, ir);
                }
            }
            ui.vertical(|ui| {
                ui.set_width((left_w - 78.0).max(60.0));
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add_space(4.0);
                let (title, info) = if b.icon.is_empty() { (&b.next, &b.next_info) } else { (&b.title, &b.info) };
                let color = if b.icon.is_empty() { theme::TEXT2 } else { Color32::WHITE };
                ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, title)).size(13.5).color(color)).truncate());
                ui.add(egui::Label::new(egui::RichText::new(info).size(12.0).color(theme::WEAK)).truncate());
                if !b.unlocked.is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(&b.unlocked).size(11.0).color(theme::DIM)).truncate());
                }
            });
        });
        if b.cards.is_empty() {
            return;
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                ui.set_width((w - left_w - 40.0).max(80.0));
                for (url, owned) in &b.cards {
                    let (cr, _) = ui.allocate_exact_size(egui::vec2(49.0, 58.0), egui::Sense::hover());
                    if !ui.is_rect_visible(cr) {
                        continue;
                    }
                    ui.painter().rect_filled(cr, 1.0, Color32::from_black_alpha(90));
                    // A missing card is a dark shade of itself, as in Steam.
                    egui::Image::new(url.as_str()).tint(if *owned { Color32::WHITE } else { Color32::from_gray(75) }).paint_quiet(ui, cr.shrink(1.0));
                    if *owned {
                        ui.painter().rect_stroke(cr, 1.0, egui::Stroke::new(1.0_f32, theme::WEAK));
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(trf!("Собрано карточек: {} из {}", "{} of {} cards collected", b.owned, b.total.max(b.cards.len() as u32))).size(12.0).color(theme::WEAK));
                if own && b.ready {
                    craft_buttons(ui, b, confirm, act);
                }
            });
        });
    });
    if own && b.ready && b.cards.is_empty() {
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            craft_buttons(ui, b, confirm, act);
        });
    }
    ui.add_space(9.0);
    let r = egui::Rect::from_min_max(start, egui::pos2(start.x + w, ui.cursor().min.y));
    ui.painter().set(back, egui::Shape::rect_filled(r, 2.0, theme::CARD()));
    ui.add_space(8.0);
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
    } else if ui
        .add_enabled(crate::exp::on(), egui::Button::new(tr!("Создать значок...", "Craft badge...")))
        .on_disabled_hover_text(crate::exp::HINT())
        .on_hover_text(tr!("Из полного набора карточек: значок, опыт Steam, фон и смайлик игры", "From a full card set: a badge, Steam XP, a background and an emoticon of the game"))
        .clicked()
    {
        *confirm = Some((b.appid, b.foil));
    }
}

/// The list with its filter; `own` - with the crafting buttons.
pub fn badges_list(ui: &mut egui::Ui, b: &Badges, own: bool, filter: &mut u8, confirm: &mut Option<(u32, bool)>, act: &mut Option<Act>) {
    level_block(ui, b);
    ui.add_space(12.0);
    let earned = b.list.iter().filter(|b| !b.icon.is_empty()).count();
    ui.horizontal_wrapped(|ui| {
        theme::segment(ui, filter, &[(0u8, tr!("Все", "All")), (1, tr!("В процессе", "In progress")), (2, tr!("Полученные", "Earned"))]);
        ui.add_space(10.0);
        let drops: u32 = b.list.iter().map(|g| g.drops).sum();
        if own && drops > 0 {
            ui.label(egui::RichText::new(trf!("Еще выпадет карточек: {drops}", "Card drops remaining: {drops}")).size(12.5).color(theme::LIGHT_BLUE)).on_hover_text(tr!(
                "Карточки выпадают, пока игра запущена через Steam (обычное «Играть» в Vaporust). При запуске без Steam они не выпадают.",
                "Cards drop while the game runs through Steam (the normal \"Play\" in Vaporust). When launched without Steam they do not drop."
            ));
        } else {
            ui.label(egui::RichText::new(trf!("получено: {earned}", "earned: {earned}")).size(12.5).color(theme::WEAK));
        }
    });
    ui.add_space(10.0);
    // Ready sets and those with drops left first, then the order of Steam.
    let mut list: Vec<&Badge> = b.list.iter().filter(|b| *filter == 0 || (*filter == 2) == !b.icon.is_empty()).collect();
    if own {
        list.sort_by_key(|b| (!b.ready, b.drops == 0));
    }
    if list.is_empty() {
        theme::empty(ui, theme::icon_shield, tr!("Значков нет", "No badges"), "");
    }
    for (i, g) in list.iter().enumerate() {
        ui.push_id(i, |ui| badge_row(ui, g, own, confirm, act));
    }
}

impl LauncherApp {
    pub(crate) fn open_badges(&mut self) {
        self.close_extras(crate::View::Badges);
        self.badges_ui.open = true;
        self.badges_ui.asked = false;
        self.view = crate::View::Badges;
    }

    pub(crate) fn badges_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        if !self.badges_ui.asked && net.account.is_some() {
            self.badges_ui.asked = true;
            let _ = self.tx.send(Cmd::Badges);
        }
        let mut act = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 1000.0, |ui| {
                theme::page_head(ui, None, tr!("Значки и карточки", "Badges and cards"), |ui| {
                    if theme::text_link(ui, tr!("Обновить", "Refresh")).clicked() {
                        let _ = self.tx.send(Cmd::Badges);
                    }
                });
                if let Some(m) = &net.badges_msg {
                    ui.label(m);
                }
                match &net.badges {
                    None => {
                        crate::spin::spinner(ui);
                    }
                    Some(Err(e)) => theme::empty(ui, theme::icon_shield, tr!("Не удалось загрузить", "Could not load"), e),
                    Some(Ok(b)) => badges_list(ui, b, true, &mut self.badges_ui.filter, &mut self.badges_ui.confirm, &mut act),
                }
            });
        });
        match act {
            Some(Act::Craft(appid, foil)) => {
                let _ = self.tx.send(Cmd::CraftBadge { appid, foil });
            }
            Some(Act::Game(id)) => crate::storewin::ask(crate::storewin::UiReq::Library(id)),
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
    #[ignore]
    fn badges_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = SteamClient::new().unwrap();
            c.restore_session().await.unwrap();
            let me = c.my_steam_id().unwrap();
            let b = load(&c, me).await.unwrap();
            println!("level {}, badges {}, rows {}, with cards {}, drops {}", b.level, b.badges_count, b.list.len(), b.list.iter().filter(|g| !g.cards.is_empty()).count(), b.list.iter().map(|g| g.drops).sum::<u32>());
            assert!(!b.list.is_empty());
        });
    }
}
