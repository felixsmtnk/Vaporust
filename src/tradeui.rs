//! Market UI in the inventory: item orders and price chart, selling (own price,
//! quick, instant), "Remove listing", "Cancel order", the "Trades" tab.

use crate::util::Locked as _;
use crate::trade::{MarketCmd, OfferItem};
use crate::theme::{self, QuietImage};
use eframe::egui::{self, Color32};

/// Requests from the inventory UI to the network (sent by LauncherApp::drain_ui_req).
pub static MARKET_REQ: std::sync::Mutex<Vec<MarketCmd>> = std::sync::Mutex::new(Vec::new());

fn req(c: MarketCmd) {
    MARKET_REQ.locked().push(c);
}

/// Sell window: what, how many, buyer price, where the price came from.
#[derive(Clone)]
pub struct SellDlg {
    pub appid: u32,
    pub ctx: u32,
    pub assetid: String,
    pub name: String,
    /// The item's market_hash_name (the sale result is tied to it).
    pub hash: String,
    pub max_amount: u64,
    pub amount: u64,
    /// Buyer price, minimal units.
    pub pay: i64,
    pub pay_text: String,
    /// 0 - own price, 1 - quick, 2 - instant.
    pub mode: u8,
}

#[derive(Default)]
pub struct MarketUi {
    pub asked: std::collections::HashSet<(u32, String)>,
    pub sell: Option<SellDlg>,
    /// The market page of an item that is open.
    pub item: Option<MarketItem>,
    /// The pages of the market.
    pub pages: crate::marketui::Ui,
    /// The item page asks to leave it for the search or the home page.
    /// A button of the market home: 1 - inventory, 2 - own listings, 3 - history.
    pub go_tab: u8,
    pub to_search: bool,
    /// "Sell" on the page of an item: (game, hash) to find in the inventory.
    pub sell_from: Option<(u32, String)>,
    /// Waiting for a second click: remove listing / cancel order (id).
    pub confirm: Option<String>,
    pub offers_asked: bool,
    /// 0 - incoming, 1 - their history, 2 - sent, 3 - their history.
    pub offers_page: u8,
    pub old_asked: bool,
    /// Trade: (id, action 0 accept / 1 decline / 2 cancel) - awaiting confirmation.
    pub offer_confirm: Option<(String, u8)>,
    /// How much cheaper quick sell is than the lowest listing (minimal units; 0 - by one
    /// currency price step). Taken from settings every frame.
    pub undercut: i64,
    /// Buying, gems, boosters, gifts, new offers (econui.rs).
    pub econ: crate::econui::EconUi,
}

impl MarketUi {
    /// Open the page of an item.
    pub fn open(&mut self, it: MarketItem) {
        self.pages.item_opened();
        self.item = Some(it);
    }
}

/// An item of the market: enough to show its page.
#[derive(Clone, Default, PartialEq)]
pub struct MarketItem {
    pub appid: u32,
    pub hash: String,
    pub name: String,
    pub icon: Option<String>,
    /// The game and the kind of the item.
    pub about: String,
}

/// Price from the input field, in kopecks/cents. Strict: only digits and at most one
/// separator ("," or ".") with 1-2 digits after it, for example "12", "12,5", "0.99".
/// Any other text ("1.2.3", "12,345", "10р", "-5") - None, not a guess.
pub fn parse_money(s: &str) -> Option<i64> {
    let t = s.trim();
    let (int, frac) = match t.find([',', '.']) {
        Some(i) => (&t[..i], &t[i + 1..]),
        None => (t, ""),
    };
    let digits = |x: &str| x.chars().all(|c| c.is_ascii_digit());
    if !digits(int) || !digits(frac) || int.len() > 9 || frac.len() > 2 {
        return None;
    }
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    if t.contains([',', '.']) && frac.is_empty() {
        return None; // "12," - an unfinished price
    }
    let whole: i64 = if int.is_empty() { 0 } else { int.parse().ok()? };
    let cents: i64 = match frac.len() {
        0 => 0,
        1 => frac.parse::<i64>().ok()? * 10,
        _ => frac.parse().ok()?,
    };
    let v = whole * 100 + cents;
    (v > 0).then_some(v)
}

fn fmt_plain(cents: i64) -> String {
    format!("{},{:02}", cents / 100, cents % 100)
}

/// Market block of the selected item: orders, price chart, selling.
pub fn market_block(ui: &mut egui::Ui, mk: &mut MarketUi, st: &crate::invent::InvState, appid: u32, ctx: u32, it: &steam::steam_client::InventoryItem) {
    let key = (appid, it.market_hash_name.clone());
    if st.wallet.is_some() && mk.asked.insert(key.clone()) {
        req(MarketCmd::Spread { appid, hash: key.1.clone() });
        req(MarketCmd::History { appid, hash: key.1.clone() });
    }
    let cur = crate::invent::wallet_currency(st);
    let m = |c: i64| crate::invent::money(c, cur);
    ui.separator();
    let spread = st.trade.spread.get(&key);
    match spread {
        None => {
            ui.horizontal(|ui| {
                crate::spin::spinner(ui);
                ui.weak(tr!("Узнаю заявки...", "Checking buy orders..."));
            });
        }
        Some(Err(e)) => {
            ui.weak(trf!("Заявки: {e}", "Buy orders: {e}"));
            if ui.small_button(tr!("Еще раз", "Again")).clicked() {
                mk.asked.remove(&key);
            }
        }
        Some(Ok(sp)) => {
            egui::Grid::new("spread").num_columns(2).show(ui, |ui| {
                ui.weak(tr!("Купят сразу за", "Instant buyers pay"));
                ui.label(if sp.highest_buy > 0 { trf!("{} ({} заявок)", "{} ({} orders)", m(sp.highest_buy), sp.buy_count) } else { tr!("нет заявок", "no orders").into() });
                ui.end_row();
                ui.weak(tr!("Дешевле всех лот", "Cheapest listing"));
                ui.label(if sp.lowest_sell > 0 { trf!("{} ({} лотов)", "{} ({} listings)", m(sp.lowest_sell), sp.sell_count) } else { tr!("нет лотов", "no listings").into() });
                ui.end_row();
            });
        }
    }
    if let Some(Ok(h)) = st.trade.history.get(&key) {
        ui.weak(tr!("Цена за 30 дней", "Price over 30 days"));
        let w = ui.available_width();
        price_chart(ui, h, cur, egui::vec2(w, 90.0), 30, false);
    }
    crate::econui::item_actions(ui, mk, st, appid, ctx, it);
    if it.marketable && !crate::exp::on() {
        ui.add_space(4.0);
        crate::exp::note(ui, tr!("Продажа на площадке", "Selling on the market"));
    } else if it.marketable {
        let max_amount = it.amount.max(1);
        let base = |mode: u8, pay: i64| SellDlg {
            appid,
            ctx,
            assetid: it.asset_id.clone(),
            name: it.name.clone(),
            hash: it.market_hash_name.clone(),
            max_amount,
            amount: 1,
            pay,
            pay_text: fmt_plain(pay),
            mode,
        };
        ui.add_space(4.0);
        // Price rules of own currency (minimum, step, fees) come with the wallet. Without them prices
        // cannot be computed honestly - selling is not offered.
        let Some(r) = rules(st, appid) else {
            ui.weak(tr!("Продажа недоступна: Steam не прислал правила цен для вашей валюты. Обновите кошелек (вкладка «Мои лоты») или продайте на сайте Steam.", "Selling is unavailable: Steam did not send the price rules for your currency. Refresh the wallet (\"My listings\" tab) or sell on the Steam website."));
            return_with_msg(ui, mk, st, &key);
            return;
        };
        if let Some(Ok(sp)) = spread {
            // Quick: cheaper than the lowest listing by the given amount (one currency price step by
            // default), but not below the best order and the minimum price. If the lowest listing is already
            // at the minimum price - quick sell at that same price (Steam does not allow cheaper).
            let min_total = crate::trade::pay_for(r.market_minimum, &r);
            if sp.lowest_sell > 0 {
                let cut = undercut_amount(mk.undercut, &r);
                let want = (sp.lowest_sell - cut).max(sp.highest_buy).max(min_total);
                let pay = effective(want, &r);
                let hint = if pay >= sp.lowest_sell {
                    tr!("Самый дешевый лот уже по минимальной цене (или вровень с лучшей заявкой): дешевле выставить нельзя, лот будет по той же цене", "The cheapest listing is already at the minimum price (or level with the best buy order): you cannot list cheaper, the listing will be at the same price").to_string()
                } else {
                    trf!("Лот на {} дешевле самого дешевого на площадке: обычно продается быстро. Шаг меняется в «Настройки -> Аккаунт».", "A listing {} cheaper than the cheapest one on the market: usually sells fast. The step is changed in \"Settings -> Account\".", m(cut))
                };
                if ui
                    .add(egui::Button::new(trf!("Быстрая продажа за {}", "Quick sale for {}", m(pay))).fill(egui::Color32::from_rgb(60, 90, 40)))
                    .on_hover_text(hint)
                    .clicked()
                {
                    mk.sell = Some(base(1, pay));
                }
            }
            // Instant: at the highest buy order - sells right away.
            if sp.highest_buy >= min_total {
                let pay = effective(sp.highest_buy, &r);
                if ui
                    .add(egui::Button::new(trf!("Мгновенная продажа за {}", "Instant sale for {}", m(pay))).fill(egui::Color32::from_rgb(110, 80, 30)))
                    .on_hover_text(tr!("По самой высокой заявке на покупку: предмет продается сразу", "At the highest buy order: the item sells at once"))
                    .clicked()
                {
                    mk.sell = Some(base(2, pay));
                }
            }
        }
        if ui.button(tr!("Продать по своей цене...", "Sell at your own price...")).clicked() {
            let min_total = crate::trade::pay_for(r.market_minimum, &r);
            let pay = spread.and_then(|x| x.as_ref().ok()).map(|sp| sp.lowest_sell.max(min_total)).unwrap_or(min_total.max(100));
            mk.sell = Some(base(0, effective(pay, &r)));
        }
    }
    return_with_msg(ui, mk, st, &key);
}

/// Price rules for a game's item: minimum and step - from the wallet, the game fee - its own if the game
/// has one (market_pubfee_rate), otherwise the common one from the wallet. None - the wallet is not loaded yet or
/// Steam did not send the rules.
fn rules(st: &crate::invent::InvState, appid: u32) -> Option<crate::trade::FeeRules> {
    let mut r = st.wallet.as_ref()?.as_ref().ok()?.fee_rules?;
    let app_fee = st.apps.as_ref().and_then(|a| a.as_ref().ok()).and_then(|apps| apps.iter().find(|a| a.appid == appid)).and_then(|a| a.pubfee);
    if let Some(f) = app_fee.filter(|f| (0.0..1.0).contains(f)) {
        r.publisher_fee_percent = f;
    }
    Some(r)
}

/// How much cheaper quick sell is: the given amount rounded up to the currency price step
/// (Steam does not allow less than a step), 0 - one step.
pub fn undercut_amount(setting: i64, r: &crate::trade::FeeRules) -> i64 {
    let step = r.currency_increment.max(1);
    if setting <= 0 {
        return step;
    }
    ((setting + step - 1) / step) * step
}

/// The buyer price Steam will actually set if the buyer is ready to pay
/// `total`: Steam first converts it to "you receive", then back with fees and the price step.
fn effective(total: i64, r: &crate::trade::FeeRules) -> i64 {
    crate::trade::pay_for(crate::trade::receive_for(total, r), r)
}

/// Block tail: a message about the last action and the sell window.
fn return_with_msg(ui: &mut egui::Ui, mk: &mut MarketUi, st: &crate::invent::InvState, key: &(u32, String)) {
    if let Some(msg) = &st.trade.msg {
        // The sale result - only on the item that was listed, and for 90 seconds (after that, for example,
        // "confirm on your phone" is no longer relevant - the sale may have been cancelled).
        let fresh = st.trade.msg_item.as_ref() == Some(key)
            && st.trade.msg_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(90));
        if fresh {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(msg).color(egui::Color32::from_rgb(240, 200, 80)));
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(5));
        }
    }
    sell_window(ui.ctx(), mk, st);
}

/// Sale confirmation window: buyer price, what you receive, quantity.
fn sell_window(ctx: &egui::Context, mk: &mut MarketUi, st: &crate::invent::InvState) {
    let Some(mut d) = mk.sell.take() else { return };
    let Some(r) = rules(st, d.appid) else { return };
    let cur = crate::invent::wallet_currency(st);
    let m = |c: i64| crate::invent::money(c, cur);
    let mut keep = true;
    // Escape - cancel (no request is sent).
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        return;
    }
    let title = match d.mode {
        1 => tr!("Быстрая продажа", "Quick sale"),
        2 => tr!("Мгновенная продажа", "Instant sale"),
        _ => tr!("Продажа на площадке", "Selling on the market"),
    };
    crate::theme::win(title, 440.0)
        .show(ctx, |ui| {
            ui.label(egui::RichText::new(&d.name).strong());
            ui.horizontal(|ui| {
                ui.label(tr!("Покупатель заплатит:", "The buyer pays:"));
                if ui.add(egui::TextEdit::singleline(&mut d.pay_text).desired_width(80.0)).changed() {
                    d.mode = 0; // own price: no longer "quick" or "instant"
                }
            });
            // The price is taken every frame from what is in the field now: on an error the previous
            // number does not stay, and selling is disabled. Then exactly what Steam will do:
            // "you receive" by the currency rules and the buyer price after rounding.
            let parsed = parse_money(&d.pay_text);
            if let Some(p) = parsed {
                d.pay = p;
            }
            let min_total = crate::trade::pay_for(r.market_minimum, &r);
            let receive = parsed.filter(|&p| p >= min_total).map(|p| crate::trade::receive_for(p, &r)).unwrap_or(0);
            let real_pay = if receive > 0 { crate::trade::pay_for(receive, &r) } else { 0 };
            match parsed {
                Some(p) if p < min_total => {
                    ui.colored_label(crate::theme::ERROR, trf!("Слишком мало: в вашей валюте цена для покупателя не меньше {}.", "Too low: in your currency the buyer price is at least {}.", m(min_total)));
                }
                Some(p) => {
                    ui.label(trf!("Вы получите: {} (комиссия Steam и игры: {})", "You receive: {} (Steam and game fees: {})", m(receive), m(real_pay - receive)));
                    if real_pay != p {
                        ui.colored_label(
                            crate::theme::WARN,
                            trf!("Steam округлит цену по правилам вашей валюты: покупатель заплатит {}.", "Steam rounds the price by the rules of your currency: the buyer pays {}.", m(real_pay)),
                        );
                    }
                }
                None => {
                    ui.colored_label(crate::theme::ERROR, tr!("Неверная цена: только цифры и до двух знаков после запятой, например 12,50.", "Wrong price: digits only and up to two decimals, for example 12.50."));
                }
            }
            if d.max_amount > 1 {
                ui.horizontal(|ui| {
                    ui.label(tr!("Сколько штук:", "Quantity:"));
                    ui.add(egui::DragValue::new(&mut d.amount).range(1..=d.max_amount));
                });
            }
            if d.mode == 2 {
                ui.weak(tr!("Цена равна самой высокой заявке: предмет могут купить сразу.", "The price equals the highest buy order: the item may be bought at once."));
            }
            ui.weak(
                tr!("Нажатие «Выставить» отправляет лот в Steam. Если Steam попросит подтверждение, подтвердите \
                 продажу в мобильном приложении; иначе лот появится сразу. Деньги придут в кошелек Steam.", "Pressing \"List\" sends the listing to Steam. If Steam asks for confirmation, confirm the sale in the mobile app; otherwise the listing appears right away. The money goes to the Steam wallet."),
            );
            crate::theme::dialog_buttons(ui, |ui| {
                let ok = receive >= r.market_minimum && !st.trade.busy;
                let text = if receive > 0 { trf!("Выставить за {}", "List for {}", m(real_pay)) } else { tr!("Выставить", "List").to_string() };
                if ui.add_enabled(ok, egui::Button::new(text)).clicked() {
                    req(MarketCmd::Sell {
                        appid: d.appid,
                        ctx: d.ctx,
                        assetid: d.assetid.clone(),
                        amount: d.amount,
                        receive,
                        name: d.name.clone(),
                        hash: d.hash.clone(),
                    });
                    keep = false;
                }
                if ui.button(tr!("Отмена", "Cancel")).clicked() {
                    keep = false;
                }
            });
            ui.weak(tr!("Esc - отмена.", "Esc - cancel."));
        });
    if keep {
        mk.sell = Some(d);
    }
}

/// Sales of the last `days` (-1 - all): the line of the median price with a tooltip, under it, if
/// `bars`, how many were sold.
pub fn price_chart(ui: &mut egui::Ui, h: &[(i64, f64, u64)], cur: u32, size: egui::Vec2, days: i64, bars: bool) {
    use chrono::TimeZone;
    let now = chrono::Utc::now().timestamp();
    let pts: Vec<&(i64, f64, u64)> = h.iter().filter(|p| days < 0 || p.0 > now - days * 86400).collect();
    if pts.len() < 2 {
        ui.label(egui::RichText::new(tr!("За это время продаж не было.", "No sales in this period.")).color(crate::theme::WEAK));
        return;
    }
    let (min, max) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
    let span = (max - min).max(0.01);
    let (t0, t1) = (pts[0].0, pts[pts.len() - 1].0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 3.0, egui::Color32::from_rgb(20, 26, 34));
    let plot = egui::Rect::from_min_max(rect.min + egui::vec2(6.0, 14.0), rect.max - egui::vec2(6.0, if bars { 18.0 } else { 14.0 }));
    // The bars have their own strip: they do not hide the line.
    let strip = if bars { plot.height() * 0.24 } else { 0.0 };
    let x = |t: i64| plot.left() + (t - t0) as f32 / (t1 - t0).max(1) as f32 * plot.width();
    let to = |t: i64, v: f64| egui::pos2(x(t), plot.bottom() - strip - ((v - min) / span) as f32 * (plot.height() - strip));
    if bars {
        // One bar per 3 points of the screen: a year has more days than the chart has room.
        let n = (plot.width() / 3.0) as usize + 1;
        let mut sold = vec![0u64; n];
        for q in &pts {
            sold[(((x(q.0) - plot.left()) / 3.0) as usize).min(n - 1)] += q.2;
        }
        let top = sold.iter().copied().max().unwrap_or(1).max(1) as f32;
        let mut m = egui::Mesh::default();
        for (i, s) in sold.iter().enumerate().filter(|s| *s.1 > 0) {
            let l = plot.left() + i as f32 * 3.0;
            m.add_colored_rect(egui::Rect::from_min_max(egui::pos2(l, plot.bottom() - (*s as f32 / top * (strip - 4.0)).max(1.0)), egui::pos2(l + 2.0, plot.bottom())), egui::Color32::from_rgb(52, 74, 94));
        }
        p.add(egui::Shape::mesh(m));
    }
    let line: Vec<egui::Pos2> = pts.iter().map(|q| to(q.0, q.1)).collect();
    p.add(egui::Shape::line(line, egui::Stroke::new(1.5_f32, crate::theme::LINK)));
    let fmt = |v: f64| crate::invent::money((v * 100.0).round() as i64, cur);
    let small = egui::FontId::proportional(10.0);
    p.text(rect.left_top() + egui::vec2(6.0, 2.0), egui::Align2::LEFT_TOP, fmt(max), small.clone(), crate::theme::WEAK);
    let day = |t: i64, f: &str| chrono::Local.timestamp_opt(t, 0).single().map(|d| d.format(f).to_string()).unwrap_or_default();
    let low = if bars { plot.bottom() - strip - 2.0 } else { rect.bottom() - 2.0 };
    p.text(egui::pos2(rect.left() + 6.0, low), egui::Align2::LEFT_BOTTOM, fmt(min), small.clone(), crate::theme::WEAK);
    if bars {
        for i in 0..=4 {
            let t = t0 + (t1 - t0) * i / 4;
            let a = match i {
                0 => egui::Align2::LEFT_BOTTOM,
                4 => egui::Align2::RIGHT_BOTTOM,
                _ => egui::Align2::CENTER_BOTTOM,
            };
            p.text(egui::pos2(x(t), rect.bottom() - 3.0), a, day(t, if (0..=60).contains(&days) { "%d.%m" } else { "%m.%Y" }), small.clone(), crate::theme::WEAK);
        }
    }
    if let Some(pos) = resp.hover_pos() {
        let t = t0 + ((t1 - t0) as f32 * ((pos.x - plot.left()) / plot.width()).clamp(0.0, 1.0)) as i64;
        if let Some(q) = pts.iter().min_by_key(|q| (q.0 - t).abs()) {
            let d = day(q.0, if (0..=60).contains(&days) { "%d.%m %H:00" } else { "%d.%m.%Y" });
            p.vline(x(q.0), plot.y_range(), egui::Stroke::new(1.0_f32, crate::theme::DIM));
            p.circle_filled(to(q.0, q.1), 3.0, egui::Color32::WHITE);
            resp.on_hover_text(trf!("{d}: {} (продано {})", "{d}: {} ({} sold)", fmt(q.1), q.2));
        }
    }
}

/// "Remove listing" on own listing (a second click confirms).
pub fn remove_lot_button(ui: &mut egui::Ui, mk: &mut MarketUi, id: &str, name: &str) {
    if id.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        if mk.confirm.as_deref() == Some(id) {
            ui.label(tr!("Снять с продажи? Предмет вернется в инвентарь.", "Remove from sale? The item goes back to the inventory."));
            if crate::theme::accent_button(ui, tr!("Да, снять", "Yes, remove")).clicked() {
                req(MarketCmd::RemoveListing { id: id.to_string(), name: name.to_string() });
                mk.confirm = None;
            }
            if ui.button(tr!("Нет", "No")).clicked() {
                mk.confirm = None;
            }
        } else if crate::exp::small_button(ui, tr!("Снять с продажи", "Remove from sale")).clicked() {
            mk.confirm = Some(id.to_string());
        }
    });
}

/// "Cancel order" on own buy order.
pub fn cancel_order_button(ui: &mut egui::Ui, mk: &mut MarketUi, id: &str, name: &str) {
    if id.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        if mk.confirm.as_deref() == Some(id) {
            ui.label(tr!("Отменить заявку? Деньги вернутся в кошелек.", "Cancel the buy order? The money goes back to the wallet."));
            if crate::theme::accent_button(ui, tr!("Да, отменить", "Yes, cancel")).clicked() {
                req(MarketCmd::CancelOrder { id: id.to_string(), name: name.to_string() });
                mk.confirm = None;
            }
            if ui.button(tr!("Нет", "No")).clicked() {
                mk.confirm = None;
            }
        } else if crate::exp::small_button(ui, tr!("Отменить заявку", "Cancel request")).clicked() {
            mk.confirm = Some(id.to_string());
        }
    });
}

fn offer_items(ui: &mut egui::Ui, title: &str, items: &[OfferItem]) {
    let w = ui.available_width();
    egui::Frame::none().fill(Color32::from_black_alpha(80)).inner_margin(egui::Margin::same(10.0)).show(ui, |ui| {
        ui.set_width(w - 20.0);
        ui.label(egui::RichText::new(title).size(12.5).color(theme::TEXT2));
        if items.is_empty() {
            ui.label(egui::RichText::new(tr!("ничего", "nothing")).size(12.5).color(theme::DIM));
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(5.0, 5.0);
            for it in items.iter().take(60) {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(60.0, 60.0), egui::Sense::hover());
                ui.painter().rect(r, 0.0, Color32::from_rgb(38, 42, 49), egui::Stroke::new(1.0_f32, Color32::from_white_alpha(if resp.hovered() { 150 } else { 30 })));
                if let Some(u) = &it.icon {
                    egui::Image::new(u.as_str()).paint_quiet(ui, r.shrink(4.0));
                }
                if it.amount > 1 {
                    ui.painter().text(r.left_bottom() + egui::vec2(4.0, -2.0), egui::Align2::LEFT_BOTTOM, it.amount.to_string(), theme::semibold(11.5), Color32::WHITE);
                }
                resp.on_hover_text(&it.name);
            }
        });
    });
}

/// What became of an offer.
fn offer_state(state: u32) -> &'static str {
    match state {
        2 => "",
        3 => tr!("Принято", "Trade Accepted"),
        4 => tr!("Встречное предложение", "Counter Offer Made"),
        5 => tr!("Истекло", "Trade Offer Expired"),
        6 => tr!("Отменено", "Trade Offer Canceled"),
        7 => tr!("Отклонено", "Trade Declined"),
        8 => tr!("Предметы больше недоступны", "Items Now Unavailable For Trade"),
        9 => tr!("Ждет подтверждения в мобильном приложении", "Awaiting Mobile Confirmation"),
        10 => tr!("Отменено на телефоне", "Canceled By Second Factor"),
        11 => tr!("Удерживается Steam", "Trade On Hold"),
        _ => tr!("Недействительно", "Invalid"),
    }
}

/// "Trade Offers": the list on the left, the sections on the right, as on Steam.
pub fn offers_tab(ui: &mut egui::Ui, st: &crate::invent::InvState, mk: &mut MarketUi) {
    if !mk.offers_asked {
        mk.offers_asked = true;
        req(MarketCmd::Offers);
    }
    crate::econui::offer_window(ui.ctx(), mk, st);
    let old = mk.offers_page % 2 == 1;
    if old && !mk.old_asked {
        mk.old_asked = true;
        req(MarketCmd::OldOffers);
    }
    egui::ScrollArea::vertical().id_salt(("offers", mk.offers_page)).auto_shrink([false, false]).show(ui, |ui| {
        theme::centered(ui, 1000.0, |ui| {
            let all = ui.available_width();
            let side = if all > 700.0 { 240.0 } else { 180.0 };
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.vertical(|ui| {
                    ui.set_width(all - side - 14.0);
                    offers_list(ui, st, mk, old);
                });
                ui.vertical(|ui| {
                    ui.set_width(side);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    crate::econui::offer_button(ui, mk);
                    ui.add_space(12.0);
                    let n = |incoming: bool| st.trade.offers.as_ref().and_then(|o| o.as_ref().ok()).map_or(0, |o| o.iter().filter(|o| o.incoming == incoming).count());
                    for (p, t, count) in [(0u8, tr!("Входящие предложения", "Incoming Offers"), n(true)), (1, tr!("История входящих", "Incoming Offer History"), 0), (2, tr!("Отправленные", "Sent Offers"), n(false)), (3, tr!("История отправленных", "Sent Offer History"), 0)] {
                        let t = if p % 2 == 0 { trf!("{t} ({count})", "{t} ({count})") } else { t.to_string() };
                        if theme::side_item(ui, mk.offers_page == p, &t, None).clicked() {
                            mk.offers_page = p;
                        }
                    }
                    ui.add_space(12.0);
                    for (t, u) in [(tr!("Кто может предлагать мне обмен?", "Who can send me Trade Offers?"), "https://steamcommunity.com/my/tradeoffers/privacy"), (tr!("Вопросы и ответы об обмене", "Trading FAQ"), "https://help.steampowered.com/faqs/view/61F0-72B7-9A18-C70B")] {
                        if theme::side_item(ui, false, t, None).clicked() {
                            crate::storewin::ask(crate::storewin::UiReq::Link(u.into()));
                        }
                    }
                });
            });
            ui.add_space(20.0);
        });
    });
}

fn offers_list(ui: &mut egui::Ui, st: &crate::invent::InvState, mk: &mut MarketUi, old: bool) {
    if let Some(msg) = &st.trade.msg {
        ui.label(egui::RichText::new(msg).color(theme::WARN));
    }
    let offers = match if old { &st.trade.old_offers } else { &st.trade.offers } {
        None => {
            crate::spin::spinner(ui);
            return;
        }
        Some(Err(e)) => return theme::empty(ui, theme::icon_box, tr!("Не удалось загрузить обмены", "Could not load trades"), e),
        Some(Ok(o)) => o,
    };
    let incoming = mk.offers_page < 2;
    let list: Vec<_> = offers.iter().filter(|o| o.incoming == incoming).collect();
    if list.is_empty() {
        egui::Frame::none().fill(Color32::from_black_alpha(80)).inner_margin(egui::Margin::symmetric(20.0, 60.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                let (t, s) = match (incoming, old) {
                    (true, false) => (tr!("Сейчас входящих предложений нет.", "You have no incoming trade offers at this time."), tr!("Друзья могут прислать предложение: его можно принять, отклонить или изменить.", "Friends can send you trade offers which you can accept, decline, or counter.")),
                    (false, false) => (tr!("Вы ничего не предлагаете.", "You have not sent any active trade offers."), ""),
                    _ => (tr!("История пуста.", "No past offers."), ""),
                };
                ui.label(egui::RichText::new(t).size(18.0).color(theme::TEXT));
                if !s.is_empty() {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(s).size(13.0).color(theme::WEAK));
                }
            });
        });
    }
    for o in list {
        egui::Frame::none().fill(Color32::from_black_alpha(80)).inner_margin(egui::Margin::same(14.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal(|ui| {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(38.0, 38.0), egui::Sense::click());
                crate::looks::person(ui, r, o.partner, &o.avatar);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    crate::storewin::ask(crate::storewin::UiReq::Person(o.partner));
                }
                let name = if o.name.is_empty() { crate::social::unknown_name() } else { o.name.clone() };
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let t = if o.incoming { trf!("{name} предлагает вам обмен:", "{name} offered you a trade:") } else { trf!("Вы предложили обмен: {name}", "You offered {name} a trade:") };
                    ui.label(egui::RichText::new(crate::richtext::fix(ui, &t)).font(theme::semibold(14.0)).color(Color32::WHITE));
                    let when = if o.time > 0 { crate::comments::date(o.time) } else { String::new() };
                    ui.label(egui::RichText::new([offer_state(o.state), &when].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("  ·  ")).size(12.0).color(if matches!(o.state, 9 | 11) { theme::WARN } else { theme::WEAK }));
                });
            });
            if !o.message.is_empty() {
                egui::Frame::none().fill(Color32::from_white_alpha(10)).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &o.message)).size(13.0).color(theme::TEXT)).wrap()));
            }
            let (get, give) = if o.incoming { (tr!("Вы получите:", "You will receive:"), tr!("Взамен на:", "For your:")) } else { (tr!("Вы просите:", "For their:"), tr!("Вы отдаете:", "You offer:")) };
            offer_items(ui, get, &o.get);
            offer_items(ui, give, &o.give);
            if !old {
                offer_buttons(ui, mk, o);
            }
        });
        ui.add_space(8.0);
    }
}

fn offer_buttons(ui: &mut egui::Ui, mk: &mut MarketUi, o: &crate::trade::Offer) {
    ui.horizontal(|ui| match mk.offer_confirm.clone() {
        Some((id, act)) if id == o.id => {
            ui.label(match act {
                0 => tr!("Принять обмен? Предметы перейдут после подтверждения в мобильном приложении.", "Accept the trade? The items move after confirmation in the mobile app."),
                1 => tr!("Отклонить обмен?", "Decline the trade?"),
                _ => tr!("Отменить свое предложение?", "Cancel your offer?"),
            });
            if theme::accent_button(ui, tr!("Да", "Yes")).clicked() {
                req(MarketCmd::Offer { id: o.id.clone(), partner: o.partner, act });
                mk.offer_confirm = None;
            }
            if ui.button(tr!("Нет", "No")).clicked() {
                mk.offer_confirm = None;
            }
        }
        _ => {
            // Each asks once more; without the experimental features - about them first.
            let mut button = |ui: &mut egui::Ui, t: &str, act: u8| {
                if crate::exp::clicked(&ui.button(t), t) {
                    mk.offer_confirm = Some((o.id.clone(), act));
                }
            };
            if o.incoming {
                if o.state == 2 {
                    button(ui, tr!("Принять обмен", "Accept Trade"), 0);
                }
                button(ui, tr!("Отклонить", "Decline Trade"), 1);
            } else {
                button(ui, tr!("Отменить предложение", "Cancel Trade Offer"), 2);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::parse_money;

    #[test]
    fn strict_price() {
        assert_eq!(parse_money("12"), Some(1200));
        assert_eq!(parse_money(" 12,5 "), Some(1250));
        assert_eq!(parse_money("0.99"), Some(99));
        assert_eq!(parse_money(",5"), Some(50));
        for bad in ["", "0", "0,00", "1.2.3", "12,345", "12,", "10р", "-5", "1 000", "abc", "1e3"] {
            assert_eq!(parse_money(bad), None, "{bad}");
        }
    }
}
