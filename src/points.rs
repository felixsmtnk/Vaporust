//! "Steam Points": balance and the points shop (chat effects, stickers, profile frames and backgrounds).
//! Web API ILoyaltyRewardsService: GetSummary, QueryRewardItems, RedeemPoints.
//! A purchase spends points (not money) and only after confirmation.

use crate::net::{Cmd, NetState};
use crate::theme::QuietImage;
use crate::{theme, webapi, LauncherApp};
use aurelia::steam_client::SteamClient;
use eframe::egui;

/// Item kinds: (community_item_class, name).
#[allow(non_snake_case)]
pub fn CLASSES() -> [(u32, &'static str); 10] {
    [
    (12, tr!("Эффекты чата", "Chat effects")),
    (11, tr!("Стикеры", "Stickers")),
    (14, tr!("Рамки аватара", "Avatar frames")),
    (15, tr!("Анимированные аватары", "Animated avatars")),
    (3, tr!("Фоны профиля", "Profile backgrounds")),
    (13, tr!("Мини-фоны профиля", "Mini profile backgrounds")),
    (4, tr!("Смайлики", "Emoticons")),
    (8, tr!("Игровые профили", "Game profiles")),
    (16, tr!("Клавиатуры", "Keyboards")),
    (17, tr!("Заставки запуска", "Startup movies")),
]
}

#[derive(Clone, Debug, Default)]
pub struct RewardItem {
    pub defid: u64,
    pub appid: u32,
    /// Item kind (community_item_class) and its number within the game (community_item_type).
    pub class: u32,
    pub item_type: u32,
    /// Internal name (item_name), for example "Snowball".
    pub name: String,
    pub title: String,
    pub cost: u64,
    pub image: String,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub class: u32,
    pub search: String,
    pub items: Vec<RewardItem>,
    pub total: u64,
    pub cursor: Option<String>,
}

use crate::util::num;

/// Points balance.
pub async fn balance(client: &SteamClient, me: u64) -> Result<u64, String> {
    let v = webapi::get(client, "ILoyaltyRewardsService/GetSummary/v1", &[("steamid", me.to_string())]).await?;
    Ok(num(&v["summary"]["points"]))
}

fn parse_item(d: &serde_json::Value) -> Option<RewardItem> {
    let data = d.get("community_item_data")?;
    let appid = num(&d["appid"]) as u32;
    let s = |k: &str| data.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    // Which image to show: for animated items the "small" one is the animation (APNG ~1 MB), and the "large" one
    // is still (~30 KB); for emoticons the small one is only 18x18, the large one 54x54. Otherwise - the small one.
    let class = num(&d["community_item_class"]) as u32;
    let animated = data.get("animated").and_then(|a| a.as_bool()).unwrap_or(false);
    let (small, large) = (s("item_image_small"), s("item_image_large"));
    let file = if (animated || class == 4) && !large.is_empty() || small.is_empty() { large } else { small };
    let title = if s("item_title").is_empty() { s("item_name") } else { s("item_title") };
    Some(RewardItem {
        defid: num(&d["defid"]),
        appid,
        class: num(&d["community_item_class"]) as u32,
        item_type: num(&d["community_item_type"]) as u32,
        name: s("item_name"),
        title,
        cost: num(&d["point_cost"]),
        image: if file.is_empty() {
            String::new()
        } else if file.starts_with("http") {
            file
        } else {
            format!("https://shared.fastly.steamstatic.com/community_assets/images/items/{appid}/{file}")
        },
    })
}

/// Catalog page: item kind (HOME, MY_GAMES - every kind), search, next page cursor, only these games.
pub async fn query(client: &SteamClient, class: u32, search: &str, cursor: Option<&str>, games: &[u32], count: u32) -> Result<Page, String> {
    let mut p: Vec<(&str, String)> = vec![("count", count.to_string()), ("language", crate::lang::steam().to_string())];
    if class != HOME && class != MY_GAMES {
        p.push(("community_item_classes[0]", class.to_string()));
    }
    let keys: Vec<String> = (0..games.len()).map(|i| format!("appids[{i}]")).collect();
    for (k, g) in keys.iter().zip(games) {
        p.push((k.as_str(), g.to_string()));
    }
    if !search.trim().is_empty() {
        p.push(("search_term", search.trim().to_string()));
    }
    if let Some(c) = cursor {
        p.push(("cursor", c.to_string()));
    }
    let v = webapi::get(client, "ILoyaltyRewardsService/QueryRewardItems/v1", &p).await?;
    let items = v["definitions"].as_array().map(|a| a.iter().filter_map(parse_item).collect()).unwrap_or_default();
    let cursor = v.get("next_cursor").and_then(|c| c.as_str()).filter(|c| !c.is_empty()).map(String::from);
    Ok(Page { class, search: search.trim().to_string(), items, total: num(&v["total_count"]), cursor })
}

/// What the account already has: profile items (appid, kind, number) and Steam inventory items
/// (stickers, chat effects, emoticons) by name.
#[derive(Clone, Debug, Default)]
pub struct Owned {
    pub profile: std::collections::HashSet<(u32, u32, u32)>,
    pub names: std::collections::HashSet<String>,
}

impl Owned {
    pub fn has(&self, it: &RewardItem) -> bool {
        match it.class {
            4 | 11 | 12 => self.names.contains(&it.name.to_lowercase()),
            _ => self.profile.contains(&(it.appid, it.class, it.item_type)),
        }
    }

    pub fn add(&mut self, it: &RewardItem) {
        self.profile.insert((it.appid, it.class, it.item_type));
        self.names.insert(it.name.to_lowercase());
    }
}

/// Owned: IPlayerService/GetProfileItemsOwned + the Steam inventory (753/6).
pub async fn owned(client: &SteamClient) -> Result<Owned, String> {
    let v = webapi::get(client, "IPlayerService/GetProfileItemsOwned/v1", &[]).await?;
    let mut o = Owned::default();
    for arr in v.as_object().into_iter().flat_map(|m| m.values()) {
        for i in arr.as_array().into_iter().flatten() {
            o.profile.insert((num(&i["appid"]) as u32, num(&i["item_class"]) as u32, num(&i["item_type"]) as u32));
        }
    }
    let web = webapi::web_session(client).await?;
    if let Ok(items) = aurelia::steam_client::inventory_via_lang(&web, 753, 6, "english").await {
        for i in items {
            o.names.insert(i.name.to_lowercase());
        }
    }
    // The inventory has display names ("Steam Happy"), the catalog internal ones ("SteamHappy").
    if let Ok(c) = client.chat_items().await {
        o.names.extend(c.emoticons.into_iter().chain(c.stickers).chain(c.effects.unwrap_or_default()).map(|n| n.to_lowercase()));
    }
    Ok(o)
}

/// Buy an item for points.
pub async fn redeem(client: &SteamClient, defid: u64) -> Result<(), String> {
    let v = webapi::post(client, "ILoyaltyRewardsService/RedeemPoints/v1", &[("defid", defid.to_string())]).await?;
    if v.get("communityitemid").is_some() || v.get("bundle_community_item_ids").is_some() {
        Ok(())
    } else {
        Err(tr!("Steam не выдал предмет (уже есть или не хватает очков?).", "Steam did not give the item (already owned or not enough points?).").into())
    }
}

/// The kinds of the "home" shelves and of the menu that are not item kinds of Steam.
pub const HOME: u32 = 0;
pub const MY_GAMES: u32 = 1000;

fn class_icon(class: u32) -> theme::Icon {
    match class {
        12 => theme::icon_star,
        11 | 4 => theme::icon_chat,
        14 | 15 => theme::icon_person,
        8 => theme::icon_box,
        16 => theme::icon_grid,
        17 => theme::icon_play_circle,
        _ => theme::icon_picture,
    }
}

fn class_name(class: u32) -> &'static str {
    match class {
        HOME => tr!("Витрина", "Featured"),
        MY_GAMES => tr!("Из ваших игр", "From your games"),
        c => CLASSES().iter().find(|x| x.0 == c).map_or(tr!("Предмет", "Item"), |x| x.1),
    }
}

#[derive(Default)]
pub struct PointsUi {
    pub open: bool,
    pub class: u32,
    pub search: String,
    pub asked: Option<(u32, String)>,
    /// When the search text last changed: the request waits until typing stops.
    typed: Option<(String, std::time::Instant)>,
    /// The item opened to look at and buy.
    pub item: Option<RewardItem>,
}

impl LauncherApp {
    pub(crate) fn open_points(&mut self) {
        self.close_extras(crate::View::Points);
        self.points_ui.open = true;
        self.points_ui.asked = None;
        let _ = self.tx.send(Cmd::PointsBalance);
        let _ = self.tx.send(Cmd::PointsOwned);
        self.view = crate::View::Points;
    }

    /// The shop on the list of one kind (a link from the chat: effects, stickers).
    pub(crate) fn open_points_class(&mut self, class: u32) {
        self.open_points();
        self.points_ui.class = class;
        self.points_ui.search.clear();
    }

    pub(crate) fn points_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        // The most played own games, for "From your games".
        let mut played: Vec<_> = net.owned.iter().filter(|g| g.playtime_forever_minutes > 0).map(|g| (g.playtime_forever_minutes, g.app_id)).collect();
        played.sort_unstable_by(|a, b| b.cmp(a));
        let games: Vec<u32> = played.into_iter().take(40).map(|g| g.1).collect();
        let st = &mut self.points_ui;
        // A search on the storefront looks through all kinds.
        let want = (st.class, st.search.trim().to_string());
        if st.typed.as_ref().is_none_or(|t| t.0 != want.1) {
            st.typed = Some((want.1.clone(), std::time::Instant::now()));
        }
        let home = st.class == HOME && want.1.is_empty();
        if st.asked.as_ref() != Some(&want) && net.account.is_some() {
            let pause = std::time::Duration::from_millis(400);
            let typing = st.asked.as_ref().is_some_and(|a| a.1 != want.1) && st.typed.as_ref().is_some_and(|t| t.1.elapsed() < pause);
            if typing {
                ui.ctx().request_repaint_after(pause);
            } else {
                st.asked = Some(want.clone());
                if !home {
                    let _ = self.tx.send(Cmd::PointsQuery { class: want.0, search: want.1.clone(), cursor: None, games: if want.0 == MY_GAMES { games.clone() } else { Vec::new() } });
                } else if net.points_home.is_empty() {
                    let _ = self.tx.send(Cmd::PointsHome(games.clone()));
                }
            }
        }
        let page = match &net.points_page {
            Some(Ok(p)) if p.class == st.class && p.search == want.1 && !home => Some(p.clone()),
            _ => None,
        };
        let failed = net.points_page.as_ref().and_then(|p| p.as_ref().err()).filter(|_| !net.points_busy);
        let owned = net.points_owned.clone().unwrap_or_default();
        let mut more = false;
        let mut open: Option<RewardItem> = None;
        ui.add_space(10.0);
        ui.horizontal_top(|ui| {
            // ----- The menu on the left: the balance, then the kinds by groups, as in the Points Shop -----
            let h = ui.available_height();
            ui.allocate_ui_with_layout(egui::vec2(210.0, h), egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::ScrollArea::vertical().id_salt("points_menu").auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_width(202.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let (r, _) = ui.allocate_exact_size(egui::vec2(202.0, 50.0), egui::Sense::hover());
                    theme::gradient_rect(ui.painter(), r, egui::Color32::from_rgb(28, 66, 110), egui::Color32::from_rgb(20, 40, 72));
                    ui.painter().text(r.left_top() + egui::vec2(12.0, 8.0), egui::Align2::LEFT_TOP, tr!("ВАШ БАЛАНС", "YOUR BALANCE"), egui::FontId::proportional(10.5), theme::WEAK);
                    coin(ui.painter(), egui::Rect::from_center_size(r.left_bottom() + egui::vec2(20.0, -16.0), egui::vec2(16.0, 16.0)));
                    let b = net.points_balance.map_or("...".into(), crate::store::group_digits);
                    ui.painter().text(r.left_bottom() + egui::vec2(34.0, -16.0), egui::Align2::LEFT_CENTER, b, theme::semibold(17.0), egui::Color32::WHITE);
                    ui.add_space(6.0);
                    let groups: [(&str, &[u32]); 4] = [
                        (tr!("Подборки", "Featured"), &[HOME, MY_GAMES]),
                        (tr!("Профиль", "Profile"), &[15, 14, 3, 13, 8]),
                        (tr!("Чат", "Chat"), &[11, 12, 4]),
                        (tr!("Steam Deck и Big Picture", "Steam Deck and Big Picture"), &[16, 17]),
                    ];
                    for (title, list) in groups {
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new(title.to_uppercase()).size(10.5).color(theme::DIM));
                        ui.add_space(2.0);
                        for c in list {
                            let icon = match *c {
                                HOME => theme::icon_home as theme::Icon,
                                MY_GAMES => theme::icon_play_circle,
                                c => class_icon(c),
                            };
                            if theme::side_item(ui, st.class == *c, class_name(*c), Some(icon)).clicked() {
                                st.class = *c;
                            }
                        }
                    }
                    ui.add_space(12.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(tr!(
                                "Очки дают за покупки в Steam: 100 за каждый доллар. Они не сгорают.",
                                "Points are earned for purchases on Steam: 100 for every dollar. They do not expire."
                            ))
                            .size(11.5)
                            .color(theme::DIM),
                        )
                        .wrap(),
                    );
                });
            });
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                let title = if home { tr!("Магазин очков", "The Points Shop") } else { class_name(st.class) };
                theme::page_head(ui, None, title, |ui| {
                    theme::search_field(ui, &mut st.search, tr!("Название или игра", "Name or game"), (ui.available_width() * 0.5).clamp(110.0, 240.0));
                    if net.points_busy {
                        crate::spin::spinner(ui);
                    }
                });
                if home {
                    egui::ScrollArea::vertical().id_salt("points_home").auto_shrink([false, false]).show(ui, |ui| {
                        if net.points_home.is_empty() {
                            crate::spin::spinner(ui);
                        }
                        for (class, total, items) in net.points_home.iter().filter(|s| !s.2.is_empty()) {
                            let n = columns(ui).0;
                            ui.horizontal(|ui| {
                                theme::caps_title(ui, class_name(*class), None);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let all = if *class == MY_GAMES { tr!("Показать все", "See all").to_string() } else { trf!("Показать все ({})", "See all ({})", crate::store::group_digits(*total)) };
                                    if theme::text_link(ui, &all).clicked() {
                                        st.class = *class;
                                    }
                                });
                            });
                            ui.add_space(4.0);
                            grid(ui, &items[..items.len().min(n)], &owned, &mut open);
                            ui.add_space(12.0);
                        }
                    });
                    return;
                }
                let Some(page) = page.as_ref() else {
                    if let Some(e) = failed {
                        theme::empty(ui, theme::icon_info, tr!("Не удалось загрузить", "Could not load"), e);
                        ui.vertical_centered(|ui| {
                            if ui.button(tr!("Повторить", "Try again")).clicked() {
                                st.asked = None;
                            }
                        });
                    }
                    return;
                };
                if page.items.is_empty() {
                    theme::empty(ui, theme::icon_search, tr!("Ничего не найдено", "Nothing found"), tr!("Попробуйте другое слово или другой раздел.", "Try another word or another section."));
                    return;
                }
                egui::ScrollArea::vertical().id_salt(("points_list", page.class, &page.search)).auto_shrink([false, false]).show(ui, |ui| {
                    grid(ui, &page.items, &owned, &mut open);
                    if page.cursor.is_some() && (page.items.len() as u64) < page.total {
                        // The next part loads when the end of the list is near.
                        let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::hover());
                        if ui.is_rect_visible(r.expand(400.0)) && !net.points_busy {
                            more = true;
                        }
                        if net.points_busy {
                            crate::spin::spinner(ui);
                        }
                    }
                });
            });
        });
        if open.is_some() {
            st.item = open;
        }
        if more {
            if let Some(Ok(page)) = &net.points_page {
                let g = if page.class == MY_GAMES { games } else { Vec::new() };
                self.net.lock().unwrap().points_busy = true;
                let _ = self.tx.send(Cmd::PointsQuery { class: page.class, search: page.search.clone(), cursor: page.cursor.clone(), games: g });
            }
        }
    }

    /// The opened item: a large picture, the price in points, "Get".
    pub(crate) fn points_item_dialog(&mut self, ctx: &egui::Context, net: &NetState) {
        let Some(it) = self.points_ui.item.clone() else { return };
        let mut close = theme::esc(ctx);
        let have = net.points_owned.as_ref().is_some_and(|o| o.has(&it));
        let balance = net.points_balance.unwrap_or(0);
        theme::win(it.title.clone(), 460.0).show(ctx, |ui| {
            let w = ui.available_width();
            let (r, _) = ui.allocate_exact_size(egui::vec2(w, 230.0), egui::Sense::hover());
            theme::vgradient_rect(ui.painter(), r, egui::Color32::from_rgb(52, 74, 104), egui::Color32::from_rgb(22, 32, 48));
            // A frame is shown around the own avatar, as it will look in the profile.
            if it.class == 14 {
                let face = net.my_id.and_then(|me| net.profiles.get(&me)).and_then(|p| p.as_ref().ok()).and_then(|p| p.avatar_url.clone());
                if let Some(f) = face {
                    egui::Image::new(f).paint_quiet(ui, egui::Rect::from_center_size(r.center(), egui::vec2(140.0, 140.0)));
                }
            }
            picture(ui, r.shrink(12.0), &it, 640);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let (q, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                class_icon(it.class)(ui.painter(), q, theme::WEAK);
                ui.label(egui::RichText::new(class_name(it.class)).color(theme::TEXT2));
                if let Some(n) = net.app_names.get(&it.appid) {
                    ui.label(egui::RichText::new(format!("·  {n}")).color(theme::WEAK));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(crate::store::group_digits(it.cost)).font(theme::semibold(16.0)).color(egui::Color32::WHITE));
                    let (q, _) = ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                    coin(ui.painter(), q);
                });
            });
            if have {
                ui.label(egui::RichText::new(tr!("Это у вас уже есть.", "You already own this.")).color(theme::PLAY_TEXT));
            } else if it.cost > balance {
                ui.label(egui::RichText::new(trf!("Не хватает очков: {}", "Points missing: {}", crate::store::group_digits(it.cost - balance))).color(theme::WARN));
            }
            if let Some(m) = &net.points_msg {
                ui.label(m);
            }
            theme::dialog_buttons(ui, |ui| {
                if !have && ui.add_enabled(it.cost <= balance && net.points_balance.is_some(), theme::main_button(&trf!("Купить за {} очков", "Get for {} points", crate::store::group_digits(it.cost)))).clicked() {
                    let _ = self.tx.send(Cmd::PointsRedeem(it.clone()));
                }
                if ui.button(tr!("Закрыть", "Close")).clicked() {
                    close = true;
                }
            });
        });
        if close {
            self.points_ui.item = None;
            self.net.lock().unwrap().points_msg = None;
        }
    }
}

/// How many cards fit in a line and how wide they are.
fn columns(ui: &egui::Ui) -> (usize, f32) {
    let w = ui.available_width() - 4.0;
    let n = (((w + 10.0) / 150.0).floor() as usize).max(2);
    (n, (w + 10.0) / n as f32 - 10.0)
}

fn picture(ui: &egui::Ui, r: egui::Rect, it: &RewardItem, px: u32) {
    if it.image.is_empty() {
        return;
    }
    let url = crate::imgload::sized(&crate::imgload::still(&it.image), px);
    let img = egui::Image::new(url);
    let Some(s) = img.load_for_size(ui.ctx(), r.size()).ok().and_then(|p| p.size()).filter(|s| s.x > 0.0 && s.y > 0.0) else { return };
    // Emoticons are small (54x54) - not stretched so they do not blur.
    let k = (r.width() / s.x).min(r.height() / s.y).min(if it.class == 4 { 1.0 } else { 4.0 });
    img.paint_quiet(ui, egui::Rect::from_center_size(r.center(), s * k));
}

/// Shop cards: a square picture, the name in capitals, the kind, the price at the lower right.
fn grid(ui: &mut egui::Ui, items: &[RewardItem], owned: &Owned, open: &mut Option<RewardItem>) {
    let (n, w) = columns(ui);
    let h = w + 48.0;
    for line in items.chunks(n) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for it in line {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
                // A picture loads only when visible: the catalog has tens of thousands of items.
                if !ui.is_rect_visible(r) {
                    continue;
                }
                let hot = resp.hovered();
                ui.painter().rect_filled(r, 3.0, if hot { egui::Color32::from_rgb(52, 74, 104) } else { egui::Color32::from_rgb(30, 41, 58) });
                let pic = egui::Rect::from_min_size(r.min, egui::vec2(w, w));
                theme::vgradient_rect(ui.painter(), pic, egui::Color32::from_rgb(56, 78, 108), egui::Color32::from_rgb(30, 42, 60));
                picture(ui, pic.shrink(if it.class == 4 { 0.0 } else { 9.0 }), it, 240);
                let p = ui.painter_at(r);
                let mut job = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, &it.title).to_uppercase(), theme::semibold(11.5), egui::Color32::WHITE);
                job.wrap = egui::text::TextWrapping::truncate_at_width(w - 14.0);
                p.galley(egui::pos2(r.left() + 7.0, pic.bottom() + 6.0), p.layout_job(job), egui::Color32::WHITE);
                let y = r.bottom() - 13.0;
                class_icon(it.class)(&p, egui::Rect::from_center_size(egui::pos2(r.left() + 13.0, y), egui::vec2(11.0, 11.0)), theme::WEAK);
                if owned.has(it) {
                    p.text(egui::pos2(r.right() - 7.0, y), egui::Align2::RIGHT_CENTER, tr!("Есть", "Owned"), egui::FontId::proportional(12.0), theme::PLAY_TEXT);
                } else {
                    let g = p.layout_no_wrap(crate::store::group_digits(it.cost), theme::semibold(12.5), egui::Color32::WHITE);
                    let x = r.right() - 7.0 - g.size().x;
                    p.galley(egui::pos2(x, y - g.size().y / 2.0), g, egui::Color32::WHITE);
                    coin(&p, egui::Rect::from_center_size(egui::pos2(x - 10.0, y), egui::vec2(12.0, 12.0)));
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&it.title).clicked() {
                    *open = Some(it.clone());
                }
            }
        });
        ui.add_space(10.0 - ui.spacing().item_spacing.y);
    }
}

/// The Steam points coin: a blue circle with a lighter ring.
fn coin(p: &egui::Painter, r: egui::Rect) {
    let c = r.center();
    let rad = r.width().min(r.height()) / 2.0;
    p.circle_filled(c, rad, egui::Color32::from_rgb(26, 159, 255));
    p.circle_stroke(c, rad * 0.62, egui::Stroke::new(1.4_f32, egui::Color32::from_rgb(190, 228, 255)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_parse() {
        let d: serde_json::Value = serde_json::from_str(
            r#"{"defid":"123","appid":"2861720","point_cost":"1500","community_item_data":{"item_name":"x","item_title":"Snowball","item_image_small":"abc.png"}}"#,
        )
        .unwrap();
        let it = parse_item(&d).unwrap();
        assert_eq!((it.defid, it.cost, it.title.as_str()), (123, 1500, "Snowball"));
        assert!(it.image.ends_with("/items/2861720/abc.png"));
    }

    #[test]
    #[ignore]
    fn points_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = SteamClient::new().unwrap();
            c.restore_session().await.unwrap();
            let me = c.my_steam_id().unwrap();
            println!("points: {}", balance(&c, me).await.unwrap());
            for (cl, name) in CLASSES() {
                let p = query(&c, cl, "", None, &[], 60).await.unwrap();
                println!("{name}: {} total, on the page {}, cursor {}", p.total, p.items.len(), p.cursor.is_some());
                for it in p.items.iter().take(2) {
                    let r = crate::http::get(&it.image, 20 << 20, &|| true);
                    println!("  {} -> {:?}", it.image, r.map(|(b, mime)| (mime, b.len(), b.iter().take(8).copied().collect::<Vec<u8>>())));
                }
            }
            let p = query(&c, 11, "cat", None, &[], 60).await.unwrap();
            println!("stickers \"cat\": {}", p.total);
        });
    }
}

#[cfg(test)]
mod owned_live {
    /// Live test (read only): which chat effects and frames are marked "already owned".
    #[test]
    #[ignore]
    fn owned_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = super::SteamClient::new().unwrap();
            c.restore_session().await.unwrap();
            let o = super::owned(&c).await.unwrap();
            println!("profile items {}, in inventory {}", o.profile.len(), o.names.len());
            let frames: Vec<(u32, u32, u32)> = o.profile.iter().filter(|k| k.1 == 14).copied().collect();
            for (appid, _, _) in frames.iter().take(3) {
                let v = crate::webapi::get(&c, "ILoyaltyRewardsService/QueryRewardItems/v1", &[("count", "50".into()), ("community_item_classes[0]", "14".into()), ("appids[0]", appid.to_string())]).await.unwrap();
                let items: Vec<super::RewardItem> = v["definitions"].as_array().map(|a| a.iter().filter_map(super::parse_item).collect()).unwrap_or_default();
                println!("game frames: {} in the catalog, marked {}; my types {:?}, in the catalog {:?}", items.len(), items.iter().filter(|i| o.has(i)).count(), frames.iter().filter(|f| f.0 == *appid).map(|f| f.2).collect::<Vec<_>>(), items.iter().map(|i| (i.class, i.item_type)).collect::<Vec<_>>());
            }
            for cl in [12u32, 14] {
                let p = super::query(&c, cl, "", None, &[], 60).await.unwrap();
                let have: Vec<&str> = p.items.iter().filter(|i| o.has(i)).map(|i| i.title.as_str()).collect();
                println!("class {cl}: owned {} of {}: {:?}", have.len(), p.items.len(), have);
            }
        });
    }
}

#[cfg(test)]
mod tag_live {
    /// Stickers "Тег «...»" without an image: what Steam returns about them (raw first page data).
    #[test]
    #[ignore]
    fn tag_stickers_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = aurelia::steam_client::SteamClient::new().unwrap();
            c.restore_session().await.unwrap();
            let cl: u32 = std::env::var("VAPORUST_CLASS").ok().and_then(|v| v.parse().ok()).unwrap_or(11);
            let p = super::query(&c, cl, "", None, &[], 60).await.unwrap();
            for it in p.items.iter().take(3) {
                println!("{} | {} | {}", it.title, it.name, it.image);
            }
            let v = crate::webapi::get(
                &c,
                "ILoyaltyRewardsService/QueryRewardItems/v1",
                &[("community_item_classes[0]", std::env::var("VAPORUST_CLASS").unwrap_or("11".into())), ("count", "3".into()), ("language", "russian".into())],
            )
            .await
            .unwrap();
            println!("{}", serde_json::to_string_pretty(&v["definitions"][0]).unwrap_or_default());
        });
    }
}

