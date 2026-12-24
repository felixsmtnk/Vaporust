//! Steam notifications (the bell in the Steam client): gifts, comments, new items,
//! friend requests, wishlist discounts, trade offers. Fetched via the Web API method
//! ISteamNotificationService/GetSteamNotifications with the login token, every 5 minutes.

use crate::util::{Locked as _, Shared as _};
use crate::net::{Cmd, NetState};
use crate::theme::QuietImage;
use crate::{webapi, LauncherApp};
use steam::steam_client::SteamClient;
use eframe::egui;

/// Where a click on a notification leads.
#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    Url(String),
    /// Game page in the store.
    Store(u32),
    Wishlist,
    Inventory,
    /// Friends panel (requests).
    Friends,
    Family,
    /// Trade offers and gifts - tabs of the inventory.
    Trades,
    Gifts,
    /// The store front page.
    Front,
    None,
}

#[derive(Clone, Debug)]
pub struct Notif {
    pub id: String,
    pub kind: u32,
    pub time: u64,
    pub read: bool,
    pub title: String,
    /// The game the notification is about (the name is filled in on display).
    pub appid: Option<u32>,
    pub text: String,
    pub link: Link,
    /// Item from a "new item" notification: (inventory, context, item id).
    pub asset: Option<(u32, u32, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct Notifs {
    pub unread: u32,
    pub list: Vec<Notif>,
}

fn s(v: &serde_json::Value, k: &str) -> String {
    match v.get(k) {
        Some(serde_json::Value::String(x)) => x.clone(),
        Some(x) if !x.is_null() => x.to_string(),
        _ => String::new(),
    }
}

fn n(v: &serde_json::Value, k: &str) -> Option<u32> {
    v.get(k).and_then(|x| x.as_u64().or_else(|| x.as_str()?.parse().ok())).map(|x| x as u32)
}

/// Parse one notification (body_data - JSON as a string, different for each kind).
pub fn parse_one(item: &serde_json::Value) -> Option<Notif> {
    let kind = n(item, "notification_type")?;
    let body: serde_json::Value = serde_json::from_str(item.get("body_data")?.as_str().unwrap_or("{}")).unwrap_or_default();
    let appid = n(&body, "appid")
        .or_else(|| n(&body, "app_id"))
        .filter(|a| *a != 0)
        .or_else(|| body.get("appids").and_then(|a| a.get(0)).and_then(|a| a.as_u64()).map(|a| a as u32).filter(|a| *a != 0));
    let count = n(&body, "count").unwrap_or(1);
    let (title, text, link): (String, String, Link) = match kind {
        2 => (tr!("Вам прислали подарок", "You received a gift").into(), String::new(), Link::Gifts),
        3 => (tr!("Новый комментарий", "New comment").into(), String::new(), Link::Url(comment_url(&body))),
        4 => {
            // Item: app_id - the inventory (753 - Steam), source_appid - the game it comes from.
            let src = n(&body, "source_appid").filter(|a| *a != 0);
            return Some(Notif {
                id: s(item, "notification_id"),
                kind,
                time: item.get("timestamp").and_then(|t| t.as_u64()).unwrap_or(0),
                read: item.get("read").and_then(|r| r.as_bool()).unwrap_or(false),
                title: tr!("Новый предмет в инвентаре", "New item in the inventory").into(),
                appid: src.or(appid),
                text: String::new(),
                link: Link::Inventory,
                asset: Some((appid.unwrap_or(753), n(&body, "context_id").unwrap_or(6), s(&body, "asset_id"))).filter(|a| !a.2.is_empty()),
            });
        }
        5 => (tr!("Заявка в друзья", "Friend request").into(), String::new(), Link::Friends),
        6 => (tr!("Началась распродажа Steam", "A Steam sale started").into(), String::new(), Link::Front),
        7 => (tr!("Доступна предзагрузка", "Preload available").into(), String::new(), appid.map(Link::Store).unwrap_or(Link::None)),
        8 => {
            let more = if count > 1 { trf!("и еще {} со скидкой", "and {} more on sale", count - 1) } else { String::new() };
            (tr!("Скидка в желаемом", "Wishlist sale").into(), more, if count > 1 { Link::Wishlist } else { appid.map(Link::Store).unwrap_or(Link::Wishlist) })
        }
        9 => (tr!("Предложение обмена", "Trade offer").into(), String::new(), Link::Trades),
        10 => {
            let t = s(&body, "title");
            let url = s(&body, "url");
            (
                if t.is_empty() { tr!("Сообщение Steam", "Steam message").into() } else { t },
                crate::store::plain_text(&s(&body, "body")),
                if url.is_empty() { Link::None } else { Link::Url(url) },
            )
        }
        12 => (tr!("Ваш ход в игре", "Your turn in a game").into(), String::new(), appid.map(Link::Store).unwrap_or(Link::None)),
        13 => return None, // messages - in the Vaporust chat
        14 => (tr!("Сообщение модератора", "Moderator message").into(), crate::store::plain_text(&s(&body, "body")), Link::None),
        16 => (tr!("Приглашение в семью Steam", "Steam Family invitation").into(), String::new(), Link::Family),
        17 | 19 => (tr!("Запрос покупки в семье", "Family purchase request").into(), String::new(), Link::Family),
        22 => (tr!("Запрошенная игра добавлена", "The requested game was added").into(), String::new(), appid.map(Link::Store).unwrap_or(Link::None)),
        26 => (tr!("Нужно подтверждение в мобильном приложении", "Confirmation needed in the mobile app").into(), String::new(), Link::None),
        27 => (tr!("Событие в игре", "In-game event").into(), String::new(), appid.map(Link::Store).unwrap_or(Link::None)),
        28 => (tr!("Приглашение в плейтест", "Playtest invitation").into(), String::new(), appid.map(Link::Store).unwrap_or(Link::None)),
        _ => (tr!("Уведомление Steam", "Steam notification").into(), String::new(), Link::None),
    };
    Some(Notif {
        id: s(item, "notification_id"),
        kind,
        time: item.get("timestamp").and_then(|t| t.as_u64()).unwrap_or(0),
        read: item.get("read").and_then(|r| r.as_bool()).unwrap_or(false),
        title,
        appid,
        text,
        link,
        asset: None,
    })
}

fn comment_url(body: &serde_json::Value) -> String {
    let owner = s(body, "owner_steam_id");
    if owner.is_empty() {
        "https://steamcommunity.com/my/commentnotifications/".into()
    } else {
        format!("https://steamcommunity.com/profiles/{owner}/#comments")
    }
}

pub fn parse(v: &serde_json::Value) -> Notifs {
    let mut list: Vec<Notif> = v
        .get("notifications")
        .and_then(|a| a.as_array())
        .map(|a| a.iter().filter(|x| !x.get("hidden").and_then(|h| h.as_bool()).unwrap_or(false)).filter_map(parse_one).collect())
        .unwrap_or_default();
    list.sort_by(|a, b| b.time.cmp(&a.time));
    Notifs { unread: list.iter().filter(|n| !n.read).count() as u32, list }
}

pub async fn load(client: &SteamClient) -> Result<Notifs, String> {
    let v = webapi::get(
        client,
        "ISteamNotificationService/GetSteamNotifications/v1",
        &[("language", crate::lang::steam().into()), ("include_read", "true".into())],
    )
    .await?;
    Ok(parse(&v))
}

/// Mark all as read (like the button in the Steam bell).
pub async fn mark_all_read(client: &SteamClient) -> Result<(), String> {
    webapi::post(client, "ISteamNotificationService/MarkNotificationsRead/v1", &[("mark_all_read", "true".into())])
        .await
        .map(|_| ())
}

/// Set by the section tour: draw the panel open.
pub static TOUR_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

const PANEL: f32 = 296.0;

/// One notification as in the Steam panel: the picture, what it is and when, the game in bold, the text,
/// a dot when it is not read yet. True - clicked.
fn notif_row(ui: &mut egui::Ui, n: &Notif, game: &str, item: Option<&String>, icon_of: crate::covers::Cover) -> bool {
    use crate::theme::{self, semibold};
    // As in Steam: a square game icon on the left, the text next to it.
    let pic = egui::vec2(42.0, 42.0);
    let left = 10.0 + pic.x + 10.0;
    let room = PANEL - left - 22.0;
    let lay = |t: &str, f: egui::FontId, c: egui::Color32, rows: usize| {
        let mut j = egui::text::LayoutJob::simple(crate::richtext::fix(ui, t), f, c, room);
        j.wrap.max_rows = rows;
        ui.painter().layout_job(j)
    };
    // Without a game the kind itself is the bold line.
    let (small, bold) = if game.is_empty() { ("", n.title.as_str()) } else { (n.title.as_str(), game) };
    let when = crate::comments::short_day(n.time);
    let small = if small.is_empty() { when } else { format!("{small} · {when}") };
    let small = lay(&small, egui::FontId::proportional(11.5), theme::WEAK, 2);
    let bold = lay(bold, semibold(13.5), if n.read { theme::TEXT } else { egui::Color32::WHITE }, 2);
    let text = (!n.text.is_empty()).then(|| lay(&crate::util::excerpt(&n.text.replace('\n', " "), 200), egui::FontId::proportional(12.0), theme::TEXT2, 3));
    let h = (small.size().y + bold.size().y + text.as_ref().map_or(0.0, |t| t.size().y + 2.0) + 3.0).max(pic.y) + 20.0;
    let (r, resp) = ui.allocate_exact_size(egui::vec2(PANEL, h), egui::Sense::click());
    if ui.is_rect_visible(r) {
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(r, 0.0, theme::BUTTON());
        } else if !n.read {
            p.rect_filled(r, 0.0, theme::CARD());
        }
        p.hline(r.x_range(), r.bottom() - 0.5, egui::Stroke::new(1.0_f32, egui::Color32::from_black_alpha(70)));
        let pr = egui::Rect::from_min_size(r.min + egui::vec2(10.0, 10.0), pic);
        p.rect_filled(pr, 2.0, egui::Color32::from_black_alpha(80));
        let icon: theme::Icon = match n.kind {
            2 => theme::icon_box,
            3 => theme::icon_chat,
            5 | 16 | 17 | 19 => theme::icon_friends,
            6 | 8 => theme::icon_tag,
            9 => theme::icon_box,
            _ => theme::icon_bell,
        };
        if let Some(u) = item {
            egui::Image::new(u.as_str()).paint_quiet(ui, pr);
        } else if let crate::covers::Cover::Ready(t) = icon_of {
            p.image(t.id(), pr, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        } else {
            icon(p, egui::Rect::from_center_size(pr.center(), egui::vec2(20.0, 20.0)), theme::WEAK);
        }
        let mut y = r.top() + 9.0;
        for g in [Some(small), Some(bold), text].into_iter().flatten() {
            let gh = g.size().y;
            p.galley(egui::pos2(r.left() + left, y), g, theme::TEXT);
            y += gh + 1.5;
        }
        if !n.read {
            p.circle_filled(egui::pos2(r.right() - 11.0, r.center().y), 3.5, theme::PLAY_TEXT);
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

impl LauncherApp {
    /// Every 5 minutes (and right after login) - Steam notifications; a popup about new unread ones.
    pub(crate) fn steam_notifs_tick(&mut self, net: &NetState) {
        if net.account.is_none() {
            return;
        }
        let due = self.notifs_at.is_none_or(|t| t.elapsed() >= crate::lite::secs(300, 1800));
        if due {
            self.notifs_at = Some(std::time::Instant::now());
            let _ = self.tx.send(Cmd::SteamNotifs);
        }
        // New unread ones (not present at the previous check) - one popup.
        if let Some(Ok(ns)) = &net.steam_notifs {
            let fresh: Vec<&Notif> = ns.list.iter().filter(|n| !n.read && !self.notifs_seen.contains(&n.id)).collect();
            let first_load = self.notifs_seen.is_empty();
            for n in &ns.list {
                self.notifs_seen.insert(n.id.clone());
            }
            if !first_load && !fresh.is_empty() && self.settings.notify_on && self.settings.notify_steam {
                let title = if fresh.len() == 1 {
                    self.notif_title(fresh[0], net)
                } else {
                    trf!("Новых уведомлений Steam: {}", "New Steam notifications: {}", fresh.len())
                };
                crate::popup::push(crate::popup::Kind::Info, "Steam", title);
            }
        }
    }

    /// The name of the game the notification is about (empty - there is none or it is about several).
    fn notif_game(&self, n: &Notif, net: &NetState) -> String {
        let Some(a) = n.appid else { return String::new() };
        let mine = self.games.iter().find(|g| g.appid == a).map(|g| g.name.clone());
        mine.or_else(|| net.owned.iter().find(|g| g.app_id == a).map(|g| g.name.clone())).or_else(|| net.app_names.get(&a).cloned()).unwrap_or_default()
    }

    /// Title with the game name.
    fn notif_title(&self, n: &Notif, net: &NetState) -> String {
        match self.notif_game(n, net) {
            g if g.is_empty() => n.title.clone(),
            g => format!("{}: {g}", n.title),
        }
    }

    /// What the bell opens.
    fn notifs_panel(&self, ui: &mut egui::Ui, ns: &Notifs, net: &NetState, go: &mut Option<Link>, mark: &mut bool) {
        ui.set_min_width(PANEL);
        ui.set_max_width(PANEL);
        ui.spacing_mut().item_spacing.y = 0.0;
        // The title and "Mark all read", then a strip about friend requests, as in Steam.
        ui.horizontal(|ui| {
            ui.set_height(38.0);
            ui.add_space(12.0);
            ui.label(egui::RichText::new(tr!("Уведомления", "Notifications")).font(crate::theme::semibold(15.0)).color(egui::Color32::WHITE));
            if ns.unread > 0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(12.0);
                    *mark = crate::theme::text_link(ui, tr!("Прочитать все", "Mark all read")).clicked();
                });
            }
        });
        let requests = net.roster.reading().values().filter(|f| f.relationship == 2 && (f.steam_id >> 52) & 0xF == 1).count();
        if requests > 0 {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(PANEL, 34.0), egui::Sense::click());
            ui.painter().rect_filled(r, 0.0, if resp.hovered() { egui::Color32::from_rgb(42, 82, 118) } else { egui::Color32::from_rgb(33, 64, 94) });
            crate::theme::icon_person(ui.painter(), egui::Rect::from_center_size(r.left_center() + egui::vec2(24.0, 0.0), egui::vec2(16.0, 16.0)), egui::Color32::WHITE);
            ui.painter().text(r.left_center() + egui::vec2(44.0, 0.0), egui::Align2::LEFT_CENTER, trf!("Заявки в друзья: {requests}", "Friend requests: {requests}"), egui::FontId::proportional(13.0), egui::Color32::WHITE);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                *go = Some(Link::Friends);
            }
        }
        if ns.list.is_empty() {
            crate::theme::empty(ui, crate::theme::icon_bell, tr!("Уведомлений нет", "No notifications"), "");
        }
        let h = (ui.ctx().screen_rect().height() * 0.72).clamp(260.0, 560.0);
        egui::ScrollArea::vertical().max_height(h).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for n in ns.list.iter().take(40) {
                let icon = n.appid.map_or(crate::covers::Cover::Missing, |a| self.covers.icon(a));
                if notif_row(ui, n, &self.notif_game(n, net), n.asset.as_ref().and_then(|a| net.notif_icons.get(&a.2)), icon) {
                    *go = Some(n.link.clone());
                }
            }
        });
    }

    /// The "Notifications (N)" button in the top bar with the list.
    pub(crate) fn steam_notifs_button(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let Some(Ok(ns)) = &net.steam_notifs else { return };
        let label = if ns.unread > 0 { trf!("Уведомления ({})", "Notifications ({})", ns.unread) } else { tr!("Уведомления", "Notifications").into() };
        let mut go: Option<Link> = None;
        let mut mark = false;
        // Names of games not in the library - ask Steam.
        let unknown: Vec<u32> = ns
            .list
            .iter()
            .filter_map(|n| n.appid)
            .filter(|a| !net.app_names.contains_key(a) && !net.owned.iter().any(|g| g.app_id == *a))
            .filter(|a| self.requested_apps.insert(*a))
            .collect();
        if !unknown.is_empty() {
            let _ = self.tx.send(Cmd::ResolveApps(unknown));
        }
        // Images of new items - from the inventory, asked once per item.
        static ICONS_ASKED: std::sync::Mutex<std::collections::BTreeSet<String>> = std::sync::Mutex::new(std::collections::BTreeSet::new());
        let invs: std::collections::BTreeSet<(u32, u32)> = ns
            .list
            .iter()
            .filter_map(|n| n.asset.as_ref())
            .filter(|a| !net.notif_icons.contains_key(&a.2) && ICONS_ASKED.locked().insert(a.2.clone()))
            .map(|a| (a.0, a.1))
            .collect();
        if !invs.is_empty() {
            let _ = self.tx.send(Cmd::NotifIcons(invs.into_iter().collect()));
        }
        // The bell, as in Steam: the unread count in a red circle.
        // A cell like the window buttons next to it (46x34), a thin line, highlight on hover.
        let bell = egui::Button::new("").frame(false).min_size(egui::vec2(36.0, 28.0));
        let bell_resp = ui.add(bell);
        let r = bell_resp.rect;
        let id = egui::Id::new("notifs_panel");
        if bell_resp.clicked() {
            ui.memory_mut(|m| m.toggle_popup(id));
        }
        // The section tour cannot click: the panel is drawn open.
        let tour = TOUR_OPEN.load(std::sync::atomic::Ordering::Relaxed);
        let open = tour || ui.memory(|m| m.is_popup_open(id));
        if open {
            crate::nav::MENU_OPEN.with(|m| m.set(true));
            // As in Steam: the panel hangs under the bell, its right side in line with it - a menu of egui
            // grows to the right and ended up against the window edge.
            let area = egui::Area::new(id)
                .kind(egui::UiKind::Popup)
                .order(egui::Order::Foreground)
                .pivot(egui::Align2::RIGHT_TOP)
                .fixed_pos(r.right_bottom() + egui::vec2(0.0, 1.0))
                .show(ui.ctx(), |ui| {
                    let frame = egui::Frame::popup(ui.style()).fill(crate::theme::MENU()).inner_margin(egui::Margin::ZERO);
                    frame.show(ui, |ui| self.notifs_panel(ui, ns, net, &mut go, &mut mark));
                })
                .response;
            let away = area.clicked_elsewhere() && bell_resp.clicked_elsewhere();
            if !tour && (go.is_some() || away || ui.input(|i| i.key_pressed(egui::Key::Escape))) {
                ui.memory_mut(|m| m.close_popup());
            }
        }
        if bell_resp.hovered() || open {
            ui.painter().rect_filled(r, 0.0, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        draw_bell(ui.painter(), r, ui.visuals().text_color(), ns.unread);
        if !open {
            bell_resp.on_hover_text(label);
        }
        if mark {
            let _ = self.tx.send(Cmd::SteamNotifsRead);
        }
        match go {
            Some(Link::Url(u)) => self.open_link(ui.ctx(), &u),
            Some(Link::Store(a)) => self.open_store(Some(a), false),
            Some(Link::Wishlist) => self.open_wishlist(),
            Some(Link::Inventory) => self.open_inventory(false),
            Some(Link::Friends) => self.open_friends_page(1),
            Some(Link::Family) => self.open_family(),
            Some(Link::Trades) => self.open_inventory_tab(3),
            Some(Link::Gifts) => self.open_inventory_tab(4),
            Some(Link::Front) => self.open_store(None, false),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_kinds() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"unread_count":2,"notifications":[
            {"notification_id":"1","notification_type":8,"timestamp":100,"read":false,"body_data":"{\"appid\":70,\"appids\":[70],\"count\":1}"},
            {"notification_id":"2","notification_type":8,"timestamp":200,"read":false,"body_data":"{\"appid\":70,\"appids\":[70,10],\"count\":2}"},
            {"notification_id":"3","notification_type":4,"timestamp":50,"read":true,"body_data":"{\"app_id\":753,\"source_appid\":730,\"context_id\":\"6\",\"asset_id\":\"9\"}"},
            {"notification_id":"4","notification_type":13,"timestamp":60,"read":false,"body_data":"{}"},
            {"notification_id":"5","notification_type":9,"timestamp":70,"read":true,"hidden":true,"body_data":"{}"}]}"#,
        )
        .unwrap();
        let ns = parse(&v);
        assert_eq!(ns.list.len(), 3, "chat messages and hidden ones are not shown");
        assert_eq!(ns.unread, 2);
        assert_eq!(ns.list[0].id, "2");
        assert_eq!(ns.list[0].link, Link::Wishlist);
        assert_eq!(ns.list[1].link, Link::Store(70));
        assert_eq!(ns.list[2].appid, Some(730));
        assert_eq!(ns.list[2].link, Link::Inventory);
    }

    #[test]
    #[ignore]
    fn notifs_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = SteamClient::new();
            c.restore_session().await.unwrap();
            let ns = load(&c).await.unwrap();
            println!("total {}, unread {}", ns.list.len(), ns.unread);
            for n in ns.list.iter().take(5) {
                println!("{} | {:?} | {:?}", n.title, n.appid, n.link);
            }
        });
    }
}

/// Bell icon (drawn with lines, no font) and a circle with the unread count.
fn draw_bell(p: &egui::Painter, r: egui::Rect, color: egui::Color32, unread: u32) {
    let c = r.center();
    // A thin 1-point line and the same size as the "minimize / close" icons next to it.
    let s = egui::Stroke::new(1.0_f32, color);
    // The bell's dome and skirt.
    let mut pts = Vec::new();
    for i in 0..=12 {
        let a = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
        pts.push(egui::pos2(c.x + 4.0 * a.cos(), c.y - 1.5 + 4.0 * a.sin()));
    }
    pts.push(egui::pos2(c.x + 4.0, c.y + 2.5));
    pts.push(egui::pos2(c.x + 5.5, c.y + 4.0));
    pts.push(egui::pos2(c.x - 5.5, c.y + 4.0));
    pts.push(egui::pos2(c.x - 4.0, c.y + 2.5));
    pts.push(pts[0]);
    p.add(egui::Shape::line(pts, s));
    // Clapper and loop.
    p.line_segment([egui::pos2(c.x - 1.5, c.y + 5.5), egui::pos2(c.x + 1.5, c.y + 5.5)], s);
    p.line_segment([egui::pos2(c.x, c.y - 5.5), egui::pos2(c.x, c.y - 6.5)], s);
    if unread > 0 {
        let b = egui::pos2(c.x + 7.5, c.y - 6.0);
        let text = if unread > 9 { "9+".to_string() } else { unread.to_string() };
        p.circle_filled(b, 6.5, egui::Color32::from_rgb(200, 60, 50));
        p.text(b, egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(9.5), egui::Color32::WHITE);
    }
}
