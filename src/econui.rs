//! Inventory UI for economy.rs: "Buy now" and "Place a buy order" on items and market search
//! results, "Turn into gems", "Open booster", the "Gems and gifts" tab (booster creator, pending
//! gifts, opened cards) and "New trade offer". Everything that spends something asks first with the
//! exact amounts and is experimental (exp.rs).

use crate::economy::{Asset, BoosterChoice, BoosterGame, EconCmd};
use crate::trade::MarketCmd;
use eframe::egui;

fn req(c: EconCmd) {
    crate::tradeui::MARKET_REQ.lock().unwrap().push(MarketCmd::Econ(c));
}

#[derive(Clone)]
pub struct OrderDlg {
    appid: u32,
    hash: String,
    name: String,
    price_text: String,
    quantity: u64,
}

#[derive(Clone, Default)]
pub struct OfferDlg {
    target: String,
    /// (SteamID64, trade token) once the target is understood.
    partner: Option<(u64, String)>,
    appid: u32,
    ctx: u32,
    give: std::collections::BTreeSet<String>,
    get: std::collections::BTreeSet<String>,
    message: String,
    confirm: bool,
    filter: String,
}

#[derive(Default)]
pub struct EconUi {
    buy: Option<(u32, String, String)>,
    /// The listing chosen from the list; None - the cheapest one.
    lot: Option<crate::economy::Listing>,
    order: Option<OrderDlg>,
    grind: Option<(u32, u32, String, String)>,
    open_booster: Option<(u32, String, String)>,
    make: Option<(BoosterGame, u8)>,
    /// (id, accept, to library, sender, name).
    gift: Option<(u64, bool, bool, u64, String)>,
    pub offer: Option<OfferDlg>,
    boosters_asked: bool,
    gifts_asked: bool,
    show_cards: bool,
    booster_filter: String,
    partner_asked: std::collections::HashSet<(u64, u32, u32)>,
    inv_wanted: Option<(u32, u32)>,
}

fn ask_info(st: &crate::invent::InvState) {
    if st.trade.econ.info.is_none() {
        req(EconCmd::BillingInfo);
    }
}

/// Currency of the sums in these dialogs: the wallet's, as the purchase details say it.
fn cur(st: &crate::invent::InvState) -> u32 {
    match &st.trade.econ.info {
        Some(Ok(i)) if i.wallet_currency > 0 => i.wallet_currency as u32,
        _ => crate::invent::wallet_currency(st),
    }
}

/// Buttons under an item of the own inventory: buy another one, buy order, gems, open a booster.
pub fn item_actions(ui: &mut egui::Ui, mk: &mut crate::tradeui::MarketUi, st: &crate::invent::InvState, appid: u32, ctx: u32, it: &steam::steam_client::InventoryItem) {
    let e = &mut mk.econ;
    if it.marketable && !it.market_hash_name.is_empty() {
        ui.horizontal_wrapped(|ui| {
            if crate::exp::small_button(ui, tr!("Купить такой же...", "Buy one more...")).clicked() {
                ask_info(st);
                req(EconCmd::Listing { appid, hash: it.market_hash_name.clone(), name: it.name.clone() });
                e.buy = Some((appid, it.market_hash_name.clone(), it.name.clone()));
            }
            if crate::exp::small_button(ui, tr!("Заявка на покупку...", "Buy order...")).clicked() {
                ask_info(st);
                e.order = Some(OrderDlg { appid, hash: it.market_hash_name.clone(), name: it.name.clone(), price_text: String::new(), quantity: 1 });
            }
        });
    }
    if appid == 753 && it.can_grind && it.market_fee_app > 0
        && crate::exp::small_button(ui, tr!("Превратить в самоцветы...", "Turn into gems...")).clicked() {
            req(EconCmd::GooValue { game: it.market_fee_app, ctx, asset: it.asset_id.clone() });
            e.grind = Some((it.market_fee_app, ctx, it.asset_id.clone(), it.name.clone()));
        }
    if appid == 753 && it.is_booster && it.market_fee_app > 0
        && crate::exp::small_button(ui, tr!("Открыть набор...", "Open the pack...")).clicked() {
            e.open_booster = Some((it.market_fee_app, it.asset_id.clone(), it.name.clone()));
        }
}

impl EconUi {
    /// "Buy...": the window with the cheapest listing.
    pub fn ask_buy(&mut self, st: &crate::invent::InvState, appid: u32, hash: &str, name: &str) {
        ask_info(st);
        req(EconCmd::Listing { appid, hash: hash.to_string(), name: name.to_string() });
        self.lot = None;
        self.buy = Some((appid, hash.to_string(), name.to_string()));
    }

    /// "Buy..." on a listing of the list: exactly this one.
    pub fn ask_buy_unit(&mut self, st: &crate::invent::InvState, lot: &crate::economy::Listing) {
        ask_info(st);
        self.lot = Some(lot.clone());
        self.buy = Some((lot.appid, lot.hash.clone(), lot.name.clone()));
    }

    /// "Place an order..." with this price to begin from.
    pub fn ask_order(&mut self, st: &crate::invent::InvState, appid: u32, hash: &str, name: &str, price: i64) {
        ask_info(st);
        let price_text = if price > 0 { format!("{}.{:02}", price / 100, price % 100) } else { String::new() };
        self.order = Some(OrderDlg { appid, hash: hash.to_string(), name: name.to_string(), price_text, quantity: 1 });
    }
}

fn window(title: &str) -> crate::theme::Win {
    crate::theme::win(title.to_string(), 440.0)
}

fn wallet_line(ui: &mut egui::Ui, st: &crate::invent::InvState) -> Option<crate::economy::PurchaseInfo> {
    match &st.trade.econ.info {
        None => {
            ui.horizontal(|ui| {
                crate::spin::spinner(ui);
                ui.weak(tr!("Узнаю кошелек...", "Checking the wallet..."));
            });
            None
        }
        Some(Err(e)) => {
            ui.colored_label(crate::theme::ERROR, e);
            None
        }
        Some(Ok(i)) if i.requires_billing => {
            ui.colored_label(crate::theme::WARN, tr!("Steam просит указать платежный адрес: сделайте первую покупку на сайте Steam.", "Steam asks for a billing address: make the first purchase on the Steam website."));
            None
        }
        Some(Ok(i)) => {
            ui.label(trf!("В кошельке: {}", "In the wallet: {}", crate::invent::money(i.wallet_balance, i.wallet_currency as u32)));
            Some(i.clone())
        }
    }
}

/// All dialogs of this module (drawn every frame of the inventory page).
pub fn windows(ctx: &egui::Context, mk: &mut crate::tradeui::MarketUi, st: &crate::invent::InvState) {
    let e = &mut mk.econ;
    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let busy = st.trade.busy;
    let m = |c: i64| crate::invent::money(c, cur(st));

    // The purchase dialog is closed by now: this says why nothing has happened yet.
    if st.trade.econ.waiting_phone {
        window(tr!("Ждем подтверждения", "Waiting for your approval")).show(ctx, |ui| {
            ui.horizontal(|ui| {
                crate::spin::spinner(ui);
                ui.label(tr!("Подтвердите покупку в мобильном приложении Steam (Подтверждения).", "Approve the purchase in the Steam Mobile app (Confirmations)."));
            });
            ui.weak(tr!("Передумали - отклоните ее там. Окно закроется само.", "Changed your mind - deny it there. This window closes by itself."));
        });
    }

    if let Some((appid, hash, name)) = e.buy.clone() {
        let mut keep = !esc;
        window(tr!("Купить на площадке", "Buy on the market")).show(ctx, |ui| {
            ui.strong(&name);
            let info = wallet_line(ui, st);
            let lot = e.lot.clone().map(Ok);
            let chosen = lot.is_some();
            match lot.as_ref().or_else(|| st.trade.econ.listings.get(&(appid, hash.clone()))) {
                None => {
                    crate::spin::spinner(ui);
                }
                Some(Err(err)) => {
                    ui.colored_label(crate::theme::ERROR, err);
                }
                Some(Ok(l)) => {
                    let tax = info.as_ref().map(|i| i.tax_percent).unwrap_or(0.0);
                    let c = l.cost(tax);
                    let m = |c: i64| crate::invent::money(c, if l.currency > 0 { l.currency as u32 } else { cur(st) });
                    ui.label(if chosen {
                        trf!("Выбранный лот: {} (продавец получит {}, комиссия {})", "Chosen listing: {} (the seller gets {}, fee {})", m(c.total as i64), m(c.subtotal as i64), m((c.fee + c.tax) as i64))
                    } else {
                        trf!("Самый дешевый лот: {} (продавец получит {}, комиссия {})", "Cheapest listing: {} (the seller gets {}, fee {})", m(c.total as i64), m(c.subtotal as i64), m((c.fee + c.tax) as i64))
                    });
                    if let Some(i) = &info {
                        let enough = i.wallet_balance >= c.total as i64;
                        if !enough {
                            ui.colored_label(crate::theme::ERROR, tr!("В кошельке не хватает денег.", "Not enough money in the wallet."));
                        }

                        ui.weak(tr!("Деньги спишутся с кошелька Steam сразу. Вернуть покупку на площадке нельзя.", "The money is taken from the Steam wallet at once. Market purchases cannot be refunded."));
                        crate::theme::dialog_buttons(ui, |ui| {
                            if ui.add_enabled(enough && !busy, egui::Button::new(trf!("Купить за {}", "Buy for {}", m(c.total as i64)))).clicked() {
                                req(EconCmd::BuyListing { listing: l.clone(), info: i.clone() });
                                keep = false;
                            }
                            if ui.button(tr!("Отмена", "Cancel")).clicked() {
                                keep = false;
                            }
                        });
                        return;
                    }
                }
            }
            if ui.button(tr!("Закрыть", "Close")).clicked() {
                keep = false;
            }
        });
        if !keep {
            e.buy = None;
            e.lot = None;
        }
    }

    if let Some(mut d) = e.order.take() {
        let mut keep = !esc;
        window(tr!("Заявка на покупку", "Buy order")).show(ctx, |ui| {
            ui.strong(&d.name);
            let info = wallet_line(ui, st);
            ui.horizontal(|ui| {
                ui.label(tr!("Цена за штуку (с комиссией):", "Price per item (with fees):"));
                ui.add(egui::TextEdit::singleline(&mut d.price_text).desired_width(80.0));
            });
            ui.horizontal(|ui| {
                ui.label(tr!("Сколько штук:", "Quantity:"));
                ui.add(egui::DragValue::new(&mut d.quantity).range(1..=1000));
            });
            let price = crate::tradeui::parse_money(&d.price_text).map(|p| p as u64);
            if let (Some(i), Some(p)) = (&info, price) {
                // Past any sum Steam knows: certainly more than the wallet has.
                let total = crate::economy::order_total(p, d.quantity, i.tax_percent).map_or(i64::MAX as u64, |(items, tax)| items + tax);
                if p < i.min_order_price() {
                    ui.colored_label(crate::theme::ERROR, trf!("Слишком мало: не меньше {} за штуку.", "Too low: at least {} per item.", m(i.min_order_price() as i64)));
                } else if total == i64::MAX as u64 {
                    ui.colored_label(crate::theme::ERROR, tr!("В кошельке не хватает денег.", "Not enough money in the wallet."));
                } else if total as i64 > i.wallet_balance {
                    ui.colored_label(crate::theme::ERROR, trf!("Нужно {} в кошельке.", "You need {} in the wallet.", m(total as i64)));
                } else {
                    ui.label(trf!("Будет зарезервировано: {}", "Will be held: {}", m(total as i64)));
                    ui.weak(tr!("Steam купит предмет сам, когда кто-то выставит его по этой цене или дешевле. Заявку можно отменить на площадке, вкладка «Мои лоты».", "Steam buys the item by itself when someone lists it at this price or cheaper. The order can be cancelled on the \"My listings\" tab."));

                    if ui.add_enabled(!busy, egui::Button::new(trf!("Создать заявку на {}", "Place an order for {}", m(total as i64)))).clicked() {
                        req(EconCmd::BuyOrder { appid: d.appid, hash: d.hash.clone(), name: d.name.clone(), price: p, quantity: d.quantity, info: i.clone() });
                        keep = false;
                    }
                }
            } else if price.is_none() && !d.price_text.is_empty() {
                ui.colored_label(crate::theme::ERROR, tr!("Неверная цена: например 12,50.", "Wrong price: for example 12.50."));
            }
            if ui.button(tr!("Отмена", "Cancel")).clicked() {
                keep = false;
            }
        });
        if keep {
            e.order = Some(d);
        }
    }

    if let Some((game, cx, asset, name)) = e.grind.clone() {
        let mut keep = !esc;
        window(tr!("Превратить в самоцветы", "Turn into gems")).show(ctx, |ui| {
            ui.strong(&name);
            match st.trade.econ.goo.get(&asset) {
                None => {
                    crate::spin::spinner(ui);
                }
                Some(Err(err)) => {
                    ui.colored_label(crate::theme::ERROR, err);
                }
                Some(Ok(n)) => {
                    ui.label(trf!("Вы получите {n} самоцветов.", "You get {n} gems."));
                    ui.colored_label(crate::theme::WARN, tr!("Предмет исчезнет навсегда, вернуть его нельзя.", "The item is gone for good, it cannot be undone."));
                    if ui.add_enabled(!busy, egui::Button::new(trf!("Превратить в {n} самоцветов", "Turn into {n} gems"))).clicked() {
                        req(EconCmd::Grind { game, ctx: cx, asset: asset.clone(), expected: *n, name: name.clone() });
                        keep = false;
                    }
                }
            }
            if ui.button(tr!("Отмена", "Cancel")).clicked() {
                keep = false;
            }
        });
        if !keep {
            e.grind = None;
        }
    }

    if let Some((game, asset, name)) = e.open_booster.clone() {
        let mut keep = !esc;
        window(tr!("Открыть набор карточек", "Open the booster pack")).show(ctx, |ui| {
            ui.strong(&name);
            ui.label(tr!("Набор исчезнет, вместо него в инвентаре появятся 3 карточки.", "The pack goes away, 3 cards appear in the inventory instead."));
            crate::theme::dialog_buttons(ui, |ui| {
                if ui.add_enabled(!busy, crate::theme::main_button(tr!("Открыть", "Open"))).clicked() {
                    req(EconCmd::OpenBooster { game, asset: asset.clone() });
                    e.show_cards = true;
                    keep = false;
                }
                if ui.button(tr!("Отмена", "Cancel")).clicked() {
                    keep = false;
                }
            });
        });
        if !keep {
            e.open_booster = None;
        }
    }

    if e.show_cards {
        let mut keep = !esc;
        window(tr!("Из набора выпали", "Cards from the pack")).show(ctx, |ui| {
            match &st.trade.econ.opened {
                None => {
                    crate::spin::spinner(ui);
                }
                Some(Err(err)) => {
                    ui.colored_label(crate::theme::ERROR, err);
                }
                Some(Ok(cards)) => {
                    ui.horizontal(|ui| {
                        for c in cards {
                            ui.vertical(|ui| {
                                ui.add(egui::Image::new(c.image.as_str()).fit_to_exact_size(egui::vec2(96.0, 112.0)));
                                let t = if c.foil { trf!("{} (металлическая)", "{} (foil)", c.name) } else { c.name.clone() };
                                ui.label(egui::RichText::new(t).size(12.0));
                            });
                        }
                    });
                }
            }
            if ui.button(tr!("Закрыть", "Close")).clicked() {
                keep = false;
            }
        });
        if !keep {
            e.show_cards = false;
        }
    }

    if let Some((g, pref)) = e.make.clone() {
        let mut keep = !esc;
        window(tr!("Создать набор карточек", "Make a booster pack")).show(ctx, |ui| {
            ui.strong(&g.name);
            ui.label(trf!("Стоимость: {} самоцветов.", "Cost: {} gems.", g.gems));
            ui.weak(tr!("Набор появится в инвентаре Steam. Для одной игры набор можно создавать раз в сутки.", "The pack appears in the Steam inventory. One pack per game a day."));
            crate::theme::dialog_buttons(ui, |ui| {
                if ui.add_enabled(!busy, egui::Button::new(trf!("Создать за {} самоцветов", "Make for {} gems", g.gems))).clicked() {
                    req(EconCmd::MakeBooster { appid: g.appid, series: g.series, preference: pref, name: g.name.clone() });
                    keep = false;
                }
                if ui.button(tr!("Отмена", "Cancel")).clicked() {
                    keep = false;
                }
            });
        });
        if !keep {
            e.make = None;
        }
    }

    if let Some((id, accept, to_library, sender, name)) = e.gift.clone() {
        let mut keep = !esc;
        window(tr!("Подарок", "Gift")).show(ctx, |ui| {
            ui.strong(&name);
            ui.label(match (accept, to_library) {
                (true, true) => tr!("Добавить в библиотеку?", "Add it to the library?"),
                (true, false) => tr!("Принять и оставить в инвентаре?", "Accept and keep it in the inventory?"),
                _ => tr!("Отклонить подарок? Отправитель получит деньги обратно.", "Decline the gift? The sender gets a refund."),
            });
            crate::theme::dialog_buttons(ui, |ui| {
                if ui.add_enabled(!busy, crate::theme::main_button(tr!("Да", "Yes"))).clicked() {
                    req(EconCmd::AnswerGift { id, accept, to_library, sender });
                    keep = false;
                }
                if ui.button(tr!("Нет", "No")).clicked() {
                    keep = false;
                }
            });
        });
        if !keep {
            e.gift = None;
        }
    }
}

/// The "Gems and gifts" tab: pending gifts, booster pack creator.
pub fn extras_tab(ui: &mut egui::Ui, mk: &mut crate::tradeui::MarketUi, st: &crate::invent::InvState) {
    let e = &mut mk.econ;
    if !e.gifts_asked {
        e.gifts_asked = true;
        req(EconCmd::Gifts);
    }
    if !e.boosters_asked {
        e.boosters_asked = true;
        req(EconCmd::Boosters);
    }
    egui::CentralPanel::default().show_inside(ui, |ui| {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if let Some(msg) = &st.trade.msg {
                ui.label(egui::RichText::new(msg).color(crate::theme::WARN));
            }
            crate::theme::caps_title(ui, tr!("Подарки в ожидании", "Pending gifts"), None);
            match &st.trade.econ.gifts {
                None => {
                    crate::spin::spinner(ui);
                }
                Some(Err(err)) => {
                    ui.weak(err);
                }
                Some(Ok(g)) if g.is_empty() => {
                    ui.weak(tr!("Подарков, ждущих ответа, нет.", "No gifts are waiting for an answer."));
                }
                Some(Ok(g)) => {
                    for x in g {
                        ui.horizontal(|ui| {
                            if !x.image.is_empty() {
                                ui.add(egui::Image::new(x.image.as_str()).fit_to_exact_size(egui::vec2(92.0, 43.0)));
                            }
                            ui.vertical(|ui| {
                                ui.strong(if x.name.is_empty() { tr!("Подарок", "Gift") } else { &x.name });
                                if !x.sender_name.is_empty() {
                                    ui.weak(trf!("От: {}", "From: {}", x.sender_name));
                                }
                                if !x.message.is_empty() {
                                    ui.label(format!("«{}»", x.message));
                                }
                                ui.horizontal(|ui| {
                                    let name = if x.name.is_empty() { tr!("Подарок", "Gift").to_string() } else { x.name.clone() };
                                    if x.can_add_to_library && crate::exp::small_button(ui, tr!("В библиотеку", "Add to library")).clicked() {
                                        e.gift = Some((x.id, true, true, x.sender, name.clone()));
                                    }
                                    if x.can_keep_in_inventory && crate::exp::small_button(ui, tr!("Оставить в инвентаре", "Keep in inventory")).clicked() {
                                        e.gift = Some((x.id, true, false, x.sender, name.clone()));
                                    }
                                    if crate::exp::small_button(ui, tr!("Отклонить", "Decline")).clicked() {
                                        e.gift = Some((x.id, false, false, x.sender, name));
                                    }
                                });
                            });
                        });
                        ui.add_space(4.0);
                    }
                }
            }
            ui.add_space(10.0);
            crate::theme::caps_title(ui, tr!("Создание наборов карточек", "Booster pack creator"), None);
            match &st.trade.econ.boosters {
                None => {
                    crate::spin::spinner(ui);
                }
                Some(Err(err)) => {
                    ui.weak(err);
                }
                Some(Ok(b)) => {
                    ui.label(trf!(
                        "Самоцветов: {} (для обмена {}, без обмена {})",
                        "Gems: {} (tradable {}, untradable {})",
                        b.gems,
                        b.tradable_gems,
                        b.untradable_gems
                    ));
                    if b.games.is_empty() {
                        ui.weak(tr!("Нет игр, для которых можно создать набор.", "No games to make a pack for."));
                    }
                    crate::theme::search_field(ui, &mut e.booster_filter, tr!("Поиск игры", "Find a game"), 240.0);
                    let q = e.booster_filter.to_lowercase();
                    egui::Grid::new("boosters").num_columns(3).striped(true).show(ui, |ui| {
                        for g in b.games.iter().filter(|g| q.is_empty() || g.name.to_lowercase().contains(&q)).take(300) {
                            ui.label(&g.name);
                            ui.label(trf!("{} самоцв.", "{} gems", g.gems));
                            match b.choice(g) {
                                BoosterChoice::Make(p) => {
                                    if crate::exp::small_button(ui, tr!("Создать...", "Make...")).clicked() {
                                        e.make = Some((g.clone(), p));
                                    }
                                }
                                BoosterChoice::Unavailable => {
                                    ui.weak(if g.available_at.is_empty() { tr!("уже создан сегодня", "already made today").to_string() } else { trf!("можно с {}", "from {}", g.available_at) });
                                }
                                BoosterChoice::NotEnoughGems => {
                                    ui.weak(tr!("мало самоцветов", "not enough gems"));
                                }
                                BoosterChoice::UseSteam => {
                                    if ui.small_button(tr!("на сайте Steam", "on the Steam website")).clicked() {
                                        crate::util::open_url(ui.ctx(), format!("https://steamcommunity.com/tradingcards/boostercreator/#{}", g.appid));
                                    }
                                }
                            }
                            ui.end_row();
                        }
                    });
                }
            }
        });
    });
}

/// Partner sections to choose from (game, inventory section).
const GAMES: [(u32, u32, &str); 4] = [(753, 6, "Steam"), (730, 2, "Counter-Strike 2"), (440, 2, "Team Fortress 2"), (570, 2, "Dota 2")];

/// "New trade offer" button (on the Trades tab).
pub fn offer_button(ui: &mut egui::Ui, mk: &mut crate::tradeui::MarketUi) {
    if crate::exp::button(ui, tr!("Новое предложение обмена...", "New trade offer...")).clicked() {
        mk.econ.offer = Some(OfferDlg { appid: 753, ctx: 6, ..Default::default() });
    }
}

/// The offer window for this friend.
pub fn offer_to(mk: &mut crate::tradeui::MarketUi, friend: u64) {
    if crate::exp::on() {
        mk.econ.offer = Some(OfferDlg { appid: 753, ctx: 6, target: friend.to_string(), partner: Some((friend, String::new())), ..Default::default() });
    } else {
        crate::exp::ask(tr!("Новое предложение обмена", "New trade offer"));
    }
}

/// Own inventory section the offer window needs (the inventory page loads it).
pub fn wanted_inventory(mk: &mut crate::tradeui::MarketUi) -> Option<(u32, u32)> {
    mk.econ.inv_wanted.take()
}

pub fn offer_window(ctx: &egui::Context, mk: &mut crate::tradeui::MarketUi, st: &crate::invent::InvState) {
    let e = &mut mk.econ;
    let Some(mut d) = e.offer.take() else { return };
    let mut keep = !ctx.input(|i| i.key_pressed(egui::Key::Escape));
    crate::theme::win(tr!("Новое предложение обмена", "New trade offer"), 720.0)
        .show(ctx, |ui| {
            ui.label(tr!(
                "Ссылка на обмен (Steam -> Инвентарь -> Предложения обмена -> Кто может отправлять мне предложения) или SteamID друга:",
                "Trade URL (Steam -> Inventory -> Trade offers -> Who can send me trade offers) or a friend's SteamID:"
            ));
            if ui.add(egui::TextEdit::singleline(&mut d.target).desired_width(f32::INFINITY)).changed() {
                d.partner = crate::economy::parse_trade_url(&d.target).or_else(|| crate::social::parse_friend_input(&d.target).ok().map(|id| (id, String::new())));
                d.get.clear();
                d.confirm = false;
            }
            let Some((partner, token)) = d.partner.clone() else {
                if !d.target.trim().is_empty() {
                    ui.colored_label(crate::theme::ERROR, tr!("Не похоже на ссылку на обмен или SteamID.", "This does not look like a trade URL or a SteamID."));
                }
                if ui.button(tr!("Отмена", "Cancel")).clicked() {
                    keep = false;
                }
                return;
            };
            if token.is_empty() {
                ui.weak(tr!("Без ссылки на обмен предложение дойдет только до друга.", "Without a trade URL the offer reaches only a friend."));
            }
            ui.horizontal(|ui| {
                for (a, c, name) in GAMES {
                    if ui.selectable_label(d.appid == a && d.ctx == c, name).clicked() && (d.appid, d.ctx) != (a, c) {
                        d.appid = a;
                        d.ctx = c;
                        d.give.clear();
                        d.get.clear();
                        d.confirm = false;
                    }
                }
            });
            let mine = st.items.get(&(d.appid, d.ctx));
            if mine.is_none() && !st.loading.contains(&(d.appid, d.ctx)) {
                e.inv_wanted = Some((d.appid, d.ctx));
            }
            let theirs = st.trade.econ.partner_inv.get(&(partner, d.appid, d.ctx));
            if theirs.is_none() && e.partner_asked.insert((partner, d.appid, d.ctx)) {
                req(EconCmd::PartnerInventory { partner, appid: d.appid, ctx: d.ctx });
            }
            crate::theme::search_field(ui, &mut d.filter, tr!("Поиск предмета", "Find an item"), 240.0);
            let q = d.filter.to_lowercase();
            ui.columns(2, |cols| {
                cols[0].strong(tr!("Вы отдаете", "You give"));
                pick_list(&mut cols[0], "mine", mine, &mut d.give, &q);
                cols[1].strong(tr!("Вы получаете", "You get"));
                pick_list(&mut cols[1], "theirs", theirs, &mut d.get, &q);
            });
            ui.add(egui::TextEdit::singleline(&mut d.message).hint_text(tr!("Сообщение (не обязательно)", "Message (optional)")).desired_width(f32::INFINITY));
            let n = d.give.len() + d.get.len();
            let (appid, cx) = (d.appid, d.ctx);
            let to_assets = |set: &std::collections::BTreeSet<String>| -> Vec<Asset> {
                set.iter().map(|id| Asset { appid, ctx: cx, assetid: id.clone(), amount: 1 }).collect()
            };
            crate::theme::dialog_buttons(ui, |ui| {
                if d.confirm {
                    ui.colored_label(crate::theme::WARN, trf!("Отправить: отдаете {}, получаете {}?", "Send: you give {}, you get {}?", d.give.len(), d.get.len()));
                    if ui.add_enabled(!st.trade.busy, crate::theme::main_button(tr!("Отправить", "Send"))).clicked() {
                        req(EconCmd::SendOffer { partner, token: token.clone(), give: to_assets(&d.give), get: to_assets(&d.get), message: d.message.clone() });
                        keep = false;
                    }
                    if ui.button(tr!("Назад", "Back")).clicked() {
                        d.confirm = false;
                    }
                } else {
                    if ui.add_enabled(n > 0, egui::Button::new(tr!("Отправить...", "Send..."))).clicked() {
                        d.confirm = true;
                    }
                    if ui.button(tr!("Отмена", "Cancel")).clicked() {
                        keep = false;
                    }
                }
            });
            ui.weak(tr!(
                "Предметы перейдут, когда второй человек примет обмен и вы оба подтвердите его в мобильном приложении Steam.",
                "The items move when the other person accepts and you both confirm it in the Steam Mobile app."
            ));
        });
    if keep {
        e.offer = Some(d);
    }
}

fn pick_list(
    ui: &mut egui::Ui,
    id: &str,
    items: Option<&Result<Vec<steam::steam_client::InventoryItem>, String>>,
    chosen: &mut std::collections::BTreeSet<String>,
    q: &str,
) {
    match items {
        None => {
            crate::spin::spinner(ui);
        }
        Some(Err(e)) => {
            ui.weak(e);
        }
        Some(Ok(list)) => {
            let tradable: Vec<_> = list.iter().filter(|i| i.tradable && (q.is_empty() || chosen.contains(&i.asset_id) || i.name.to_lowercase().contains(q))).collect();
            if tradable.is_empty() {
                ui.weak(tr!("Нет предметов, которыми можно обменяться.", "No tradable items."));
            }
            egui::ScrollArea::vertical().id_salt(id).max_height(300.0).show(ui, |ui| {
                for it in tradable.iter().take(500) {
                    let mut on = chosen.contains(&it.asset_id);
                    if crate::theme::switch(ui, true, &mut on, &it.name).changed() {
                        if on {
                            chosen.insert(it.asset_id.clone());
                        } else {
                            chosen.remove(&it.asset_id);
                        }
                    }
                }
            });
        }
    }
}
