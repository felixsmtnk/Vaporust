//! The Steam store cart inside the program, as in the Steam client: the "Added to your cart!"
//! window, the cart page, who each game is for. Payment only on the Steam site (Vaporust never
//! enters payment details): the "Continue to payment" button.

use crate::util::{Locked as _, Shared as _};
use crate::actions::{Cart, CartLine};
use crate::net::{Cmd, NetState};
use crate::{theme, LauncherApp};
use eframe::egui;

#[derive(Default)]
pub struct CartUi {
    /// Choosing a purchase option for "Add to cart" (appid).
    pub pick: Option<u32>,
    pub asked: bool,
    /// The cart was loaded for the count on the store band.
    pub counted: bool,
    /// The copy being added is a gift for this friend (SteamID, name).
    pub gift: Option<(u64, String)>,
}

/// What was pressed in a line of the cart.
#[derive(Default)]
struct Pressed {
    cmds: Vec<Cmd>,
    open: Option<u32>,
}

/// A dark blue plate of the store pages.
fn plate<R>(ui: &mut egui::Ui, fill: egui::Color32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::none()
        .fill(fill)
        .rounding(3.0)
        .inner_margin(egui::Margin::same(10.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

const YELLOW: egui::Color32 = egui::Color32::from_rgb(214, 176, 74);

/// One line of the cart: picture, name, systems, who it is for, the price, "Add | Remove".
fn line(ui: &mut egui::Ui, l: &CartLine, net: &NetState, out: &mut Pressed) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let w = (ui.available_width() * 0.32).clamp(110.0, 178.0);
        let r = theme::game_tile(ui, egui::vec2(w, w * 215.0 / 460.0), &l.art, &l.name);
        if l.app > 0 && r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            out.open = Some(l.app);
        }
        // The price column at the right edge.
        const PRICE_W: f32 = 118.0;
        let mid = (ui.available_width() - PRICE_W - 12.0).max(100.0);
        ui.allocate_ui_with_layout(egui::vec2(mid, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(mid);
            ui.spacing_mut().item_spacing.y = 4.0;
            let name = crate::richtext::fix(ui, &l.name);
            ui.add(egui::Label::new(egui::RichText::new(name).font(theme::semibold(14.5)).color(egui::Color32::WHITE)).wrap().selectable(false));
            if !l.valid {
                ui.label(egui::RichText::new(tr!("Сейчас не продается", "No longer available")).size(12.0).color(theme::ERROR));
            } else if l.changed() {
                ui.label(egui::RichText::new(tr!("Цена этого товара изменилась", "The price of this item has changed")).size(12.0).color(YELLOW))
                    .on_hover_text(trf!("При добавлении: {}", "When added: {}", l.added));
            }
            theme::os_signs(ui, l.os, theme::WEAK);
            // Who it is for: 0 - the account, 1 - the account privately, 2 - a gift.
            let mine = tr!("Для моего аккаунта", "For my account");
            let quiet = tr!("Для моего аккаунта: скрыто", "For my account: private");
            let gift = tr!("Это подарок", "This is a gift");
            let now: u8 = if l.gift || l.gift_to != 0 { 2 } else if l.private { 1 } else { 0 };
            let mut pick = now;
            let shown = if l.gift_to != 0 {
                // The friend by account number (the low half of the SteamID).
                let who = net.roster.reading().values().find(|f| (f.steam_id & 0xFFFF_FFFF) as u32 == l.gift_to).and_then(|f| f.persona_name.clone());
                trf!("Подарок: {}", "Gift: {}", who.unwrap_or_else(|| tr!("друг", "a friend").into()))
            } else {
                [mine, quiet, gift][now as usize].to_string()
            };
            egui::ComboBox::from_id_salt(("cart_for", l.line_id)).selected_text(egui::RichText::new(shown).size(12.5)).width(mid.min(190.0)).truncate().show_ui(ui, |ui| {
                theme::wrap_for(ui, 240.0);
                ui.selectable_value(&mut pick, 0, mine);
                ui.selectable_value(&mut pick, 1, quiet).on_hover_text(tr!("Друзья не увидят эту игру у вас: ни в библиотеке, ни в активности", "Friends will not see this game: neither in your library nor in your activity"));
                ui.selectable_value(&mut pick, 2, gift).on_hover_text(tr!("Кому подарить, Steam спросит при оплате", "Steam asks who the gift is for at checkout"));
            });
            if pick != now {
                out.cmds.push(Cmd::CartFor { line: l.line_id, private: pick == 1, gift: pick == 2 });
            }
        });
        ui.allocate_ui_with_layout(egui::vec2(PRICE_W, 0.0), egui::Layout::top_down(egui::Align::Max), |ui| {
            ui.set_width(PRICE_W);
            let price = if l.now.is_empty() { &l.added } else { &l.now };
            let (r, _) = ui.allocate_exact_size(egui::vec2(PRICE_W, 32.0), egui::Sense::hover());
            if !price.is_empty() {
                theme::price_plate(ui.painter(), r.right_bottom(), l.off as i32, &l.old, price);
            }
            ui.add_space(6.0);
            ui.allocate_ui_with_layout(egui::vec2(PRICE_W, 18.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if link(ui, tr!("Убрать", "Remove")) {
                    out.cmds.push(Cmd::CartRemove(vec![l.line_id]));
                }
                ui.label(egui::RichText::new("|").size(12.0).color(theme::DIM));
                if link(ui, tr!("Еще", "Add")) {
                    let bundle = l.packageid == 0;
                    out.cmds.push(Cmd::CartAdd { pkg: if bundle { l.bundleid } else { l.packageid }, gift_to: None, bundle });
                }
            });
        });
    });
}

/// A small grey underlined link.
fn link(ui: &mut egui::Ui, text: &str) -> bool {
    let g = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(12.0), theme::WEAK);
    let (r, resp) = ui.allocate_exact_size(g.size(), egui::Sense::click());
    let c = if resp.hovered() { egui::Color32::WHITE } else { theme::WEAK };
    ui.painter().galley_with_override_text_color(r.min, g, c);
    ui.painter().hline(r.x_range(), r.bottom() - 0.5, egui::Stroke::new(1.0_f32, c));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn count(n: usize) -> String {
    trf!("Ваша корзина (товаров: {n})", "Your shopping cart (items: {n})")
}

impl LauncherApp {
    pub(crate) fn open_cart(&mut self) {
        self.close_extras(crate::View::Cart);
        self.view = crate::View::Cart;
        self.cart_ui.asked = false;
    }

    /// Carries out what was pressed in the lines.
    fn cart_pressed(&mut self, out: Pressed) {
        for c in out.cmds {
            let _ = self.tx.send(c);
        }
        if let Some(a) = out.open {
            self.open_store(Some(a), false);
        }
    }

    pub(crate) fn cart_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        if !self.cart_ui.asked {
            self.cart_ui.asked = true;
            let _ = self.tx.send(Cmd::CartLoad);
        }
        let mut out = Pressed::default();
        let mut go_store = false;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 960.0, |ui| {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    if theme::text_link(ui, tr!("Магазин", "Home")).clicked() {
                        go_store = true;
                    }
                    ui.label(egui::RichText::new(tr!("> Корзина", "> Your shopping cart")).size(12.5).color(theme::WEAK));
                });
                let cart = match &net.cart {
                    None => {
                        crate::spin::spinner(ui);
                        return;
                    }
                    Some(Err(e)) => {
                        ui.add_space(8.0);
                        plate(ui, egui::Color32::from_black_alpha(80), |ui| {
                            ui.label(trf!("Не удалось загрузить корзину: {e}", "Could not load the cart: {e}"));
                            if ui.button(tr!("Повторить", "Try again")).clicked() {
                                out.cmds.push(Cmd::CartLoad);
                            }
                        });
                        return;
                    }
                    Some(Ok(c)) => c.clone(),
                };
                if cart.lines.is_empty() {
                    theme::empty(
                        ui,
                        theme::icon_cart,
                        tr!("Ваша корзина пуста", "Your cart is empty"),
                        tr!("Положить игру - кнопка «В корзину» на ее странице в магазине.", "To add a game, use the \"Add to cart\" button on its store page."),
                    );
                    ui.vertical_centered(|ui| go_store |= theme::accent_button(ui, tr!("Перейти в магазин", "Browse the store")).clicked());
                } else {
                    ui.label(egui::RichText::new(count(cart.lines.len())).font(theme::semibold(24.0)).color(egui::Color32::WHITE));
                    ui.add_space(4.0);
                    if cart.lines.iter().any(CartLine::changed) {
                        plate(ui, egui::Color32::from_rgb(74, 63, 32), |ui| {
                            ui.label(
                                egui::RichText::new(tr!(
                                    "Цена одного или нескольких товаров изменилась с того времени, как вы положили их в корзину.",
                                    "Note: one or more of the items below have changed in price since you added them to your cart."
                                ))
                                .size(12.5)
                                .color(egui::Color32::from_rgb(236, 216, 160)),
                            );
                        });
                        ui.add_space(4.0);
                    }
                    let w = ui.available_width();
                    let side = 270.0;
                    if w > 720.0 {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 16.0;
                            ui.vertical(|ui| {
                                ui.set_width(w - side - 16.0);
                                ui.spacing_mut().item_spacing.x = 8.0;
                                go_store |= lines(ui, &cart, net, &mut out);
                            });
                            ui.vertical(|ui| {
                                ui.set_width(side);
                                ui.spacing_mut().item_spacing.x = 8.0;
                                total(ui, &cart, net, &mut out);
                            });
                        });
                    } else {
                        go_store |= lines(ui, &cart, net, &mut out);
                        ui.add_space(8.0);
                        total(ui, &cart, net, &mut out);
                    }
                }
                // Games like the first one of the cart, as "Recommendations for you" in Steam.
                let shared = net.store.clone();
                let st = shared.locked();
                let first = cart.lines.iter().map(|l| l.app).find(|a| *a > 0);
                if let Some(app) = crate::storewin::recommended(ui, first, &st, net, &mut out.cmds) {
                    out.open = Some(app);
                }
                ui.add_space(20.0);
            });
        });
        self.cart_pressed(out);
        if go_store {
            self.go(crate::nav::Go::StoreTab(crate::storewin::Tab::Home), net, false);
        }
    }

    /// "Added to your cart!": the window after "Add to Cart", as in Steam.
    pub(crate) fn cart_added_dialog(&mut self, ctx: &egui::Context, net: &NetState) {
        let Some(id) = net.cart_added else { return };
        self.cart_ui.pick = None;
        let Some(Ok(cart)) = &net.cart else { return };
        let mut close = theme::esc(ctx);
        let mut to_cart = false;
        let mut out = Pressed::default();
        match cart.lines.iter().find(|l| l.line_id == id) {
            // Removed right here.
            None => close = true,
            Some(l) => theme::dialog(ctx, "cart_added", tr!("Добавлено в корзину!", "Added to your cart!"), 560.0, |ui| {
                ui.add_space(4.0);
                plate(ui, theme::BG(), |ui| line(ui, l, net, &mut out));
                theme::dialog_buttons(ui, |ui| {
                    if ui.button(tr!("Продолжить покупки", "Continue shopping")).clicked() {
                        close = true;
                    }
                    if theme::accent_button(ui, &trf!("Открыть корзину ({})", "View my cart ({})", cart.lines.len())).clicked() {
                        close = true;
                        to_cart = true;
                    }
                });
            }),
        }
        if out.open.is_some() {
            close = true;
        }
        self.cart_pressed(out);
        if close {
            self.net.locked().cart_added = None;
        }
        if to_cart {
            self.open_cart();
        }
    }

    /// "Add to cart" for a gift or a game whose offers are not known yet: choose a purchase option.
    pub(crate) fn cart_pick_dialog(&mut self, ctx: &egui::Context, net: &NetState) {
        let Some(appid) = self.cart_ui.pick else { return };
        let mut close = theme::esc(ctx); // Esc - cancel
        theme::win(tr!("В корзину", "Add to cart"), 440.0).show(ctx, |ui| {
            match net.app_packages.get(&appid) {
                None => {
                    crate::spin::spinner(ui);
                }
                Some(Err(e)) => {
                    ui.label(trf!("Не удалось узнать варианты покупки: {e}", "Could not get purchase options: {e}"));
                }
                Some(Ok(list)) if list.is_empty() => {
                    ui.label(tr!("У этой игры нет вариантов покупки для корзины.", "This game has no purchase options for the cart."));
                }
                Some(Ok(list)) => {
                    if let Some((_, name)) = &self.cart_ui.gift {
                        ui.label(egui::RichText::new(trf!("Подарок для: {name}", "A gift for: {name}")).color(theme::ACCENT()));
                    }
                    ui.label(tr!("Что положить в корзину:", "What to add to the cart:"));
                    for (pkg, name, _) in list.iter().take(8) {
                        let label = if name.is_empty() { trf!("Пакет {pkg}", "Package {pkg}") } else { name.clone() };
                        if ui.button(crate::richtext::fix(ui, &label)).clicked() {
                            let _ = self.tx.send(Cmd::CartAdd { pkg: *pkg, gift_to: self.cart_ui.gift.as_ref().map(|g| g.0), bundle: false });
                        }
                    }
                }
            }
            theme::dialog_buttons(ui, |ui| {
                if ui.button(tr!("Отмена", "Cancel")).clicked() {
                    close = true;
                }
            });
        });
        if close {
            self.cart_ui.pick = None;
        }
    }
}

fn pay(ui: &mut egui::Ui, cart: &Cart, width: f32) {
    let text = if cart.lines.iter().any(|l| l.gift && l.gift_to == 0) { tr!("Выбрать, кому подарить", "Continue to gift options") } else { tr!("Перейти к оплате", "Continue to payment") };
    if ui
        .add_sized(egui::vec2(width, 32.0), egui::Button::new(egui::RichText::new(text).font(theme::semibold(13.5)).color(egui::Color32::WHITE)).fill(theme::ACCENT()))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tr!("Оплата - на сайте Steam, он откроется в браузере: Vaporust не вводит платежные данные", "Payment is on the Steam website, it opens in the browser: Vaporust never enters payment details"))
        .clicked()
    {
        crate::util::open_url(ui.ctx(), "https://store.steampowered.com/cart/");
    }
}

/// The left column. True - "Continue shopping".
fn lines(ui: &mut egui::Ui, cart: &Cart, net: &NetState, out: &mut Pressed) -> bool {
    ui.spacing_mut().item_spacing.y = 6.0;
    for l in &cart.lines {
        plate(ui, egui::Color32::from_black_alpha(80), |ui| line(ui, l, net, out));
    }
    ui.add_space(4.0);
    let mut shop = false;
    ui.horizontal(|ui| {
        ui.scope(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(14.0, 7.0);
            shop = ui.button(tr!("Продолжить покупки", "Continue shopping")).clicked();
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if link(ui, tr!("Убрать все", "Remove all items")) {
                out.cmds.push(Cmd::CartRemove(cart.lines.iter().map(|l| l.line_id).collect()));
            }
        });
    });
    shop
}

/// The right column: country, total, payment, the developers of the games.
fn total(ui: &mut egui::Ui, cart: &Cart, net: &NetState, out: &mut Pressed) {
    let followed = net.store.locked().followed.clone();
    plate(ui, egui::Color32::from_black_alpha(80), |ui| {
        let row = |ui: &mut egui::Ui, name: &str, value: egui::RichText| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(name).color(theme::TEXT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(value));
            });
        };
        if !cart.country.is_empty() {
            let name = crate::store::COUNTRIES().iter().find(|c| c.0 == cart.country).map_or(cart.country.clone(), |c| c.1.to_string());
            row(ui, tr!("Страна", "Country"), egui::RichText::new(name).color(theme::TEXT2));
        }
        row(ui, tr!("Итого", "Estimated total"), egui::RichText::new(&cart.total).font(theme::semibold(17.0)).color(egui::Color32::WHITE));
        ui.label(egui::RichText::new(tr!("Налог, если он есть, посчитают при оплате.", "Sales tax will be calculated during checkout where applicable.")).size(11.5).color(theme::WEAK));
        ui.add_space(6.0);
        let w = ui.available_width();
        pay(ui, cart, w);
    });
    ui.add_space(6.0);
    ui.label(
        egui::RichText::new(tr!(
            "Покупка цифрового товара дает лицензию на него в Steam. Корзина общая с сайтом и клиентом Steam.",
            "A purchase of a digital product grants a license for the product on Steam. The cart is shared with the Steam website and client."
        ))
        .size(11.5)
        .color(theme::DIM),
    );
    let mut makers: Vec<&(u64, String)> = Vec::new();
    for m in cart.lines.iter().flat_map(|l| &l.makers) {
        if !makers.iter().any(|x| x.0 == m.0) {
            makers.push(m);
        }
    }
    if makers.is_empty() {
        return;
    }
    ui.add_space(8.0);
    theme::caps_title(ui, tr!("Следить за авторами", "Follow the creators"), None);
    for (id, name) in makers.into_iter().take(4) {
        plate(ui, egui::Color32::from_black_alpha(80), |ui| {
            ui.horizontal(|ui| {
                let on = followed.contains(id);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let b = crate::exp::small_button(ui, if on { tr!("Вы подписаны", "Following") } else { tr!("Подписаться", "Follow") });
                    if crate::exp::clicked(&b, tr!("подписка на автора", "following a creator")) {
                        out.cmds.push(Cmd::Store(crate::store::StoreCmd::FollowCurator(*id, !on)));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, name)).color(egui::Color32::WHITE)).truncate());
                    });
                });
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::actions::CartLine;

    #[test]
    fn price_changes() {
        let l = |added: &str, now: &str| CartLine { added: added.into(), now: now.into(), ..Default::default() }.changed();
        assert!(l("46,50 руб", "69 руб"));
        assert!(!l("69 руб", "69,00 руб"));
        assert!(!l("$1,049.99", "$1,049.99"));
        assert!(!l("46,50 руб", "49,00₴"), "different currencies");
        assert!(!l("", "49,00₴"));
    }
}
