//! The "Inventory" page (or a separate window with Ctrl): items by game, wallet, own listings,
//! Community Market search and trade offers. Selling - tradeui.rs; buying - on the Steam site.

use crate::invent::{self, InvCmd, InvState};
use crate::theme::QuietImage;
use crate::net::{Cmd, NetState};
use crate::LauncherApp;
use aurelia::steam_client::InventoryItem;
use eframe::egui;
use std::collections::{HashMap, HashSet};

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Items,
    Listings,
    Market,
    Offers,
    Extras,
}

pub struct InvWin {
    tab: Tab,
    /// Selected game (all its inventory sections are shown together).
    app: Option<u32>,
    filter: String,
    /// Selected item (class_id).
    /// The selected item instance: "<section>:<asset id>" (copies of one skin share a class id).
    selected: Option<String>,
    query: String,
    /// Prices already requested (so we do not ask every frame).
    asked_prices: HashSet<(u32, String)>,
    /// Market: what is already requested (orders and history), sell window, confirmations.
    pub(crate) mk: crate::trade::MarketUi,
}

/// Identical items (one class_id) - one tile with the total amount.
struct Stack<'a> {
    item: &'a InventoryItem,
    amount: u64,
    /// Inventory section (for the item link in Steam).
    ctx: u32,
}

fn stacks<'a>(parts: &[(u32, &'a [InventoryItem])], filter: &str, stack: bool) -> Vec<Stack<'a>> {
    let f = filter.trim().to_lowercase();
    let mut index: HashMap<(&str, bool, bool, u32), usize> = HashMap::new();
    let mut out: Vec<Stack> = Vec::new();
    for (ctx, it) in parts.iter().flat_map(|(c, items)| items.iter().map(move |it| (*c, it))) {
        if !f.is_empty() && !it.name.to_lowercase().contains(&f) && !it.item_type.to_lowercase().contains(&f) {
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
        if self.inv_win.is_none() {
            self.inv_win = Some(InvWin {
                tab: Tab::Items,
                app: None,
                filter: String::new(),
                selected: None,
                query: String::new(),
                asked_prices: HashSet::new(),
                mk: Default::default(),
            });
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
        self.inv_win.as_ref().is_some_and(|w| w.tab == Tab::Market)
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
        let st = shared.lock().unwrap();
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
        egui::TopBottomPanel::top("inv_top").frame(egui::Frame::none()).show_separator_line(false).show_animated_inside(ui, !item_open, |ui| {
            let mut refresh = false;
            crate::theme::page_head(ui, None, tr!("Инвентарь", "Inventory"), |ui| {
                refresh = crate::theme::text_link(ui, tr!("Обновить", "Refresh")).on_hover_text(tr!("Перечитать кошелек, лоты и предметы", "Reload the wallet, listings and items")).clicked();
                ui.add_space(8.0);
                match &st.wallet {
                    None => {
                        crate::spin::spinner(ui);
                    }
                    Some(Ok(_)) if crate::demo::on() => {}
                    Some(Ok(wl)) => {
                        ui.label(trf!("Кошелек: {}", "Wallet: {}", crate::invent::money(wl.balance_cents, wl.currency)));
                    }
                    Some(Err(e)) => {
                        ui.weak(tr!("Кошелек: нет данных", "Wallet: no data")).on_hover_text(e);
                    }
                }
            });
            if refresh {
                cmds.push(InvCmd::Wallet);
                cmds.push(InvCmd::Listings);
                if let Some(appid) = w.app {
                    for cx in app_ctxs(&st, appid) {
                        cmds.push(InvCmd::Items { appid, ctx: cx });
                    }
                }
            }
            ui.horizontal_wrapped(|ui| {
                for (tab, label) in [(Tab::Items, tr!("Инвентарь", "Inventory")), (Tab::Listings, tr!("Мои лоты", "My listings")), (Tab::Market, tr!("Торговая площадка", "Community Market")), (Tab::Offers, tr!("Обмены", "Trades")), (Tab::Extras, tr!("Самоцветы и подарки", "Gems and gifts"))] {
                    crate::theme::tab_value(ui, &mut w.tab, tab, label);
                }
            });
            ui.add_space(4.0);
        });

        match w.tab {
            _ if w.mk.item.is_some() => {
                egui::ScrollArea::vertical().id_salt("market_item").auto_shrink([false, false]).show(ui, |ui| {
                    crate::theme::centered(ui, 1000.0, |ui| crate::tradeui::item_page(ui, &mut w.mk, &st));
                });
            }
            Tab::Items => items_tab(ui, w, &st, my_id, &mut cmds),
            Tab::Listings => listings_tab(ui, &st, &mut w.mk),
            Tab::Market => market_tab(ui, w, &st, &mut cmds),
            Tab::Offers => crate::trade::offers_tab(ui, &st, &mut w.mk),
            Tab::Extras => crate::econui::extras_tab(ui, &mut w.mk, &st),
        }
        crate::econui::windows(ui.ctx(), &mut w.mk, &st);
        if let Some((appid, ctx)) = crate::econui::wanted_inventory(&mut w.mk) {
            cmds.push(InvCmd::Items { appid, ctx });
        }

        drop(st);
        let mut s = shared.lock().unwrap();
        for c in cmds {
            match &c {
                InvCmd::Items { appid, ctx } => {
                    s.loading.insert((*appid, *ctx));
                }
                InvCmd::Search { query, start } => {
                    s.searching = true;
                    // A new search starts from scratch; "Show more" keeps what is loaded.
                    if *start == 0 {
                        s.search = Some((query.clone(), Ok((0, Vec::new()))));
                    }
                }
                _ => {}
            }
            let _ = self.tx.send(Cmd::Inv(c));
        }
    }
}

fn items_tab(ui: &mut egui::Ui, w: &mut InvWin, st: &InvState, my_id: u64, cmds: &mut Vec<InvCmd>) {
    // Games with items on top, as the game tabs of the Steam inventory: icon, name, count.
    egui::TopBottomPanel::top("inv_apps").frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(0.0, 6.0))).show_inside(ui, |ui| match &st.apps {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(e)) => {
            ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
        }
        Some(Ok(apps)) => {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                for a in apps {
                    // Game sections (CS2 has normal and "trade protected", Steam has
                    // gifts and community items) are shown as one list.
                    let count: u64 = a.contexts.iter().map(|c| c.2).sum();
                    let sel = w.app == Some(a.appid);
                    let name = format!("{}  ({count})", a.name);
                    let galley = ui.painter().layout_no_wrap(name, egui::FontId::proportional(13.0), egui::Color32::WHITE);
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(galley.size().x + 44.0, 34.0), egui::Sense::click());
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let fill = if sel {
                        egui::Color32::from_rgb(61, 68, 80)
                    } else if resp.hovered() {
                        egui::Color32::from_rgb(45, 52, 62)
                    } else {
                        crate::theme::CARD()
                    };
                    ui.painter().rect_filled(rect, 3.0, fill);
                    if sel {
                        ui.painter().line_segment([rect.left_bottom(), rect.right_bottom()], egui::Stroke::new(2.0_f32, crate::theme::ACCENT()));
                    }
                    let ir = egui::Rect::from_min_size(rect.min + egui::vec2(8.0, 7.0), egui::vec2(20.0, 20.0));
                    if let Some(u) = a.icon.as_deref().filter(|u| u.starts_with("http")) {
                        egui::Image::new(u).paint_quiet(ui, ir);
                    }
                    let color = if sel { egui::Color32::WHITE } else { crate::theme::TEXT2 };
                    ui.painter().galley_with_override_text_color(egui::pos2(rect.left() + 36.0, rect.center().y - galley.size().y / 2.0), galley, color);
                    if resp.clicked() && !sel {
                        w.app = Some(a.appid);
                        w.selected = None;
                    }
                }
            });
        }
    });

    let Some(appid) = w.app else {
        egui::CentralPanel::default().show_inside(ui, |ui| {
            crate::spin::spinner(ui);
        });
        return;
    };
    // Items of all game sections; while some section loads, a spinner turns.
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
    if parts.is_empty() {
        egui::CentralPanel::default().show_inside(ui, |ui| match error {
            Some(e) if !loading => {
                ui.label(trf!("Не удалось загрузить предметы: {e}", "Could not load items: {e}"));
                ui.weak(tr!("Steam ограничивает частые запросы инвентаря - попробуйте «Обновить» через минуту.", "Steam limits frequent inventory requests - try \"Refresh\" in a minute."));
            }
            _ => {
                crate::spin::spinner(ui);
            }
        });
        return;
    }
    let total: usize = parts.iter().map(|p| p.1.len()).sum();
    // Steam items (cards, backgrounds) are stacked; game items are shown one by one, as in Steam:
    // two copies of a skin differ (wear, stickers, trade lock), the first one must not stand for all.
    let list = stacks(&parts, &w.filter, w.app == Some(753));

    // On the right - the selected item.
    let chosen = w.selected.as_ref().and_then(|id| list.iter().find(|s| &sel_key(s) == id));
    if let Some(s) = chosen {
        let it = s.item;
        egui::SidePanel::right("inv_item").resizable(false).exact_width(320.0).frame(egui::Frame::none().fill(egui::Color32::from_rgb(29, 34, 41)).inner_margin(egui::Margin::same(12.0))).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let (pic, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 200.0), egui::Sense::hover());
                crate::theme::vgradient_rect(ui.painter(), pic, egui::Color32::from_rgb(52, 60, 72), egui::Color32::from_rgb(29, 34, 41));
                if let Some(u) = &it.icon_url {
                    egui::Image::new(icon(u, 330)).paint_quiet(ui, egui::Rect::from_center_size(pic.center(), egui::vec2(180.0, 180.0)));
                }
                ui.add_space(8.0);
                let name_c = rarity_color(it).unwrap_or(egui::Color32::WHITE);
                ui.label(egui::RichText::new(&it.name).font(crate::theme::semibold(17.0)).color(name_c));
                if !it.item_type.is_empty() {
                    ui.label(egui::RichText::new(&it.item_type).size(12.5).color(crate::theme::WEAK));
                }
                if !it.description.is_empty() {
                    ui.add_space(6.0);
                    for line in it.description.iter().take(30) {
                        ui.add(egui::Label::new(egui::RichText::new(line).size(12.5).color(crate::theme::TEXT2)).wrap());
                    }
                }
                ui.add_space(6.0);
                if s.amount > 1 {
                    ui.label(trf!("Количество: {}", "Quantity: {}", s.amount));
                }
                ui.label(if it.tradable { tr!("Можно обменять", "Tradable") } else { tr!("Нельзя обменять", "Not tradable") });
                ui.label(if it.marketable { tr!("Можно продать на площадке", "Marketable") } else { tr!("Нельзя продать на площадке", "Not marketable") });
                if it.marketable && !it.market_hash_name.is_empty() {
                    let key = (appid, it.market_hash_name.clone());
                    ui.separator();
                    match st.prices.get(&key) {
                        None => {
                            // The price is requested once the wallet is known: in its currency.
                            if st.wallet.is_some() && w.asked_prices.insert(key.clone()) {
                                cmds.push(InvCmd::Price { appid, name: it.market_hash_name.clone() });
                            }
                            ui.horizontal(|ui| {
                                crate::spin::spinner(ui);
                                ui.weak(tr!("Узнаю цену...", "Checking the price..."));
                            });
                        }
                        Some(Err(_)) => {
                            ui.weak(tr!("Цену узнать не удалось (Steam ограничивает частые запросы).", "Could not get the price (Steam limits frequent requests)."));
                        }
                        Some(Ok(p)) => {
                            egui::Grid::new("price").num_columns(2).show(ui, |ui| {
                                ui.weak(tr!("Самая низкая", "Lowest"));
                                ui.label(p.lowest_price.as_deref().unwrap_or("-"));
                                ui.end_row();
                                ui.weak(tr!("Средняя", "Median"));
                                ui.label(p.median_price.as_deref().unwrap_or("-"));
                                ui.end_row();
                                ui.weak(tr!("Продано за сутки", "Sold in 24 hours"));
                                ui.label(p.volume.as_deref().unwrap_or("0"));
                                ui.end_row();
                            });
                        }
                    }
                    crate::trade::market_block(ui, &mut w.mk, st, appid, s.ctx, it);
                    if ui.button(tr!("Страница на площадке", "Market page")).clicked() {
                        w.mk.item = Some(crate::tradeui::MarketItem { appid, hash: it.market_hash_name.clone(), name: it.name.clone(), icon: it.icon_url.clone(), about: it.item_type.clone() });
                    }
                }
                ui.separator();
                if crate::theme::text_link(ui, tr!("Открыть на сайте Steam", "Open on the Steam website"))
                    .on_hover_text(tr!("Для действий, которых здесь нет: использовать предмет, поставить фон профиля", "For actions missing here: use an item, set a profile background"))
                    .clicked()
                {
                    let url = format!("https://steamcommunity.com/profiles/{my_id}/inventory/#{appid}_{}_{}", s.ctx, it.asset_id);
                    crate::util::open_url(ui.ctx(), url);
                }
            });
        });
    }

    egui::CentralPanel::default().show_inside(ui, |ui| {
        // Search width fits the space (little when an item is open on the right), the count wraps.
        ui.horizontal_wrapped(|ui| {
            let fw = (ui.available_width() - 110.0).clamp(90.0, 220.0);
            crate::theme::search_field(ui, &mut w.filter, tr!("Поиск по предметам", "Search items"), fw);
            ui.weak(trf!("Предметов: {}", "Items: {}", list.len()));
            if loading {
                crate::spin::spinner(ui);
            }
        });
        // One section of the game failed: without this line its items just seemed to be gone.
        if let Some(e) = error {
            ui.colored_label(crate::theme::WARN, trf!("Часть предметов не загрузилась: {e}", "Some items did not load: {e}"))
                .on_hover_text(tr!("Steam ограничивает частые запросы инвентаря - попробуйте «Обновить» через минуту.", "Steam limits frequent inventory requests - try \"Refresh\" in a minute."));
        }
        ui.add_space(4.0);
        if list.is_empty() {
            ui.weak(if total == 0 { tr!("Здесь пусто.", "Nothing here.") } else { tr!("Ничего не найдено.", "Nothing found.") });
            return;
        }
        // Tiles as in the Steam inventory: a dark square, the item, a border of its rarity color;
        // only visible rows are loaded and drawn.
        let cell = egui::vec2(92.0, 92.0);
        let cols = ((ui.available_width() - 16.0) / (cell.x + 6.0)).floor().max(1.0) as usize;
        let rows = list.len().div_ceil(cols);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, cell.y + 6.0, rows, |ui, range| {
            for row in range {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for s in list.iter().skip(row * cols).take(cols) {
                        let it = s.item;
                        let (rect, resp) = ui.allocate_exact_size(cell, egui::Sense::click());
                        let key = sel_key(s);
                        let sel = w.selected.as_deref() == Some(key.as_str());
                        let rarity = rarity_color(it);
                        crate::theme::vgradient_rect(ui.painter(), rect, egui::Color32::from_rgb(48, 54, 64), egui::Color32::from_rgb(30, 35, 42));
                        if let Some(u) = &it.icon_url {
                            egui::Image::new(icon(u, 96)).paint_quiet(ui, rect.shrink(8.0));
                        }
                        let border = if sel {
                            egui::Stroke::new(2.0_f32, egui::Color32::WHITE)
                        } else if resp.hovered() {
                            egui::Stroke::new(1.5_f32, rarity.unwrap_or(egui::Color32::from_rgb(140, 150, 160)))
                        } else {
                            egui::Stroke::new(1.0_f32, rarity.map(|c| c.gamma_multiply(0.7)).unwrap_or(egui::Color32::from_rgb(60, 66, 76)))
                        };
                        ui.painter().rect_stroke(rect, 2.0, border);
                        if s.amount > 1 {
                            ui.painter().text(rect.left_bottom() + egui::vec2(5.0, -3.0), egui::Align2::LEFT_BOTTOM, format!("{}", s.amount), egui::FontId::proportional(12.0), egui::Color32::WHITE);
                        }
                        let resp = resp.on_hover_text(format!("{}\n{}", it.name, it.item_type)).on_hover_cursor(egui::CursorIcon::PointingHand);
                        if resp.clicked() {
                            w.selected = if sel { None } else { Some(key.clone()) };
                        }
                    }
                });
            }
        });
    });
}

/// The rarity color of an item (its name color), as the Steam inventory borders.
fn rarity_color(it: &InventoryItem) -> Option<egui::Color32> {
    let h = it.name_color.as_deref()?.trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(egui::Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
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
                        mk.item = Some(it);
                    }
                });
            });
        });
    });
}

fn listings_tab(ui: &mut egui::Ui, st: &InvState, mk: &mut crate::trade::MarketUi) {
    egui::CentralPanel::default().show_inside(ui, |ui| {
        let hist_key = egui::Id::new("market_history_open");
        let mut hist: bool = ui.data(|d| d.get_temp(hist_key)).unwrap_or(false);
        ui.horizontal(|ui| {
            if crate::theme::tab(ui, !hist, tr!("Лоты и заявки", "Listings and orders")).clicked() {
                hist = false;
            }
            if crate::theme::tab(ui, hist, tr!("История", "History")).clicked() {
                hist = true;
                if st.trade.my_history.is_none() {
                    crate::tradeui::MARKET_REQ.lock().unwrap().push(crate::trade::MarketCmd::MyHistory { start: 0 });
                }
            }
        });
        ui.data_mut(|d| d.insert_temp(hist_key, hist));
        ui.add_space(6.0);
        if hist {
            market_history(ui, st);
            return;
        }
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

fn market_tab(ui: &mut egui::Ui, w: &mut InvWin, st: &InvState, cmds: &mut Vec<InvCmd>) {
    egui::CentralPanel::default().show_inside(ui, |ui| {
        ui.horizontal(|ui| {
            let edit = crate::theme::search_field(ui, &mut w.query, tr!("Название предмета, Enter - искать", "Item name, Enter - search"), 300.0);
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (enter || ui.button(tr!("Искать", "Search")).clicked()) && !w.query.trim().is_empty() {
                cmds.push(InvCmd::Search { query: w.query.trim().to_string(), start: 0 });
            }
            if st.searching {
                crate::spin::spinner(ui);
            }
        });
        ui.label(egui::RichText::new(tr!("Цена - самая низкая на площадке сейчас. Щелчок по предмету - его страница: график цен и покупка.", "The price is the lowest on the market right now. Click an item for its page: price chart and buying.")).size(12.5).color(crate::theme::WEAK))
            .on_hover_text(
                tr!("Steam находит только то, что сейчас кто-то продает. Очень дорогие предметы \
                 (дороже предела площадки, около 2000 $, например AWP | Dragon Lore) на ней не \
                 выставляют, поэтому их не найти.", "Steam only finds what someone is selling right now. Very expensive items (above the market limit, about $2000, for example AWP | Dragon Lore) are not listed there, so they cannot be found."),
            );
        ui.add_space(4.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match &st.search {
            None => {}
            Some((_, Err(e))) => {
                ui.label(trf!("Не удалось: {e}", "Failed: {e}"));
            }
            Some((query, Ok((total, list)))) => {
                if list.is_empty() {
                    if !st.searching {
                        ui.weak(tr!("Ничего не найдено.", "Nothing found."));
                        ui.weak(
                            tr!("Steam ищет только предметы, которые сейчас кто-то продает. Очень дорогие \
                             предметы (дороже предела площадки, около 2000 $) на ней не выставляют.", "Steam only searches items that someone is selling right now. Very expensive items (above the market limit, about $2000) are not listed there."),
                        );
                    }
                    return;
                }
                ui.weak(trf!("Найдено: {total}, показано {}", "Found: {total}, shown {}", list.len()));
                ui.add_space(4.0);
                for r in list {
                    item_row(
                        ui,
                        &mut w.mk,
                        crate::tradeui::MarketItem { appid: r.appid, hash: r.hash_name.clone(), name: r.name.clone(), icon: r.icon.clone(), about: r.app_name.clone() },
                        &trf!("{} · лотов: {}", "{} · listings: {}", r.app_name, r.listings),
                        &r.price_text,
                        "",
                        |_, _| {},
                    );
                }
                if (list.len() as u32) < *total {
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!st.searching, egui::Button::new(tr!("Показать еще", "Show more"))).clicked() {
                            cmds.push(InvCmd::Search { query: query.clone(), start: list.len() as u32 });
                        }
                        if st.searching {
                            crate::spin::spinner(ui);
                        }
                    });
                }
            }
        });
    });
}

impl InvWin {
    pub(crate) fn tour_search(&mut self, q: &str) {
        self.query = q.into();
    }

    /// Section tour (tour.rs): select a game and an item.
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
                    crate::tradeui::MARKET_REQ.lock().unwrap().push(crate::trade::MarketCmd::MyHistory { start: rows.len() as u32 });
                }
            });
        }
    }
}
