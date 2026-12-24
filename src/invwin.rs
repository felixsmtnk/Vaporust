//! The "Inventory" page (or a separate window with Ctrl): items by game, wallet, own listings,
//! Community Market search and trade offers. Selling - tradeui.rs; buying - on the Steam site.

use crate::util::Locked as _;
use crate::invent::{self, InvCmd, InvState};
use crate::theme::{self, QuietImage};
use crate::net::{Cmd, NetState};
use crate::LauncherApp;
use steam::steam_client::InventoryItem;
use eframe::egui::{self, Color32};
use std::collections::{HashMap, HashSet};

#[derive(PartialEq, Clone, Copy, Default)]
enum Tab {
    #[default]
    Items,
    Offers,
    Extras,
    /// Trade and inventory history.
    Past,
    // The pages of the market, with a head of their own.
    Market,
    Listings,
    History,
    Watch,
}

impl Tab {
    fn of_market(self) -> bool {
        matches!(self, Tab::Market | Tab::Listings | Tab::History | Tab::Watch)
    }
}

#[derive(Default)]
pub struct InvWin {
    tab: Tab,
    /// "Show advanced filters": marked tags, groups shown whole.
    advanced: bool,
    tags: HashSet<(String, String)>,
    more_tags: HashSet<String>,
    all_games: bool,
    /// Which history is open (true - of the inventory), which were asked for.
    past: bool,
    past_asked: HashSet<bool>,
    /// Selected game (all its inventory sections are shown together).
    app: Option<u32>,
    filter: String,
    /// Selected item (class_id).
    /// The selected item instance: "<section>:<asset id>" (copies of one skin share a class id).
    selected: Option<String>,
    /// Prices already requested (so we do not ask every frame).
    asked_prices: HashSet<(u32, String)>,
    /// Market: what is already requested (orders and history), sell window, confirmations.
    pub(crate) mk: crate::trade::MarketUi,
    history_asked: bool,
}

/// Identical items (one class_id) - one tile with the total amount.
struct Stack<'a> {
    item: &'a InventoryItem,
    amount: u64,
    /// Inventory section (for the item link in Steam).
    ctx: u32,
}

fn stacks<'a>(parts: &[(u32, &'a [InventoryItem])], filter: &str, tags: &HashSet<(String, String)>, stack: bool) -> Vec<Stack<'a>> {
    let f = filter.trim().to_lowercase();
    let mut index: HashMap<(&str, bool, bool, u32), usize> = HashMap::new();
    let mut out: Vec<Stack> = Vec::new();
    for (ctx, it) in parts.iter().flat_map(|(c, items)| items.iter().map(move |it| (*c, it))) {
        if !f.is_empty() && !it.name.to_lowercase().contains(&f) && !it.item_type.to_lowercase().contains(&f) {
            continue;
        }
        if !fits(it, tags) {
            continue;
        }
        // Only equal items: the same class, section and the same "can be traded / sold".
        let key = (it.class_id.as_str(), it.tradable, it.marketable, ctx);
        match index.get(&key).filter(|_| stack) {
            Some(&i) => out[i].amount += it.amount,
            None => {
                index.insert(key, out.len());
                out.push(Stack { item: it, amount: it.amount, ctx });
            }
        }
    }
    out
}

/// Inventory sections of the game (from the game list; empty while it is missing).
fn app_ctxs(st: &InvState, appid: u32) -> Vec<u32> {
    match &st.apps {
        Some(Ok(apps)) => apps
            .iter()
            .find(|a| a.appid == appid)
            .map(|a| a.contexts.iter().map(|c| c.0).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Item icon of the needed size (the Steam server scales it).
fn icon(url: &str, px: u32) -> String {
    format!("{url}/{px}fx{px}f")
}

impl LauncherApp {
    /// Open the inventory: in the main window or (detached) in a separate one.
    pub(crate) fn open_inventory(&mut self, detached: bool) {
        if detached {
            self.inv_detached = true;
        } else {
            self.inv_detached = false;
            self.view = crate::View::Inventory;
        }
        // The market is a page of its own: "Inventory" leads to the items.
        if let Some(w) = self.inv_win.as_mut().filter(|w| w.tab.of_market() || w.mk.item.is_some()) {
            w.tab = Tab::Items;
            w.mk.item = None;
        }
        if self.inv_win.is_none() {
            self.inv_win = Some(InvWin::default());
            // Wallet first: it decides the price currency.
            for c in [InvCmd::Wallet, InvCmd::Apps, InvCmd::Listings] {
                let _ = self.tx.send(Cmd::Inv(c));
            }
        }
    }

    /// The Community Market search - a page of the inventory section.
    pub(crate) fn open_market(&mut self) {
        self.open_inventory(false);
        if let Some(w) = &mut self.inv_win {
            w.tab = Tab::Market;
            w.mk.item = None;
            w.mk.pages.find = None;
        }
    }

    /// The inventory on a given tab: 3 - trades, 4 - gems and gifts.
    pub(crate) fn open_inventory_tab(&mut self, n: u8) {
        self.open_inventory(false);
        if let Some(w) = &mut self.inv_win {
            w.mk.item = None;
            w.tab = if n == 3 { Tab::Offers } else { Tab::Extras };
        }
    }

    pub(crate) fn inv_on_market(&self) -> bool {
        self.inv_win.as_ref().is_some_and(|w| w.tab.of_market() || w.mk.item.is_some())
    }

    pub(crate) fn inventory_window(&mut self, ctx: &egui::Context, net: &NetState) {
        if self.inv_win.is_none() || !self.inv_detached {
            return;
        }
        let closed = ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("vaporust_inventory"),
            egui::ViewportBuilder::default()
                .with_title(tr!("Инвентарь - Vaporust", "Inventory - Vaporust"))
                .with_inner_size([900.0, 620.0])
                .with_min_inner_size([620.0, 400.0])
                .with_icon(crate::icons::icon(crate::icons::Kind::Launcher))
                .with_decorations(crate::winframe::system()),
            |ctx, _| {
                crate::winframe::title_bar_auto(ctx);
                egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| self.inventory_contents(ui, net));
                ctx.input(|i| i.viewport().close_requested())
            },
        );
        if closed {
            self.inv_win = None;
            self.inv_detached = false;
        }
    }

    /// Inventory contents: both in the main window and in the separate one.
    pub(crate) fn inventory_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        if let Some(w) = self.inv_win.as_mut() {
            w.mk.undercut = self.settings.quick_undercut;
        }
        let shared = net.inv.clone();
        let st = shared.locked();
        let mut cmds: Vec<InvCmd> = Vec::new();
        let my_id = net.my_id.unwrap_or(0);
        let Some(w) = self.inv_win.as_mut() else { return };

        // The first game is selected automatically once the list arrives.
        if w.app.is_none() {
            if let Some(Ok(apps)) = &st.apps {
                if let Some(a) = apps.first() {
                    w.app = Some(a.appid);
                }
            }
        }
        if let Some(appid) = w.app {
            for cx in app_ctxs(&st, appid) {
                if !st.items.contains_key(&(appid, cx)) && !st.loading.contains(&(appid, cx)) {
                    cmds.push(InvCmd::Items { appid, ctx: cx });
                }
            }
        }

        // The page of a market item has its own head.
        let item_open = w.mk.item.is_some();
        let market = w.tab.of_market();
        let mut go = false;
        let (mut to_profile, mut privacy) = (false, false);
        if market && !item_open {
            let mut refresh = false;
            egui::TopBottomPanel::top("market_top").frame(egui::Frame::none()).show_separator_line(false).show_inside(ui, |ui| {
                let (tab, home) = (&mut w.tab, w.mk.pages.find.is_none());
                let mut to_home = false;
                go = crate::marketui::head(ui, &mut w.mk.pages, &st, |ui| {
                    if crate::theme::tab(ui, *tab == Tab::Market && home, tr!("Главная", "Home")).clicked() {
                        *tab = Tab::Market;
                        to_home = true;
                    }
                    if *tab == Tab::Market && !home {
                        crate::theme::tab(ui, true, tr!("Поиск", "Search"));
                    }
                    for (t, label) in [(Tab::Listings, tr!("Мои лоты", "My listings")), (Tab::History, tr!("История", "My market history")), (Tab::Watch, tr!("Отслеживаемое", "My watchlist"))] {
                        crate::theme::tab_value(ui, tab, t, label);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        refresh = crate::theme::text_link(ui, tr!("Обновить", "Refresh")).clicked();
                    });
                });
                if to_home {
                    w.mk.pages.search(Default::default());
                    w.mk.pages.find = None;
                }
            });
            if go {
                w.tab = Tab::Market;
            }
            if refresh {
                w.mk.pages.refresh();
                cmds.push(InvCmd::Wallet);
                cmds.push(InvCmd::Listings);
                if w.tab == Tab::History {
                    crate::tradeui::MARKET_REQ.locked().push(crate::trade::MarketCmd::MyHistory { start: 0 });
                }
            }
        }
        let me_name = crate::pagekit::who(net, my_id, "");
        egui::TopBottomPanel::top("inv_top").frame(egui::Frame::none()).show_separator_line(false).show_animated_inside(ui, !item_open && !market, |ui| {
            theme::centered(ui, 1060.0, |ui| {
                ui.add_space(6.0);
                let mut refresh = false;
                let section = match w.tab {
                    Tab::Offers => tr!("Инвентарь  »  Предложения обмена", "Item Inventory  »  Trade Offers"),
                    Tab::Extras => tr!("Инвентарь  »  Самоцветы и подарки", "Item Inventory  »  Gems and Gifts"),
                    Tab::Past if w.past => tr!("Инвентарь  »  История инвентаря", "Item Inventory  »  Inventory History"),
                    Tab::Past => tr!("Инвентарь  »  История обменов", "Item Inventory  »  Trade History"),
                    _ => tr!("Инвентарь", "Item Inventory"),
                };
                to_profile = crate::pagekit::owner_head(ui, my_id, &me_name.0, &me_name.1, section, |ui| {
                    refresh = theme::text_link(ui, tr!("Обновить", "Refresh")).on_hover_text(tr!("Перечитать кошелек и предметы", "Reload the wallet and items")).clicked();
                    ui.add_space(8.0);
                    match &st.wallet {
                        None => {
                            crate::spin::spinner(ui);
                        }
                        Some(Ok(_)) if crate::demo::on() => {}
                        Some(Ok(wl)) => {
                            ui.label(egui::RichText::new(trf!("Кошелек: {}", "Wallet: {}", crate::invent::money(wl.balance_cents, wl.currency))).size(13.0).color(theme::TEXT));
                        }
                        Some(Err(e)) => {
                            ui.weak(tr!("Кошелек: нет данных", "Wallet: no data")).on_hover_text(e);
                        }
                    }
                });
                if refresh {
                    cmds.push(InvCmd::Wallet);
                    cmds.push(InvCmd::Listings);
                    w.past_asked.clear();
                    w.mk.offers_asked = false;
                    w.mk.old_asked = false;
                    if let Some(appid) = w.app {
                        for cx in app_ctxs(&st, appid) {
                            cmds.push(InvCmd::Items { appid, ctx: cx });
                        }
                    }
                }
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 28.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    egui::menu::menu_button(ui, tr!("Еще...", "More..."), |ui| {
                        theme::menu_style(ui);
                        ui.set_min_width(220.0);
                        for (past, t) in [(false, tr!("История обменов", "View Trade History")), (true, tr!("История инвентаря", "View Inventory History"))] {
                            if theme::menu_item(ui, t) {
                                (w.tab, w.past) = (Tab::Past, past);
                            }
                        }
                        if theme::menu_item(ui, tr!("История площадки", "View Market History")) {
                            w.tab = Tab::History;
                        }
                        theme::menu_sep(ui);
                        if theme::menu_item(ui, tr!("Приватность инвентаря", "Inventory Privacy Settings")) {
                            privacy = true;
                        }
                    });
                    let waiting = st.trade.offers.as_ref().and_then(|o| o.as_ref().ok()).map_or(0, |o| o.iter().filter(|o| o.incoming).count());
                    let offers = if waiting > 0 { trf!("Предложения обмена ({waiting})", "Trade Offers ({waiting})") } else { tr!("Предложения обмена", "Trade Offers").to_string() };
                    for (tab, label) in [(Tab::Extras, tr!("Самоцветы и подарки", "Gems and Gifts").to_string()), (Tab::Offers, offers), (Tab::Items, tr!("Предметы", "Items").to_string())] {
                        let b = egui::Button::new(egui::RichText::new(label).color(if w.tab == tab { Color32::WHITE } else { theme::TEXT }));
                        let b = if w.tab == tab { b.fill(theme::ACCENT().gamma_multiply(0.7)) } else { b };
                        if ui.add(b).clicked() {
                            w.tab = tab;
                        }
                    }
                });
                ui.add_space(8.0);
            });
        });

        match w.tab {
            _ if w.mk.item.is_some() => {
                egui::ScrollArea::vertical().id_salt("market_item").auto_shrink([false, false]).show(ui, |ui| {
                    crate::theme::centered(ui, 1000.0, |ui| crate::marketui::item_page(ui, &mut w.mk, &st));
                });
            }
            Tab::Items => {
                // A low window: the whole page scrolls, so that the filters do not eat the grid.
                let need = if w.advanced { 640.0 } else { 480.0 };
                if ui.available_height() < need {
                    egui::ScrollArea::vertical().id_salt("inv_page").auto_shrink([false, false]).show(ui, |ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width() - 6.0, need), egui::Sense::hover());
                        items_tab(&mut ui.new_child(egui::UiBuilder::new().max_rect(r)), w, &st, my_id, &mut cmds);
                    });
                } else {
                    items_tab(ui, w, &st, my_id, &mut cmds);
                }
            }
            Tab::Listings => listings_tab(ui, &st, &mut w.mk),
            Tab::Market => crate::marketui::market(ui, &mut w.mk, &st, go),
            Tab::Watch => crate::marketui::watchlist(ui, &mut w.mk, &st),
            Tab::History => {
                if st.trade.my_history.is_none() && !std::mem::replace(&mut w.history_asked, true) {
                    crate::tradeui::MARKET_REQ.locked().push(crate::trade::MarketCmd::MyHistory { start: 0 });
                }
                crate::theme::centered(ui, 1100.0, |ui| market_history(ui, &st));
            }
            Tab::Offers => crate::trade::offers_tab(ui, &st, &mut w.mk),
            Tab::Extras => crate::econui::extras_tab(ui, &mut w.mk, &st),
            Tab::Past => past_tab(ui, w, &st),
        }
        // The page of an item leads to the search or to the own copies.
        match std::mem::take(&mut w.mk.go_tab) {
            1 => w.tab = Tab::Items,
            2 => w.tab = Tab::Listings,
            3 => w.tab = Tab::History,
            _ => {}
        }
        if std::mem::take(&mut w.mk.to_search) {
            w.tab = Tab::Market;
        }
        if let Some((app, hash)) = w.mk.sell_from.take() {
            let own = st.items.iter().filter(|(k, _)| k.0 == app).find_map(|(k, r)| r.as_ref().ok()?.iter().find(|i| i.market_hash_name == hash && i.marketable).map(|i| format!("{}:{}", k.1, i.asset_id)));
            if let Some(key) = own {
                w.tab = Tab::Items;
                w.app = Some(app);
                w.selected = Some(key);
                w.mk.item = None;
            }
        }
        crate::econui::windows(ui.ctx(), &mut w.mk, &st);
        if let Some((appid, ctx)) = crate::econui::wanted_inventory(&mut w.mk) {
            cmds.push(InvCmd::Items { appid, ctx });
        }

        drop(st);
        let mut s = shared.locked();
        for c in cmds {
            if let InvCmd::Items { appid, ctx } = &c {
                s.loading.insert((*appid, *ctx));
            }
            let _ = self.tx.send(Cmd::Inv(c));
        }
        drop(s);
        if to_profile && my_id != 0 {
            self.open_profile(my_id, net);
        } else if privacy {
            self.open_profile_privacy();
        }
    }
}

/// The column of these pages: at most this wide, in the middle, the full height.
fn column(ui: &mut egui::Ui, most: f32) -> egui::Ui {
    let r = ui.available_rect_before_wrap();
    let w = r.width().min(most);
    ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(egui::pos2(r.center().x - w / 2.0, r.top()), egui::vec2(w, r.height()))))
}

/// The games with items as tiles, four in a row: icon, name, count.
fn game_tabs(ui: &mut egui::Ui, w: &mut InvWin, apps: &[invent::InvApp]) {
    let all = ui.available_width();
    let cols = (all / 215.0).floor().max(1.0) as usize;
    let cw = all / cols as f32;
    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
    // Many games: the rest opens with the button.
    let most = if w.all_games { usize::MAX } else { 3 * cols };
    for row in apps.iter().take(most).collect::<Vec<_>>().chunks(cols) {
        ui.horizontal(|ui| {
            for a in row {
                let count: u64 = a.contexts.iter().map(|c| c.2).sum();
                let sel = w.app == Some(a.appid);
                let (r, resp) = ui.allocate_exact_size(egui::vec2(cw, 36.0), egui::Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let c = r.shrink(0.5);
                if sel {
                    ui.painter().rect_filled(c, 0.0, Color32::from_rgb(24, 27, 32));
                } else {
                    let k = if resp.hovered() { 16 } else { 0 };
                    theme::vgradient_rect(ui.painter(), c, Color32::from_rgb(62 + k, 66 + k, 72 + k), Color32::from_rgb(48 + k, 52 + k, 58 + k));
                }
                let ir = egui::Rect::from_min_size(r.min + egui::vec2(10.0, 8.0), egui::vec2(20.0, 20.0));
                if let Some(u) = a.icon.as_deref().filter(|u| u.starts_with("http")) {
                    egui::Image::new(u).paint_quiet(ui, ir);
                }
                let color = if sel || resp.hovered() { Color32::WHITE } else { theme::TEXT2 };
                let g = theme::fit_line(ui, &format!("{} ({count})", a.name), egui::FontId::proportional(13.0), color, cw - 46.0);
                ui.painter().galley(egui::pos2(r.left() + 38.0, r.center().y - g.size().y / 2.0), g, color);
                if resp.clicked() && !sel {
                    w.app = Some(a.appid);
                    w.selected = None;
                    w.tags.clear();
                }
            }
        });
    }
    if apps.len() > 3 * cols {
        ui.add_space(4.0);
        let t = if w.all_games { tr!("Свернуть", "Show less").to_string() } else { trf!("Все игры ({})", "All games ({})", apps.len()) };
        if theme::text_link(ui, &t).clicked() {
            w.all_games = !w.all_games;
        }
    }
}

/// The groups of the advanced filters with how many items each has.
fn tag_groups(items: &[&InventoryItem]) -> Vec<(String, Vec<(String, usize)>)> {
    let mut out: Vec<(String, Vec<(String, usize)>)> = Vec::new();
    for it in items {
        for (group, tag) in all_tags(it) {
            let g = match out.iter().position(|g| g.0 == group) {
                Some(i) => &mut out[i].1,
                None => {
                    out.push((group, Vec::new()));
                    &mut out.last_mut().unwrap().1
                }
            };
            match g.iter_mut().find(|t| t.0 == tag) {
                Some(t) => t.1 += 1,
                None => g.push((tag, 1)),
            }
        }
    }
    for g in &mut out {
        g.1.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    }
    out
}

/// The tags Steam gave the item, and "Misc": can it be traded and sold.
fn all_tags(it: &InventoryItem) -> Vec<(String, String)> {
    let misc = tr!("Разное", "Misc").to_string();
    let mut v = vec![
        (misc.clone(), if it.marketable { tr!("Можно продать", "Marketable") } else { tr!("Нельзя продать", "Not Marketable") }.to_string()),
        (misc, if it.tradable { tr!("Можно обменять", "Tradable") } else { tr!("Нельзя обменять", "Not Tradable") }.to_string()),
    ];
    v.extend(it.tags.iter().cloned());
    v
}

/// Within a group any of the marked tags is enough, every group with marks must agree.
fn fits(it: &InventoryItem, want: &HashSet<(String, String)>) -> bool {
    if want.is_empty() {
        return true;
    }
    let have = all_tags(it);
    want.iter().all(|w| want.iter().any(|o| o.0 == w.0 && have.contains(o)))
}

fn filters(ui: &mut egui::Ui, w: &mut InvWin, groups: &[(String, Vec<(String, usize)>)]) {
    let cols = (ui.available_width() / 180.0).floor().max(1.0) as usize;
    let cw = ui.available_width() / cols as f32 - 8.0;
    egui::ScrollArea::vertical().id_salt("inv_filters").max_height((ui.available_height() * 0.35).min(ui.available_height() - 210.0).clamp(56.0, 220.0)).auto_shrink([false, true]).show(ui, |ui| {
        for row in groups.chunks(cols) {
            ui.horizontal_top(|ui| {
                for (group, tags) in row {
                    ui.vertical(|ui| {
                        ui.set_width(cw);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(egui::RichText::new(group).font(theme::semibold(12.5)).color(Color32::WHITE));
                        let open = w.more_tags.contains(group);
                        for (tag, n) in tags.iter().take(if open { usize::MAX } else { 5 }) {
                            let key = (group.clone(), tag.clone());
                            let on = w.tags.contains(&key);
                            let (r, resp) = ui.allocate_exact_size(egui::vec2(cw, 19.0), egui::Sense::click());
                            let b = egui::Rect::from_min_size(egui::pos2(r.left(), r.center().y - 6.5), egui::vec2(13.0, 13.0));
                            ui.painter().rect(b, 1.0, Color32::from_black_alpha(120), egui::Stroke::new(1.0_f32, theme::DIM));
                            if on {
                                theme::icon_check(ui.painter(), b.shrink(1.5), Color32::WHITE);
                            }
                            let c = if on || resp.hovered() { Color32::WHITE } else { theme::TEXT2 };
                            let g = theme::fit_line(ui, &format!("{tag} ({n})"), egui::FontId::proportional(12.0), c, cw - 20.0);
                            ui.painter().galley(egui::pos2(r.left() + 19.0, r.center().y - g.size().y / 2.0), g, c);
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !w.tags.remove(&key) {
                                w.tags.insert(key);
                            }
                        }
                        if tags.len() > 5 && theme::text_link(ui, if open { tr!("- Свернуть", "- Show less") } else { tr!("+ Показать еще", "+ Show more") }).clicked() && !w.more_tags.remove(group) {
                            w.more_tags.insert(group.clone());
                        }
                        ui.add_space(8.0);
                    });
                }
            });
        }
    });
}

fn items_tab(ui: &mut egui::Ui, w: &mut InvWin, st: &InvState, my_id: u64, cmds: &mut Vec<InvCmd>) {
    let ui = &mut column(ui, 1060.0);
    let apps = match &st.apps {
        None => {
            crate::spin::spinner(ui);
            return;
        }
        Some(Err(e)) => return theme::empty(ui, theme::icon_box, tr!("Не удалось загрузить", "Could not load"), e),
        Some(Ok(apps)) => apps,
    };
    ui.scope(|ui| game_tabs(ui, w, apps));
    ui.add_space(8.0);
    let Some(appid) = w.app else {
        return theme::empty(ui, theme::icon_box, tr!("Инвентарь пуст", "Your inventory is empty"), "");
    };
    let app = apps.iter().find(|a| a.appid == appid);
    // Items of all game sections (CS2 has normal and "trade protected", Steam has gifts and community
    // items); while some section loads, a spinner turns.
    let mut parts: Vec<(u32, &[InventoryItem])> = Vec::new();
    let mut error: Option<&String> = None;
    let mut loading = false;
    for cx in app_ctxs(st, appid) {
        match st.items.get(&(appid, cx)) {
            Some(Ok(v)) => parts.push((cx, v.as_slice())),
            Some(Err(e)) => error = Some(e),
            None => loading = true,
        }
    }
    let area = ui.available_rect_before_wrap();
    ui.painter().rect_filled(area, 0.0, Color32::from_black_alpha(95));
    let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(area.shrink(12.0)));
    // The logo of the game over the grid.
    ui.horizontal(|ui| {
        ui.set_height(44.0);
        let logo = app.and_then(|a| a.logo.as_deref()).filter(|u| u.starts_with("http"));
        let size = logo.and_then(|u| egui::Image::new(u).load_for_size(ui.ctx(), egui::vec2(300.0, 44.0)).ok()).and_then(|p| p.size());
        match (logo, size) {
            (Some(u), Some(s)) if s.y > 0.0 => {
                let k = (44.0 / s.y).min(280.0 / s.x).min(1.0);
                let (r, _) = ui.allocate_exact_size(s * k, egui::Sense::hover());
                egui::Image::new(u).paint_quiet(ui, r);
            }
            _ => {
                ui.label(egui::RichText::new(app.map_or("", |a| a.name.as_str())).size(24.0).color(Color32::WHITE));
            }
        }
        if loading {
            crate::spin::spinner(ui);
        }
    });
    if parts.is_empty() {
        match error {
            Some(e) if !loading => theme::empty(ui, theme::icon_box, tr!("Не удалось загрузить предметы", "Could not load items"), &format!("{e}\n{}", tr!("Steam ограничивает частые запросы инвентаря - попробуйте «Обновить» через минуту.", "Steam limits frequent inventory requests - try \"Refresh\" in a minute."))),
            _ => {
                crate::spin::spinner(ui);
            }
        }
        return;
    }
    let every: Vec<&InventoryItem> = parts.iter().flat_map(|p| p.1).collect();
    let total = every.len();
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 28.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let t = if w.advanced { tr!("Скрыть фильтры", "Hide advanced filters...") } else { tr!("Показать фильтры...", "Show advanced filters...") };
            if ui.add(egui::Button::new(t).selected(w.advanced)).clicked() {
                w.advanced = !w.advanced;
                if !w.advanced {
                    w.tags.clear();
                }
            }
            let fw = ui.available_width() - 4.0;
            theme::search_field(ui, &mut w.filter, tr!("Поиск по предметам", "Search within listings"), fw);
        });
    });
    if w.advanced {
        ui.add_space(8.0);
        let groups = tag_groups(&every);
        filters(ui, w, &groups);
    }
    // One section of the game failed: without this line its items just seemed to be gone.
    if let Some(e) = error {
        ui.colored_label(theme::WARN, trf!("Часть предметов не загрузилась: {e}", "Some items did not load: {e}"));
    }
    ui.add_space(8.0);
    // Steam items (cards, backgrounds) are stacked; game items are shown one by one, as in Steam:
    // two copies of a skin differ (wear, stickers, trade lock), the first one must not stand for all.
    let list = stacks(&parts, &w.filter, &w.tags, appid == 753);
    let body = ui.available_rect_before_wrap();
    let side = if body.width() > 760.0 { 340.0 } else { (body.width() * 0.46).max(230.0) };
    let grid = body.with_max_x(body.right() - side - 12.0);
    let card = body.with_min_x(body.right() - side);
    // Something is always open, as on Steam: the first item until another is chosen.
    let chosen = w.selected.as_ref().and_then(|id| list.iter().find(|s| &sel_key(s) == id)).or(list.first());
    let chosen_key = chosen.map(sel_key);
    {
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(grid));
        let gap = 4.0;
        let cols = ((grid.width() - 10.0 + gap) / (84.0 + gap)).floor().max(1.0) as usize;
        let size = (grid.width() - 10.0 + gap) / cols as f32 - gap;
        // Empty squares fill the page, as the grid of Steam.
        let rows = list.len().div_ceil(cols).max(((grid.height() + gap) / (size + gap)).floor() as usize).max(1);
        ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
        egui::ScrollArea::vertical().id_salt(("inv_grid", appid)).auto_shrink([false, false]).show_rows(ui, size, rows, |ui, range| {
            for row in range {
                ui.horizontal(|ui| {
                    for i in row * cols..(row + 1) * cols {
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(size, size), if i < list.len() { egui::Sense::click() } else { egui::Sense::hover() });
                        let Some(s) = list.get(i) else {
                            ui.painter().rect(r, 0.0, Color32::from_black_alpha(90), egui::Stroke::new(1.0_f32, Color32::from_white_alpha(12)));
                            continue;
                        };
                        let key = sel_key(s);
                        let sel = chosen_key.as_ref() == Some(&key);
                        if tile(ui, r, s, sel, resp.hovered()) && resp.on_hover_text(format!("{}\n{}", s.item.name, s.item.item_type)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            w.selected = Some(key);
                        }
                    }
                });
            }
        });
        if list.is_empty() {
            let t = if total == 0 { tr!("Здесь пусто.", "Nothing here.") } else { tr!("Ничего не найдено.", "No items match your search.") };
            ui.painter().text(grid.center_top() + egui::vec2(0.0, 60.0), egui::Align2::CENTER_CENTER, t, egui::FontId::proportional(14.0), theme::TEXT);
        }
    }
    if let Some(s) = chosen {
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(card));
        item_card(ui, w, st, app.map_or("", |a| a.name.as_str()), app.and_then(|a| a.icon.as_deref()), appid, s, my_id, cmds);
    }
}

/// A square of the grid: the item on the tint of its rarity.
fn tile(ui: &egui::Ui, r: egui::Rect, s: &Stack, sel: bool, over: bool) -> bool {
    let rarity = rarity_color(s.item);
    let base = Color32::from_rgb(44, 48, 55);
    let low = rarity.map_or(base, |c| theme::lerp_color(base, c, 0.22));
    theme::vgradient_rect(ui.painter(), r, Color32::from_rgb(34, 37, 43), low);
    if let Some(u) = &s.item.icon_url {
        egui::Image::new(icon(u, 96)).paint_quiet(ui, r.shrink(6.0));
    }
    let border = if sel || over { egui::Stroke::new(if sel { 2.0_f32 } else { 1.0 }, Color32::WHITE) } else { egui::Stroke::new(1.0_f32, rarity.map_or(Color32::from_white_alpha(26), |c| c.gamma_multiply(0.75))) };
    ui.painter().rect_stroke(r.shrink(0.5), 0.0, border);
    if s.amount > 1 {
        ui.painter().text(r.left_bottom() + egui::vec2(6.0, -4.0), egui::Align2::LEFT_BOTTOM, s.amount.to_string(), theme::semibold(12.5), Color32::WHITE);
    }
    true
}

/// The card of the chosen item in a white frame.
#[allow(clippy::too_many_arguments)]
fn item_card(ui: &mut egui::Ui, w: &mut InvWin, st: &InvState, game: &str, game_icon: Option<&str>, appid: u32, s: &Stack, my_id: u64, cmds: &mut Vec<InvCmd>) {
    let it = s.item;
    let r = ui.max_rect();
    let rarity = rarity_color(it);
    let base = Color32::from_rgb(30, 33, 39);
    theme::vgradient_rect(ui.painter(), r, rarity.map_or(base, |c| theme::lerp_color(base, c, 0.10)), Color32::from_rgb(24, 26, 31));
    ui.painter().rect_stroke(r.shrink(0.5), 0.0, egui::Stroke::new(1.0_f32, Color32::from_white_alpha(150)));
    let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(r.shrink(12.0)));
    egui::ScrollArea::vertical().id_salt(("inv_card", &it.asset_id)).auto_shrink([false, false]).show(ui, |ui| {
        let w0 = ui.available_width();
        let (pic, _) = ui.allocate_exact_size(egui::vec2(w0, (w0 * 0.66).min(210.0)), egui::Sense::hover());
        if let Some(u) = &it.icon_url {
            let d = pic.height().min(pic.width());
            egui::Image::new(icon(u, 330)).paint_quiet(ui, egui::Rect::from_center_size(pic.center(), egui::vec2(d, d)));
        }
        ui.add_space(6.0);
        ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &it.name)).font(theme::semibold(18.0)).color(rarity.unwrap_or(Color32::WHITE))).wrap());
        ui.horizontal_top(|ui| {
            let (ir, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
            if let Some(u) = game_icon.filter(|u| u.starts_with("http")) {
                egui::Image::new(u).paint_quiet(ui, ir);
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(egui::RichText::new(game).size(12.5).color(theme::TEXT));
                ui.add(egui::Label::new(egui::RichText::new(&it.item_type).size(12.5).color(theme::TEXT2)).wrap());
            });
        });
        ui.add_space(4.0);
        for line in it.description.iter().take(30) {
            ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, line)).size(12.5).color(theme::TEXT2)).wrap());
        }
        if s.amount > 1 {
            ui.label(egui::RichText::new(trf!("Количество: {}", "Quantity: {}", s.amount)).size(12.5).color(theme::TEXT));
        }
        let tags: Vec<String> = it.tags.iter().map(|t| t.1.clone()).chain((!it.tradable).then(|| tr!("нельзя обменять", "Not Tradable").to_string())).chain((!it.marketable).then(|| tr!("нельзя продать", "Not Marketable").to_string())).collect();
        if !tags.is_empty() {
            ui.add_space(4.0);
            ui.add(egui::Label::new(egui::RichText::new(trf!("Метки: {}", "Tags: {}", tags.join(", "))).size(12.0).color(theme::WEAK)).wrap());
        }
        if it.marketable && !it.market_hash_name.is_empty() {
            let key = (appid, it.market_hash_name.clone());
            ui.add_space(8.0);
            let page = ui.add_sized([w0, 28.0], egui::Button::new(tr!("Посмотреть на торговой площадке", "View in Community Market")));
            if page.clicked() {
                w.mk.open(crate::tradeui::MarketItem { appid, hash: it.market_hash_name.clone(), name: it.name.clone(), icon: it.icon_url.clone(), about: it.item_type.clone() });
            }
            match st.prices.get(&key) {
                None => {
                    // The price is requested once the wallet is known: in its currency.
                    if st.wallet.is_some() && w.asked_prices.insert(key.clone()) {
                        cmds.push(InvCmd::Price { appid, name: it.market_hash_name.clone() });
                    }
                    crate::spin::spinner(ui);
                }
                Some(Err(_)) => {
                    ui.weak(tr!("Цену узнать не удалось (Steam ограничивает частые запросы).", "Could not get the price (Steam limits frequent requests)."));
                }
                Some(Ok(p)) => {
                    let line = |ui: &mut egui::Ui, a: &str, b: &str| {
                        ui.label(egui::RichText::new(format!("{a}: {b}")).size(13.0).color(theme::TEXT));
                    };
                    line(ui, tr!("Цена от", "Starting at"), p.lowest_price.as_deref().unwrap_or("-"));
                    line(ui, tr!("Средняя цена", "Median price"), p.median_price.as_deref().unwrap_or("-"));
                    line(ui, tr!("Продано за последние сутки", "Volume in the last 24 hours"), p.volume.as_deref().unwrap_or("0"));
                }
            }
            crate::trade::market_block(ui, &mut w.mk, st, appid, s.ctx, it);
        }
        ui.add_space(8.0);
        if theme::text_link(ui, tr!("Открыть на сайте Steam", "Open on the Steam website"))
            .on_hover_text(tr!("Для действий, которых здесь нет: использовать предмет, поставить фон профиля", "For actions missing here: use an item, set a profile background"))
            .clicked()
        {
            crate::util::open_url(ui.ctx(), format!("https://steamcommunity.com/profiles/{my_id}/inventory/#{appid}_{}_{}", s.ctx, it.asset_id));
        }
    });
}

/// The rarity color of an item (its name color), as the Steam inventory borders. Plain items have
/// a grey name: no border of their own.
fn rarity_color(it: &InventoryItem) -> Option<Color32> {
    crate::invhist::color(it.name_color.as_deref()?).filter(|c| *c != Color32::from_rgb(0xD2, 0xD2, 0xD2))
}

/// Trade and inventory history.
fn past_tab(ui: &mut egui::Ui, w: &mut InvWin, st: &InvState) {
    let ui = &mut column(ui, 1000.0);
    ui.horizontal(|ui| {
        theme::tab_value(ui, &mut w.past, false, tr!("История обменов", "Trade History"));
        theme::tab_value(ui, &mut w.past, true, tr!("История инвентаря", "Inventory History"));
    });
    ui.add_space(8.0);
    let ask = |next: Option<String>| crate::tradeui::MARKET_REQ.locked().push(crate::trade::MarketCmd::Past { inventory: w.past, next });
    if w.past_asked.insert(w.past) {
        ask(None);
    }
    match st.trade.past.get(&w.past) {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(e)) => theme::empty(ui, theme::icon_clock, tr!("Не удалось загрузить", "Could not load"), e),
        Some(Ok(p)) => {
            egui::ScrollArea::vertical().id_salt(("past", w.past)).auto_shrink([false, false]).show(ui, |ui| {
                if crate::invhist::show(ui, p, st.trade.past_busy) {
                    ask(p.next.clone());
                }
            });
        }
    }
}

/// List row: the picture, the name (opens the page of the item), a caption and the price on the right;
/// `add` - what stands under the row.
fn item_row(ui: &mut egui::Ui, mk: &mut crate::trade::MarketUi, it: crate::tradeui::MarketItem, sub: &str, price: &str, price_hint: &str, add: impl FnOnce(&mut egui::Ui, &mut crate::trade::MarketUi)) {
    let w = ui.available_width();
    egui::Frame::none().fill(crate::theme::CARD()).rounding(2.0).inner_margin(egui::Margin::symmetric(8.0, 6.0)).show(ui, |ui| {
        ui.set_width(w - 16.0);
        ui.horizontal(|ui| {
            let (rect, pic) = ui.allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::click());
            ui.painter().rect_filled(rect, 2.0, egui::Color32::from_black_alpha(80));
            if let Some(u) = &it.icon {
                egui::Image::new(icon(u, 96)).paint_quiet(ui, rect.shrink(2.0));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                add(ui, mk);
                let r = ui.label(egui::RichText::new(price).font(crate::theme::semibold(14.0)).color(egui::Color32::WHITE));
                if !price_hint.is_empty() {
                    r.on_hover_text(price_hint);
                }
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add_space(5.0);
                    let name = egui::RichText::new(crate::richtext::fix(ui, &it.name)).font(crate::theme::semibold(14.0)).color(crate::theme::LIGHT_BLUE);
                    let r = ui.add(egui::Label::new(name).truncate().sense(egui::Sense::click())).union(pic).on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.add(egui::Label::new(egui::RichText::new(sub).size(12.0).color(crate::theme::WEAK)).truncate());
                    if r.clicked() {
                        mk.open(it);
                    }
                });
            });
        });
    });
}

fn listings_tab(ui: &mut egui::Ui, st: &InvState, mk: &mut crate::trade::MarketUi) {
    egui::CentralPanel::default().show_inside(ui, |ui| {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match &st.listings {
            None => {
                crate::spin::spinner(ui);
            }
            Some(Err(e)) => {
                ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
            }
            Some(Ok(m)) => {
                ui.strong(trf!("Выставлено на продажу: {}", "Listed for sale: {}", m.lots.len()));
                if m.to_confirm > 0 {
                    ui.colored_label(
                        egui::Color32::from_rgb(240, 200, 80),
                        trf!("Ждут подтверждения в мобильном приложении Steam: {}", "Waiting for confirmation in the Steam mobile app: {}", m.to_confirm),
                    );
                }
                if m.lots.is_empty() {
                    ui.weak(tr!("Нет активных лотов.", "No active listings."));
                }
                ui.add_space(4.0);
                for l in &m.lots {
                    item_row(
                        ui,
                        mk,
                        crate::tradeui::MarketItem { appid: l.appid, hash: l.hash_name.clone(), name: l.name.clone(), icon: l.icon.clone(), about: String::new() },
                        &trf!("вы получите {}", "you receive {}", invent::money(l.receive, l.currency)),
                        &invent::money(l.pay, l.currency),
                        tr!("Цена для покупателя (с комиссией Steam)", "Buyer pays (with the Steam fee)"),
                        |ui, mk| crate::trade::remove_lot_button(ui, mk, &l.id, &l.name),
                    );
                }
                ui.add_space(10.0);
                ui.strong(trf!("Заявки на покупку: {}", "Buy orders: {}", m.orders.len()));
                if m.orders.is_empty() {
                    ui.weak(tr!("Нет открытых заявок.", "No open buy orders."));
                }
                let cur = invent::wallet_currency(st);
                for o in &m.orders {
                    item_row(
                        ui,
                        mk,
                        crate::tradeui::MarketItem { appid: o.appid, hash: o.hash_name.clone(), name: o.name.clone(), icon: o.icon.clone(), about: String::new() },
                        &trf!("{} шт.", "{} pcs.", o.quantity),
                        &trf!("по {}", "at {}", invent::money(o.price, cur)),
                        "",
                        |ui, mk| crate::trade::cancel_order_button(ui, mk, &o.id, &o.name),
                    );
                }
            }
        });
    });
}

impl InvWin {
    /// Section tour: a search of the market.
    pub(crate) fn tour_search(&mut self, q: &str) {
        self.tab = Tab::Market;
        self.mk.pages.search(crate::market::Find { app: 440, text: q.into(), ..Default::default() });
    }

    /// Section tour (tour.rs): select a game and an item.
    pub(crate) fn tour_page(&mut self, n: u8) {
        self.tab = [Tab::Items, Tab::Offers, Tab::Extras, Tab::Past, Tab::Past][n.min(4) as usize];
        self.advanced = n == 0;
        self.past = n == 4;
        self.mk.offers_page = u8::from(n == 1);
        self.app = Some(730);
    }

    pub(crate) fn tour_select(&mut self, app: u32, ctx: u32, asset: &str) {
        self.tab = Tab::Items;
        self.app = Some(app);
        self.selected = Some(format!("{ctx}:{asset}"));
    }
}

/// The key of a shown item instance: its inventory section and asset id (unique per copy).
fn sel_key(s: &Stack) -> String {
    format!("{}:{}", s.ctx, s.item.asset_id)
}

/// Own market history: what was sold (-), bought (+), listed and removed, 50 at a time.
fn market_history(ui: &mut egui::Ui, st: &InvState) {
    match &st.trade.my_history {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(e)) => {
            ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
        }
        Some(Ok((rows, total))) => {
            ui.weak(trf!("Записей: {total}", "Entries: {total}"));
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Grid::new("market_history").num_columns(5).striped(true).spacing([12.0, 6.0]).show(ui, |ui| {
                    for r in rows {
                        let (sign, col) = match r.sign.as_str() {
                            "+" => ("+", crate::theme::PLAY_TEXT),
                            "-" => ("-", egui::Color32::from_rgb(230, 120, 110)),
                            _ => ("", crate::theme::WEAK),
                        };
                        ui.label(egui::RichText::new(sign).strong().color(col));
                        ui.horizontal(|ui| {
                            if !r.icon.is_empty() {
                                ui.add(egui::Image::new(r.icon.as_str()).fit_to_exact_size(egui::vec2(32.0, 32.0)));
                            }
                            ui.vertical(|ui| {
                                ui.label(crate::richtext::fix(ui, &r.name));
                                ui.weak(&r.game);
                            });
                        });
                        ui.label(&r.price);
                        ui.weak(&r.who);
                        ui.weak(if r.listed.is_empty() { r.acted.clone() } else { format!("{} / {}", r.acted, r.listed) });
                        ui.end_row();
                    }
                });
                if (rows.len() as u32) < *total && ui.button(tr!("Показать еще", "Show more")).clicked() {
                    crate::tradeui::MARKET_REQ.locked().push(crate::trade::MarketCmd::MyHistory { start: rows.len() as u32 });
                }
            });
        }
    }
}
