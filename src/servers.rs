//! "View -> Game Servers": servers of a game on the Internet, favorites, history and where friends
//! play. The list comes from Steam (IGameServersService), the ping and the players - from the servers.

use crate::util::{Locked as _, Shared as _};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, FontId, RichText};

use crate::joingame::ServerInfo;
use crate::net::{Cmd, NetState};
use crate::{theme, LauncherApp, View};

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Server {
    pub addr: String,
    pub appid: u32,
    pub name: String,
    #[serde(skip)]
    pub map: String,
    #[serde(skip)]
    pub players: u32,
    #[serde(skip)]
    pub max: u32,
    #[serde(skip)]
    pub bots: u32,
    #[serde(skip)]
    pub secure: bool,
}

pub fn parse(v: &serde_json::Value) -> Vec<Server> {
    let n = |v: &serde_json::Value| v.as_u64().unwrap_or(0) as u32;
    let s = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
    let list = if v["servers"].is_array() { &v["servers"] } else { &v["response"]["servers"] };
    list.as_array()
        .into_iter()
        .flatten()
        .filter(|x| x["addr"].as_str().is_some_and(|a| a.parse::<std::net::SocketAddr>().is_ok()))
        .map(|x| Server { addr: s(&x["addr"]), appid: n(&x["appid"]), name: s(&x["name"]), map: s(&x["map"]), players: n(&x["players"]), max: n(&x["max_players"]), bots: n(&x["bots"]), secure: x["secure"].as_bool().unwrap_or(false) })
        .collect()
}

/// What is asked from Steam.
#[derive(Clone, Default, PartialEq)]
pub struct Find {
    pub app: u32,
    pub name: String,
    pub map: String,
    pub not_empty: bool,
    pub not_full: bool,
    pub no_password: bool,
    pub secure: bool,
}

impl Find {
    /// The filter of Valve's master server: "\key\value" pairs.
    pub fn filter(&self) -> String {
        let clean = |t: &str| t.trim().replace('\\', "");
        let mut f = format!("\\appid\\{}", self.app);
        for (on, k) in [(self.not_empty, "\\empty\\1"), (self.not_full, "\\full\\1"), (self.no_password, "\\password\\0"), (self.secure, "\\secure\\1")] {
            if on {
                f += k;
            }
        }
        if !clean(&self.name).is_empty() {
            f += &format!("\\name_match\\*{}*", clean(&self.name));
        }
        if !clean(&self.map).is_empty() {
            f += &format!("\\map\\{}", clean(&self.map).to_lowercase());
        }
        f
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Tab {
    #[default]
    Internet,
    Favorites,
    History,
    Friends,
}

type Answers = Arc<Mutex<HashMap<String, Result<ServerInfo, ()>>>>;

pub struct Ui {
    tab: Tab,
    find: Find,
    /// Column of the order and whether it is reversed: 0 name, 1 players, 2 map, 3 ping.
    order: (u8, bool),
    selected: Option<String>,
    /// The next answer of Steam belongs to this request.
    asked: String,
    answers: Answers,
    /// Older queries stop when a new list is shown.
    round: Arc<AtomicU64>,
    queried: String,
    address: String,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            tab: Tab::Internet,
            find: Find { not_empty: true, not_full: true, ..Default::default() },
            order: (3, false),
            selected: None,
            asked: String::new(),
            answers: Default::default(),
            round: Default::default(),
            queried: String::new(),
            address: String::new(),
        }
    }
}

impl Ui {
    /// Asks the servers themselves, a few at a time.
    fn query(&mut self, ctx: &egui::Context, list: &[Server]) {
        const WORKERS: usize = 16;
        let round = self.round.fetch_add(1, Ordering::Relaxed) + 1;
        self.answers.locked().clear();
        let todo: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(list.iter().rev().map(|s| s.addr.clone()).collect()));
        for _ in 0..WORKERS.min(list.len()) {
            let (todo, answers, now, ctx) = (todo.clone(), self.answers.clone(), self.round.clone(), ctx.clone());
            std::thread::spawn(move || loop {
                if now.load(Ordering::Relaxed) != round {
                    return;
                }
                let Some(addr) = todo.locked().pop() else { return };
                let r = crate::joingame::query(&addr).map_err(|_| ());
                if now.load(Ordering::Relaxed) == round {
                    answers.locked().insert(addr, r);
                    ctx.request_repaint_after(std::time::Duration::from_millis(400));
                }
            });
        }
    }
}

impl LauncherApp {
    pub(crate) fn open_servers(&mut self) {
        self.close_extras(View::Servers);
        self.view = View::Servers;
        if self.servers_ui.find.app == 0 {
            // The game played last that is installed: most likely the one to look for.
            let last = self.games.iter().filter(|g| g.ready).max_by_key(|g| self.last_played.get(&g.appid).copied().unwrap_or(0));
            self.servers_ui.find.app = last.map_or(440, |g| g.appid);
        }
    }

    fn join_server(&mut self, s: &Server, ctx: &egui::Context) {
        if !self.games.iter().any(|g| g.appid == s.appid && g.ready) {
            crate::popup::push(crate::popup::Kind::Info, tr!("Игровые серверы", "Game Servers"), tr!("Сначала установите эту игру.", "Install this game first."));
            return;
        }
        let h = &mut self.settings.server_history;
        h.retain(|x| x.addr != s.addr);
        h.insert(0, s.clone());
        h.truncate(30);
        self.join_url = Some((s.appid, format!("steam://connect/{}", s.addr), std::time::Instant::now()));
        self.start(s.appid, ctx);
    }

    pub(crate) fn servers_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let ctx = ui.ctx().clone();
        let mut refresh = false;
        theme::page_head(ui, None, tr!("Игровые серверы", "Game Servers"), |ui| {
            if ui.button(tr!("Обновить", "Refresh")).clicked() {
                refresh = true;
            }
        });
        let before = self.servers_ui.tab;
        ui.horizontal(|ui| {
            for (t, name) in [(Tab::Internet, tr!("Интернет", "Internet")), (Tab::Favorites, tr!("Избранное", "Favorites")), (Tab::History, tr!("История", "History")), (Tab::Friends, tr!("Друзья", "Friends"))] {
                theme::tab_value(ui, &mut self.servers_ui.tab, t, name);
            }
        });
        ui.add_space(6.0);
        let tab = self.servers_ui.tab;
        if tab != before {
            self.servers_ui.selected = None;
        }
        // ----- What to look for -----
        if tab == Tab::Internet {
            let mut games: Vec<(u32, String)> = self.games.iter().filter(|g| g.ready).map(|g| (g.appid, g.name.clone())).collect();
            games.sort_by_key(|g| g.1.to_lowercase());
            let unknown = self.game_name(self.servers_ui.find.app.into(), net);
            let f = &mut self.servers_ui.find;
            let chosen = games.iter().find(|g| g.0 == f.app).map_or(unknown, |g| g.1.clone());
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("srv_game").selected_text(chosen).width(210.0).height(320.0).show_ui(ui, |ui| {
                    theme::wrap_for(ui, 320.0);
                    for (id, n) in &games {
                        ui.selectable_value(&mut f.app, *id, n);
                    }
                });
                let mut enter = false;
                for (t, hint) in [(&mut f.name, tr!("Название сервера", "Server name")), (&mut f.map, tr!("Карта", "Map"))] {
                    let e = ui.add(egui::TextEdit::singleline(t).hint_text(hint).desired_width(130.0));
                    enter |= e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                }
                for (v, n) in [(&mut f.not_empty, tr!("Не пустые", "Has users playing")), (&mut f.not_full, tr!("Есть места", "Not full")), (&mut f.no_password, tr!("Без пароля", "No password")), (&mut f.secure, "VAC")] {
                    theme::switch(ui, true, v, n);
                }
                refresh |= enter;
            });
        } else if tab == Tab::Favorites {
            ui.horizontal(|ui| {
                let e = ui.add(egui::TextEdit::singleline(&mut self.servers_ui.address).hint_text("127.0.0.1:27015").desired_width(180.0));
                let addr = self.servers_ui.address.trim().to_string();
                let ok = addr.parse::<std::net::SocketAddr>().is_ok();
                let enter = e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.add_enabled(ok, egui::Button::new(tr!("Добавить сервер", "Add a server"))).clicked() || enter) && ok {
                    if !self.settings.fav_servers.iter().any(|s| s.addr == addr) {
                        self.settings.fav_servers.push(Server { name: addr.clone(), addr, ..Default::default() });
                    }
                    self.servers_ui.address.clear();
                }
            });
        }
        // ----- The list -----
        let (mut list, error, loading): (Vec<Server>, Option<String>, bool) = match tab {
            Tab::Internet => {
                let q = self.servers_ui.find.filter();
                let f = &self.servers_ui.find;
                let typed = !f.name.trim().is_empty() || !f.map.trim().is_empty();
                let same_game = self.servers_ui.asked.starts_with(&format!("\\appid\\{}\\", f.app));
                // Typing in the same game's list waits for Enter or "Refresh".
                let changed = q != self.servers_ui.asked && !(typed && same_game);
                if changed || refresh {
                    self.servers_ui.asked = q.clone();
                    self.servers_ui.queried.clear();
                    self.net.locked().servers = None;
                    let _ = self.tx.send(Cmd::Servers(q));
                }
                match &net.servers {
                    Some((f, Ok(l))) if *f == self.servers_ui.asked => (l.to_vec(), None, false),
                    Some((f, Err(e))) if *f == self.servers_ui.asked => (Vec::new(), Some(e.clone()), false),
                    _ => (Vec::new(), None, true),
                }
            }
            Tab::Favorites => (self.settings.fav_servers.clone(), None, false),
            Tab::History => (self.settings.server_history.clone(), None, false),
            Tab::Friends => {
                let r = net.roster.reading();
                let v = r
                    .values()
                    .filter_map(|f| {
                        let (app, addr) = (f.game_app_id?, crate::joingame::query_addr(f.join.as_ref()?)?);
                        let who = f.nickname.clone().or_else(|| f.persona_name.clone()).unwrap_or_else(crate::social::unknown_name);
                        Some(Server { addr, appid: app, name: who, ..Default::default() })
                    })
                    .collect();
                (v, None, false)
            }
        };
        let key = format!("{}|{}", tab as u8, list.iter().map(|s| s.addr.as_str()).collect::<Vec<_>>().join(","));
        if (key != self.servers_ui.queried || refresh) && !loading {
            self.servers_ui.queried = key;
            self.servers_ui.query(&ctx, &list);
        }
        let answers = self.servers_ui.answers.locked().clone();
        for s in &mut list {
            if let Some(Ok(a)) = answers.get(&s.addr) {
                if tab != Tab::Friends && !a.name.is_empty() {
                    s.name = a.name.clone();
                }
                (s.map, s.players, s.max, s.bots, s.secure) = (a.map.clone(), a.players.into(), a.max_players.into(), a.bots.into(), a.vac);
                if s.appid == 0 {
                    s.appid = a.appid;
                }
            }
        }
        let ping = |s: &Server| answers.get(&s.addr).map(|a| a.as_ref().map_or(u32::MAX - 1, |a| a.ping_ms)).unwrap_or(u32::MAX);
        let (col, rev) = self.servers_ui.order;
        match col {
            0 => list.sort_by_key(|s| s.name.trim().to_lowercase()),
            1 => list.sort_by_key(|s| std::cmp::Reverse(s.players)),
            2 => list.sort_by_key(|s| s.map.to_lowercase()),
            _ => list.sort_by_key(ping),
        }
        if rev {
            list.reverse();
        }
        ui.add_space(6.0);
        if let Some(e) = error {
            theme::empty(ui, theme::icon_info, tr!("Не удалось загрузить", "Could not load"), &e);
            return;
        }
        if loading {
            ui.vertical_centered(crate::spin::spinner);
            return;
        }
        if list.is_empty() {
            let text = match tab {
                Tab::Internet => tr!("Для этой игры Steam не показал серверов. У многих игр их нет: там игроков сводит сама игра.", "Steam shows no servers for this game. Many games have none: the game itself matches the players."),
                Tab::Favorites => tr!("Добавьте сервер по адресу или правым щелчком в списке.", "Add a server by its address or with a right click in the list."),
                Tab::History => tr!("Здесь появятся серверы, на которые вы заходили из Vaporust.", "Servers you join from Vaporust appear here."),
                Tab::Friends => tr!("Сейчас никто из друзей не играет на сервере, который виден Steam.", "No friend plays on a server visible to Steam right now."),
            };
            theme::empty(ui, theme::icon_globe, tr!("Серверов нет", "No servers"), text);
            return;
        }
        // Columns: lock and shield, name, players, map, ping.
        let w = ui.available_width() - 12.0;
        let widths = [w - 44.0 - 80.0 - 170.0 - 70.0, 80.0, 170.0, 70.0];
        let (r, _) = ui.allocate_exact_size(egui::vec2(w, 24.0), egui::Sense::hover());
        let mut x = r.left() + 44.0;
        for (i, n) in [tr!("Серверы", "Servers"), tr!("Игроки", "Players"), tr!("Карта", "Map"), tr!("Пинг", "Ping")].into_iter().enumerate() {
            let c = egui::Rect::from_min_size(egui::pos2(x, r.top()), egui::vec2(widths[i], r.height()));
            let resp = ui.interact(c, ui.id().with(("srv_col", i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let on = col as usize == i;
            let title = if i == 0 { format!("{n} ({})", list.len()) } else { n.to_string() };
            let g = ui.painter().layout_no_wrap(title, FontId::proportional(12.5), if on || resp.hovered() { egui::Color32::WHITE } else { theme::WEAK });
            let end = c.left() + g.size().x + 9.0;
            ui.painter().galley(egui::pos2(c.left(), c.center().y - g.size().y / 2.0), g, theme::WEAK);
            if on {
                theme::icon_caret(ui.painter(), egui::Rect::from_center_size(egui::pos2(end, c.center().y + 1.0), egui::vec2(9.0, 9.0)), theme::WEAK);
            }
            if resp.clicked() {
                self.servers_ui.order = (i as u8, on && !rev);
            }
            x += widths[i];
        }
        let mut join: Option<Server> = None;
        let mut fav: Option<Server> = None;
        let foot = 40.0;
        let h = (ui.available_height() - foot).max(60.0);
        egui::ScrollArea::vertical().id_salt(("servers", tab as u8)).max_height(h).auto_shrink([false, false]).show_rows(ui, 26.0 - ui.spacing().item_spacing.y, list.len(), |ui, range| {
            for s in &list[range] {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 26.0 - ui.spacing().item_spacing.y), egui::Sense::click());
                let on = self.servers_ui.selected.as_deref() == Some(s.addr.as_str());
                if on || resp.hovered() {
                    ui.painter().rect_filled(r.expand2(egui::vec2(0.0, 1.0)), 2.0, if on { theme::SELECTED() } else { theme::BUTTON() });
                }
                let a = answers.get(&s.addr);
                if s.secure {
                    theme::icon_shield(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.left() + 13.0, r.center().y), egui::vec2(13.0, 13.0)), theme::WEAK);
                }
                if self.settings.fav_servers.iter().any(|x| x.addr == s.addr) {
                    theme::icon_star(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.left() + 31.0, r.center().y), egui::vec2(12.0, 12.0)), theme::WARN);
                }
                let ping = match a {
                    Some(Ok(a)) => format!("{}", a.ping_ms),
                    Some(Err(())) => tr!("нет ответа", "no answer").to_string(),
                    None => "...".into(),
                };
                let players = if a.is_none() && s.max == 0 { String::new() } else if s.bots > 0 { format!("{} / {} +{}", s.players.saturating_sub(s.bots), s.max, s.bots) } else { format!("{} / {}", s.players, s.max) };
                let lock = matches!(a, Some(Ok(a)) if a.password);
                let name = crate::richtext::fix(ui, s.name.trim());
                let name = if lock { trf!("{name}  (с паролем)", "{name}  (password)") } else { name };
                let mut x = r.left() + 44.0;
                for (i, t) in [name, players, s.map.clone(), ping].into_iter().enumerate() {
                    let c = if i == 0 { theme::TEXT } else { theme::TEXT2 };
                    let mut job = egui::text::LayoutJob::simple_singleline(t, FontId::proportional(12.5), c);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(widths[i] - 10.0);
                    let g = ui.painter().layout_job(job);
                    ui.painter().galley(egui::pos2(x, r.center().y - g.size().y / 2.0), g, c);
                    x += widths[i];
                }
                if resp.clicked() || resp.secondary_clicked() {
                    self.servers_ui.selected = Some(s.addr.clone());
                }
                if resp.double_clicked() {
                    join = Some(s.clone());
                }
                resp.context_menu(|ui| {
                    theme::menu_style(ui);
                    if theme::menu_item(ui, tr!("Подключиться", "Connect to server")) {
                        join = Some(s.clone());
                    }
                    let known = self.settings.fav_servers.iter().any(|x| x.addr == s.addr);
                    if theme::menu_item(ui, if known { tr!("Убрать из избранного", "Remove from favorites") } else { tr!("Добавить в избранное", "Add to favorites") }) {
                        fav = Some(s.clone());
                    }
                    if theme::menu_item(ui, tr!("Копировать адрес", "Copy address")) {
                        ui.ctx().copy_text(s.addr.clone());
                    }
                });
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let sel = self.servers_ui.selected.as_ref().and_then(|a| list.iter().find(|s| s.addr == *a)).cloned();
            ui.label(RichText::new(sel.as_ref().map_or_else(|| tr!("Двойной щелчок - подключиться через Steam.", "Double click connects through Steam.").to_string(), |s| s.addr.clone())).size(12.5).color(theme::WEAK));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                if let Some(s) = sel {
                    if theme::accent_button(ui, tr!("Подключиться", "Connect")).clicked() {
                        join = Some(s.clone());
                    }
                    let known = self.settings.fav_servers.iter().any(|x| x.addr == s.addr);
                    if ui.button(if known { tr!("Убрать из избранного", "Remove from favorites") } else { tr!("В избранное", "Add to favorites") }).clicked() {
                        fav = Some(s);
                    }
                }
            });
        });
        if let Some(s) = fav {
            let v = &mut self.settings.fav_servers;
            match v.iter().position(|x| x.addr == s.addr) {
                Some(i) => {
                    v.remove(i);
                }
                None => v.push(s),
            }
        }
        if let Some(s) = join {
            self.join_server(&s, &ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_and_answer() {
        let f = Find { app: 550, name: " co\\op ".into(), not_empty: true, no_password: true, ..Default::default() };
        assert_eq!(f.filter(), "\\appid\\550\\empty\\1\\password\\0\\name_match\\*coop*");
        let v = serde_json::json!({"servers":[{"addr":"1.2.3.4:27015","appid":550,"name":"A","map":"m","players":3,"max_players":8,"secure":true},{"addr":"bad"}]});
        let l = parse(&v);
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].players, l[0].max, l[0].secure), (3, 8, true));
        assert!(parse(&serde_json::json!({})).is_empty());
    }
}
