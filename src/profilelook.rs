//! The look of the own profile, as in "Edit profile" of Steam: background, mini profile background,
//! avatar frame, animated avatar, theme and the favorite badge. What is owned comes from
//! IPlayerService/GetProfileItemsOwned, what is worn from GetProfileItemsEquipped.

use crate::net::{Cmd, NetState};
use crate::theme::{self, QuietImage};
use crate::webapi;
use steam::steam_client::SteamClient;
use eframe::egui;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Background,
    MiniBackground,
    Frame,
    Animated,
}

pub const SLOTS: [Slot; 4] = [Slot::Background, Slot::MiniBackground, Slot::Frame, Slot::Animated];

impl Slot {
    /// (list in GetProfileItemsOwned, object in GetProfileItemsEquipped, method that sets it).
    fn keys(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Slot::Background => ("profile_backgrounds", "profile_background", "SetProfileBackground"),
            Slot::MiniBackground => ("mini_profile_backgrounds", "mini_profile_background", "SetMiniProfileBackground"),
            Slot::Frame => ("avatar_frames", "avatar_frame", "SetAvatarFrame"),
            Slot::Animated => ("animated_avatars", "animated_avatar", "SetAnimatedAvatar"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub id: u64,
    pub name: String,
    pub image: String,
    pub appid: u32,
    /// The moving picture (MP4), if it has one.
    pub movie: String,
}

#[derive(Clone, Debug, Default)]
pub struct Look {
    /// In the order of `SLOTS`: owned items and the one that is worn (0 - none).
    pub slots: [(Vec<Item>, u64); 4],
    /// Themes: (Steam id, "" is the usual one).
    pub themes: Vec<String>,
    pub theme: String,
    /// Badges: (badge number, game, item number of a game badge).
    pub badges: Vec<BadgeId>,
    /// The favorite one as Steam names it.
    pub favorite: Option<BadgeId>,
    /// "Game profiles" (a theme, a background and a frame at once) and the worn one.
    pub games: (Vec<Item>, u64),
    /// The background fills the whole page (otherwise it keeps its own size).
    pub full: bool,
    /// Avatars uploaded before (hashes) and those of games: (game, name, [(number, hash)]).
    pub old_avatars: Vec<String>,
    pub game_avatars: Vec<(u32, String, Vec<(u32, String)>)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BadgeId {
    pub badge: u32,
    pub appid: u32,
    pub item: u64,
}

/// A change of the look.
#[derive(Clone, Debug)]
pub enum Set {
    Item(Slot, u64),
    Theme(String),
    Badge(BadgeId),
    /// Game profile: item, game, on or off.
    Game(u64, u32, bool),
    /// The worn background and whether it fills the page.
    Full(u64, bool),
    /// An avatar uploaded before, an avatar of a game.
    OldAvatar(String),
    GameAvatar(u32, u32),
}

/// What is chosen in the editor and not saved yet.
#[derive(Clone, Debug, Default)]
pub struct Pick {
    pub slots: [Option<u64>; 4],
    pub theme: Option<String>,
    pub badge: Option<BadgeId>,
    pub game: Option<u64>,
    pub full: Option<bool>,
    /// The avatar: what to send and its picture.
    pub avatar: Option<(Set, String)>,
    pub file: Option<std::path::PathBuf>,
}

fn big(v: &Value) -> u64 {
    v.as_u64().or_else(|| v.as_str()?.parse().ok()).unwrap_or(0)
}

pub fn parse_items(owned: &Value, equipped: &Value) -> [(Vec<Item>, u64); 4] {
    SLOTS.map(|s| {
        let (list, worn, _) = s.keys();
        (item_list(&owned[list]), big(&equipped[worn]["communityitemid"]))
    })
}

fn item_list(v: &Value) -> Vec<Item> {
    v.as_array()
        .into_iter()
        .flatten()
        .map(|i| {
            let t = |k: &str| i[k].as_str().unwrap_or("").to_string();
            // The large picture is a still one, the small one of animated things is a GIF.
            let path = if t("image_large").is_empty() { t("image_small") } else { t("image_large") };
            let movie = if t("movie_mp4_small").is_empty() { t("movie_mp4") } else { t("movie_mp4_small") };
            let cdn = |p: String| if p.is_empty() { p } else { format!("{}{p}", crate::profile_extra::ITEMS_CDN) };
            Item {
                id: big(&i["communityitemid"]),
                name: if t("item_title").is_empty() { t("name") } else { t("item_title") },
                image: cdn(path),
                appid: big(&i["appid"]) as u32,
                movie: cdn(movie),
            }
        })
        .filter(|i| i.id != 0)
        .collect()
}

/// Avatars of games: the recently played ones first, then the other own games.
fn parse_game_avatars(v: &Value) -> Vec<(u32, String, Vec<(u32, String)>)> {
    let mut out: Vec<(u32, String, Vec<(u32, String)>)> = Vec::new();
    for list in ["rgRecentGames", "rgOwnedGames"] {
        for g in v[list].as_array().into_iter().flatten() {
            let app = big(&g["appid"]) as u32;
            if out.iter().any(|o| o.0 == app) {
                continue;
            }
            let pics = g["avatars"].as_array().into_iter().flatten().filter_map(|a| Some((big(&a["ordinal"]) as u32, a["avatar_hash"].as_str()?.to_string()))).collect();
            out.push((app, g["name"].as_str().unwrap_or("").to_string(), pics));
        }
    }
    out
}

fn parse_badges(v: &Value) -> Vec<BadgeId> {
    v["badges"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|b| BadgeId { badge: big(&b["badgeid"]) as u32, appid: big(&b["appid"]) as u32, item: big(&b["communityitemid"]) })
        .collect()
}

pub async fn load(c: &SteamClient) -> Result<Look, String> {
    let me = c.steam_id().ok_or_else(|| tr!("нет входа", "not logged in").to_string())?.to_string();
    let lang = [("language", crate::lang::steam().to_string())];
    let who = [("steamid", me.clone()), ("language", crate::lang::steam().to_string())];
    let old = [("steamid", me.clone()), ("filter_user_uploaded_only", "true".to_string())];
    let games = async {
        let web = webapi::web_session(c).await.ok()?;
        let t = web.get_text(&format!("https://steamcommunity.com/actions/GameAvatars/?json=1&l={}", crate::lang::steam())).await.ok()?;
        serde_json::from_str::<Value>(&t).ok()
    };
    let (owned, worn, themes, badges, fav, old, games) = tokio::join!(
        webapi::get(c, "IPlayerService/GetProfileItemsOwned/v1", &lang),
        webapi::get(c, "IPlayerService/GetProfileItemsEquipped/v1", &who),
        webapi::get(c, "IPlayerService/GetProfileThemesAvailable/v1", &lang),
        webapi::get(c, "IPlayerService/GetBadges/v1", &who),
        webapi::get(c, "IPlayerService/GetFavoriteBadge/v1", &who),
        webapi::post(c, "ICommunityService/GetAvatarHistory/v1", &old),
        games,
    );
    let (worn, owned) = (worn?, owned?);
    let badges = badges.map(|v| parse_badges(&v)).unwrap_or_default();
    let favorite = fav.ok().filter(|f| f["has_favorite_badge"].as_bool().unwrap_or(false)).map(|f| {
        let (badge, item) = (big(&f["badgeid"]) as u32, big(&f["communityitemid"]));
        badges.iter().copied().find(|b| if item != 0 { b.item == item } else { b.badge == badge && b.appid == 0 }).unwrap_or(BadgeId { badge, item, appid: 0 })
    });
    Ok(Look {
        slots: parse_items(&owned, &worn),
        games: (item_list(&owned["profile_modifiers"]), big(&worn["profile_modifier"]["communityitemid"])),
        full: big(&worn["profile_background"]["equipped_flags"]) == 1,
        old_avatars: old.ok().map(|v| v["avatars"].as_array().into_iter().flatten().filter_map(|a| a["avatar_sha1"].as_str().map(String::from)).collect()).unwrap_or_default(),
        game_avatars: games.map(|v| parse_game_avatars(&v)).unwrap_or_default(),
        themes: themes.ok().and_then(|t| Some(t["profile_themes"].as_array()?.iter().map(|t| t["theme_id"].as_str().unwrap_or("").to_string()).collect())).unwrap_or_default(),
        theme: worn["profile_theme"]["theme_id"].as_str().unwrap_or("").to_string(),
        badges,
        favorite,
    })
}

/// A choice that goes through the community site.
async fn site(c: &SteamClient, url: &str, field: (&str, String)) -> Result<(), String> {
    let me = c.steam_id().ok_or(tr!("нет входа", "not logged in"))?;
    let web = webapi::web_session(c).await?;
    let fields = [("sessionid", web.sessionid().to_string()), ("json", "1".to_string()), field];
    let (st, body) = web.post_form_text(url, &fields, &format!("https://steamcommunity.com/profiles/{me}/edit/avatar")).await.map_err(|e| format!("{e:#}"))?;
    crate::profileedit::check(st, &body)
}

pub async fn set(c: &SteamClient, what: &Set) -> Result<(), String> {
    match what {
        Set::Item(slot, id) => webapi::post(c, &format!("IPlayerService/{}/v1", slot.keys().2), &[("communityitemid", id.to_string())]).await,
        Set::Theme(t) => webapi::post(c, "IPlayerService/SetProfileTheme/v1", &[("theme_id", t.clone())]).await,
        // A game badge is named by its item, the others by their number.
        Set::Badge(b) if b.item != 0 => webapi::post(c, "IPlayerService/SetFavoriteBadge/v1", &[("communityitemid", b.item.to_string())]).await,
        Set::Game(item, app, on) => webapi::post(c, "IQuestService/ActivateProfileModifierItem/v1", &[("communityitemid", item.to_string()), ("appid", app.to_string()), ("activate", on.to_string())]).await,
        Set::Full(item, on) => webapi::post(c, "IPlayerService/SetEquippedProfileItemFlags/v1", &[("communityitemid", item.to_string()), ("flags", u8::from(*on).to_string())]).await,
        Set::OldAvatar(hash) => return site(c, "https://steamcommunity.com/actions/selectPreviousAvatar", ("sha", hash.clone())).await,
        Set::GameAvatar(app, n) => return site(c, &format!("https://steamcommunity.com/ogg/{app}/selectAvatar"), ("selectedAvatar", n.to_string())).await,
        Set::Badge(b) => webapi::post(c, "IPlayerService/SetFavoriteBadge/v1", &[("badgeid", b.badge.to_string())]).await,
    }
    .map(|_| ())
}

fn theme_name(id: &str) -> &str {
    match id {
        "" => tr!("Обычная", "Default Theme"),
        "Summer" => tr!("Лето", "Summer"),
        "Midnight" => tr!("Полночь", "Midnight"),
        "Steel" => tr!("Сталь", "Steel"),
        "Cosmic" => tr!("Космос", "Cosmic"),
        "DarkMode" => tr!("Темная", "Dark Mode"),
        x => x,
    }
}

/// Lines under a picture: the name (blue when chosen) and the game in italics.
fn captions(ui: &mut egui::Ui, at: egui::Pos2, w: f32, name: &str, game: &str, on: bool) {
    let c = if on { theme::LINK } else { egui::Color32::WHITE };
    let mut j = egui::text::LayoutJob::single_section(crate::richtext::fix(ui, name), egui::TextFormat::simple(theme::semibold(12.5), c));
    j.wrap.max_width = w;
    j.wrap.max_rows = 2;
    let g = ui.painter().layout_job(j);
    let y = at.y + g.size().y;
    ui.painter().galley(at, g, c);
    if !game.is_empty() {
        let f = egui::TextFormat { italics: true, ..egui::TextFormat::simple(egui::FontId::proportional(11.5), theme::WEAK) };
        let mut j = egui::text::LayoutJob::single_section(crate::richtext::fix(ui, game), f);
        j.wrap = egui::text::TextWrapping::truncate_at_width(w);
        let g = ui.painter().layout_job(j);
        ui.painter().galley(egui::pos2(at.x, y), g, theme::WEAK);
    }
}

/// One thing to choose: the picture on a dark plate and the captions. True - chosen now.
fn tile(ui: &mut egui::Ui, size: egui::Vec2, image: &str, name: &str, game: &str, on: bool) -> bool {
    let low = if name.is_empty() { 0.0 } else { 52.0 };
    let (r, resp) = ui.allocate_exact_size(size + egui::vec2(0.0, low), egui::Sense::click());
    if ui.is_rect_visible(r) {
        let pr = egui::Rect::from_min_size(r.min, size);
        theme::vgradient_rect(ui.painter(), pr, theme::BUTTON(), theme::BUTTON().gamma_multiply(0.6));
        if !image.is_empty() {
            let k = size.x.max(size.y) * 2.0;
            let url = crate::imgload::sized(&crate::imgload::still(image), k as u32);
            // Wide backgrounds fill the tile, frames and square pictures are shown whole.
            if size.x > size.y {
                crate::newsfeed::cover_image(ui, pr, &url);
            } else {
                ui.painter().rect_filled(pr, 0.0, theme::CARD());
                egui::Image::new(url).paint_quiet(ui, pr);
            }
        }
        let c = if on { theme::LINK } else if resp.hovered() { theme::WEAK } else { egui::Color32::TRANSPARENT };
        ui.painter().rect_stroke(pr, 0.0, egui::Stroke::new(2.0_f32, c));
        if low > 0.0 {
            captions(ui, pr.left_bottom() + egui::vec2(0.0, 5.0), size.x, name, game, on);
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on
}

/// Tiles of one size, as many in a row as fit.
fn grid(ui: &mut egui::Ui, want: f32, count: usize, mut add: impl FnMut(&mut egui::Ui, usize, f32)) {
    let gap = 14.0;
    let all = ui.available_width();
    let cols = ((all + gap) / (want + gap)).floor().max(1.0) as usize;
    let w = ((all + gap) / cols as f32 - gap).floor();
    ui.spacing_mut().item_spacing.y = gap;
    for row in 0..count.div_ceil(cols) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for i in row * cols..((row + 1) * cols).min(count) {
                add(ui, i, w);
            }
        });
    }
}

const AVATARS: &str = "https://avatars.fastly.steamstatic.com";

/// Grey plates in place of the profile, over the picture of the background.
fn page_sketch(p: &egui::Painter, r: egui::Rect) {
    let w = (r.width() * 0.42).max(120.0);
    let page = egui::Rect::from_center_size(r.center(), egui::vec2(w, r.height()));
    p.rect_filled(page, 0.0, egui::Color32::from_rgba_unmultiplied(24, 27, 34, 225));
    let c = egui::Color32::from_white_alpha(22);
    let k = w / 200.0;
    let at = |x: f32, y: f32, w: f32, h: f32| p.rect_filled(egui::Rect::from_min_size(page.min + egui::vec2(x * k, y * k), egui::vec2(w * k, h * k)), 1.0, c);
    at(10.0, 12.0, 30.0, 30.0);
    at(46.0, 14.0, 60.0, 7.0);
    at(46.0, 25.0, 40.0, 5.0);
    at(146.0, 14.0, 42.0, 9.0);
    at(10.0, 54.0, 122.0, 9.0);
    at(10.0, 67.0, 122.0, 34.0);
    at(10.0, 107.0, 122.0, 9.0);
    at(142.0, 54.0, 48.0, 8.0);
    at(142.0, 68.0, 48.0, 5.0);
    at(142.0, 78.0, 48.0, 5.0);
    at(142.0, 88.0, 48.0, 5.0);
}

impl crate::LauncherApp {
    /// The pages of the look: avatar, background, mini profile, theme, game profile, badge.
    /// Returns an uploaded avatar to send.
    pub(crate) fn profile_look_page(&mut self, ui: &mut egui::Ui, net: &NetState, d: &crate::profileedit::ProfileEdit) -> Option<Cmd> {
        use crate::pagekit;
        let tab = self.edit_ui.tab;
        let (title, text) = match tab {
            1 => (tr!("Аватар", "Avatar"), tr!("Картинка профиля и рамка вокруг нее.", "Choose your avatar image and frame.")),
            3 => (tr!("Фон профиля", "Profile Background"), tr!("Картинка за вашей страницей профиля.", "Choose a background to show on your profile page.")),
            4 => (tr!("Мини-профиль", "Mini Profile"), tr!("Фон карточки, которую друзья видят при наведении на ваше имя.", "Choose a background to appear in your miniprofile hover.")),
            5 => (tr!("Тема", "Theme"), tr!("Цвета вашей страницы профиля.", "Choose a color theme for your profile page.")),
            6 => (tr!("Игровой профиль", "Game Profile"), tr!("Особый предмет: тема, фон, мини-профиль и рамка сразу.", "Choose a special Game Profile item that will set a theme, background, miniprofile hover, and avatar frame.")),
            _ => (tr!("Избранный значок", "Featured Badge"), tr!("Значок вверху профиля и в мини-профиле.", "Choose a badge to feature at the top of your profile and miniprofile hover.")),
        };
        pagekit::form_title(ui, title, text);
        if !self.edit_ui.look_asked {
            self.edit_ui.look_asked = true;
            let _ = self.tx.send(Cmd::LookLoad);
        }
        if self.edit_ui.look_saving && net.profile_look.is_some() {
            self.edit_ui.look_saving = false;
            if net.profile_edit_ok {
                self.edit_ui.pick = Pick::default();
            }
        }
        let look = match &net.profile_look {
            None => {
                crate::spin::spinner(ui);
                return None;
            }
            Some(Err(e)) => {
                theme::empty(ui, theme::icon_person, tr!("Не удалось загрузить", "Could not load"), e);
                return None;
            }
            Some(Ok(l)) => l,
        };
        // Names of the games the items belong to.
        let unknown: Vec<u32> = look.slots.iter().flat_map(|s| &s.0).chain(&look.games.0).map(|i| i.appid).filter(|a| *a != 0 && !net.app_names.contains_key(a) && self.edit_ui.names.insert(*a)).collect();
        if !unknown.is_empty() {
            let _ = self.tx.send(Cmd::ResolveApps(unknown));
        }
        let game = |app: u32| net.app_names.get(&app).cloned().unwrap_or_default();
        let level = net.my_id.and_then(|m| net.profile_extra.get(&m)).and_then(|x| x.as_ref().ok()).and_then(|x| x.level);
        let st = &mut self.edit_ui;
        let worn = |k: usize, p: &Pick| p.slots[k].unwrap_or(look.slots[k].1);
        let find = |k: usize, id: u64| look.slots[k].0.iter().find(|i| i.id == id);
        let frame = find(2, worn(2, &st.pick)).map_or("", |i| i.image.as_str());
        let current = format!("{AVATARS}/{}_full.jpg", d.avatar_hash);
        let face = st.pick.avatar.as_ref().map(|a| a.1.clone()).or_else(|| find(3, worn(3, &st.pick)).map(|i| i.image.clone())).unwrap_or(current.clone());
        let mut shop = false;
        let q = st.filter.trim().to_lowercase();
        let fits = |name: &str, game: &str| q.is_empty() || name.to_lowercase().contains(&q) || game.to_lowercase().contains(&q);
        match tab {
            1 => {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    for (s, t) in [(184.0_f32, "184px"), (64.0, "64px"), (32.0, "32px")] {
                        ui.vertical(|ui| {
                            ui.set_width(s + 12.0);
                            ui.add_space(184.0 - s);
                            let (r, _) = ui.allocate_exact_size(egui::vec2(s + 12.0, s + 12.0), egui::Sense::hover());
                            let pic = egui::Rect::from_center_size(r.center(), egui::vec2(s, s));
                            ui.painter().rect_filled(pic, 0.0, theme::CARD());
                            egui::Image::new(crate::imgload::still(&face)).paint_quiet(ui, pic);
                            if s > 40.0 {
                                crate::looks::frame_url(ui, pic, frame);
                            }
                            ui.label(egui::RichText::new(t).size(11.0).color(theme::WEAK));
                        });
                    }
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width().min(230.0));
                        if ui.button(tr!("Загрузить свой аватар...", "Upload your avatar...")).clicked() {
                            if let Some(p) = rfd::FileDialog::new().add_filter(tr!("Картинка", "Image"), &["jpg", "jpeg", "png"]).pick_file() {
                                st.pick.file = Some(p);
                                st.pick.avatar = None;
                            }
                        }
                        let t = match &st.pick.file {
                            Some(p) => trf!("Выбран файл: {}", "Chosen file: {}", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                            None => tr!("Картинка с компьютера: квадратная, не меньше 184 x 184, до 1 МБ.", "Upload a file from your device. Image should be square, at least 184px x 184px, up to 1 MB.").to_string(),
                        };
                        ui.add(egui::Label::new(egui::RichText::new(t).size(12.0).color(theme::WEAK)).wrap());
                    });
                });
                ui.add_space(14.0);
                // Moving avatars from the Points Shop first, then the uploaded ones, then those of games.
                let mut list: Vec<(Set, String, String)> = look.slots[3].0.iter().map(|i| (Set::Item(Slot::Animated, i.id), i.image.clone(), i.name.clone())).collect();
                list.extend(look.old_avatars.iter().map(|h| (Set::OldAvatar(h.clone()), format!("{AVATARS}/{h}_full.jpg"), String::new())));
                let own = list.len();
                if st.all[0] {
                    for (app, name, pics) in &look.game_avatars {
                        list.extend(pics.iter().map(|(n, h)| (Set::GameAvatar(*app, *n), format!("{AVATARS}/{h}_full.jpg"), name.clone())));
                    }
                }
                let more = own > 8 || !look.game_avatars.is_empty();
                let shown = if st.all[0] { list.len() } else { own.min(8) };
                pagekit::card(ui, tr!("Ваши аватары", "Your Avatars"), |ui| {
                    if shown == 0 {
                        ui.label(egui::RichText::new(tr!("Своих пока нет.", "None of your own yet.")).color(theme::WEAK));
                    }
                    grid(ui, 92.0, shown, |ui, i, w| {
                        let (set, url, name) = &list[i];
                        let on = face == *url;
                        ui.vertical(|ui| {
                            if tile(ui, egui::vec2(w, w), url, "", "", on) {
                                st.pick.file = None;
                                st.pick.avatar = Some((set.clone(), url.clone()));
                                st.pick.slots[3] = Some(match set {
                                    Set::Item(_, id) => *id,
                                    _ => 0,
                                });
                            }
                        })
                        .response
                        .on_hover_text(if name.is_empty() { tr!("Загружен раньше", "Uploaded before") } else { name });
                    });
                    if more && theme::text_link(ui, if st.all[0] { tr!("Свернуть", "Show less") } else { tr!("Показать все, и из игр тоже", "See all, from games too") }).clicked() {
                        st.all[0] = !st.all[0];
                    }
                });
                ui.add_space(12.0);
                let frames = &look.slots[2].0;
                let shown = if st.all[1] { frames.len() } else { frames.len().min(7) };
                pagekit::card(ui, tr!("Рамки аватара", "Your Avatar Frames"), |ui| {
                    grid(ui, 92.0, shown + 1, |ui, i, w| {
                        let (id, url, name) = if i == 0 { (0, "", tr!("Без рамки", "No frame")) } else { (frames[i - 1].id, frames[i - 1].image.as_str(), frames[i - 1].name.as_str()) };
                        ui.vertical(|ui| {
                            if tile(ui, egui::vec2(w, w), url, "", "", worn(2, &st.pick) == id) {
                                st.pick.slots[2] = Some(id);
                            }
                        })
                        .response
                        .on_hover_text(name);
                    });
                    if frames.len() > 7 && theme::text_link(ui, if st.all[1] { tr!("Свернуть", "Show less") } else { tr!("Показать все", "See all") }).clicked() {
                        st.all[1] = !st.all[1];
                    }
                });
                shop = true;
            }
            3 | 4 => {
                let k = usize::from(tab == 4);
                let now = worn(k, &st.pick);
                let item = find(k, now);
                if k == 0 {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), (ui.available_width() * 0.4).min(250.0)), egui::Sense::hover());
                    ui.painter().rect_filled(r, 0.0, theme::BG());
                    if let Some(i) = item {
                        let full = st.pick.full.unwrap_or(look.full);
                        let pic = if full { r } else { egui::Rect::from_center_size(r.center(), egui::vec2(r.width() * 0.8, r.height())) };
                        if i.movie.is_empty() || !crate::looks::video(ui, "edit", pic, &i.movie) {
                            crate::newsfeed::cover_image(ui, pic, &crate::imgload::sized(&i.image, 900));
                        }
                    }
                    page_sketch(&ui.painter().with_clip_rect(r), r);
                    ui.add_space(8.0);
                    let mut full = st.pick.full.unwrap_or(look.full);
                    ui.add_enabled_ui(now != 0, |ui| {
                        if ui.radio_value(&mut full, true, tr!("Во весь экран", "Full Screen")).changed() | ui.radio_value(&mut full, false, tr!("Исходный размер", "Original Size")).changed() {
                            st.pick.full = Some(full);
                        }
                    });
                } else {
                    // The card friends see, with everything as it will be.
                    ui.vertical_centered(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(300.0, 150.0), egui::Sense::hover());
                        theme::vgradient_rect(ui.painter(), r, egui::Color32::from_rgb(42, 46, 56), egui::Color32::from_rgb(28, 31, 38));
                        if let Some(i) = item {
                            if i.movie.is_empty() || !crate::looks::video(ui, "edit", r, &i.movie) {
                                crate::newsfeed::cover_image(ui, r, &i.image);
                            }
                        }
                        theme::gradient_rect(ui.painter(), r, egui::Color32::from_black_alpha(150), egui::Color32::TRANSPARENT);
                        let a = egui::Rect::from_min_size(r.min + egui::vec2(18.0, 18.0), egui::vec2(64.0, 64.0));
                        egui::Image::new(crate::imgload::still(&face)).paint_quiet(ui, a);
                        crate::looks::frame_url(ui, a, frame);
                        let g = theme::fit_line(ui, &d.persona, theme::semibold(17.0), theme::ONLINE, 180.0);
                        ui.painter().galley(egui::pos2(a.right() + 16.0, a.top() + 2.0), g, theme::ONLINE);
                        ui.painter().text(egui::pos2(a.right() + 16.0, a.top() + 28.0), egui::Align2::LEFT_TOP, tr!("в сети", "Online"), egui::FontId::proportional(12.5), theme::ONLINE);
                        if let Some(n) = level {
                            let low = egui::Rect::from_min_max(egui::pos2(r.left(), r.bottom() - 46.0), r.max);
                            ui.painter().rect_filled(low, 0.0, egui::Color32::from_black_alpha(150));
                            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(low.shrink2(egui::vec2(18.0, 7.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
                            crate::levels::badge(&mut c, n, 32.0);
                            c.label(tr!("Уровень Steam", "Steam Level"));
                        }
                    });
                }
                pagekit::field_label(ui, tr!("Поиск", "Filter"));
                pagekit::field(ui, &mut st.filter, "");
                ui.add_space(8.0);
                let items: Vec<&Item> = look.slots[k].0.iter().filter(|i| fits(&i.name, &game(i.appid))).collect();
                pagekit::card(ui, "", |ui| {
                    grid(ui, 160.0, items.len() + 1, |ui, i, w| {
                        let h = (w * if k == 0 { 0.56 } else { 0.7 }).floor();
                        let (id, url, name, app) = if i == 0 { (0, "", tr!("Обычный", "Default"), 0) } else { (items[i - 1].id, items[i - 1].image.as_str(), items[i - 1].name.as_str(), items[i - 1].appid) };
                        if tile(ui, egui::vec2(w, h), url, name, &game(app), now == id) {
                            st.pick.slots[k] = Some(id);
                        }
                    });
                });
                shop = true;
            }
            5 => {
                let special = look.games.1 != 0;
                if special {
                    ui.label(egui::RichText::new(tr!("Игровой профиль задает свою тему: эта не действует.", "A Game Profile overrides any profile theme setting.")).size(15.0).color(theme::TEXT));
                    ui.add_space(8.0);
                }
                let now = st.pick.theme.clone().unwrap_or(look.theme.clone());
                ui.add_enabled_ui(!special, |ui| {
                    grid(ui, 170.0, look.themes.len(), |ui, i, w| {
                        let id = &look.themes[i];
                        let on = *id == now;
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 124.0), egui::Sense::click());
                        let c = egui::pos2(r.center().x, r.top() + 48.0);
                        let [top, back] = crate::profileui::theme_colors(id);
                        ui.painter().circle_filled(c, 40.0, back);
                        ui.painter().add(egui::Shape::convex_polygon((0..=24).map(|k| {
                            let a = std::f32::consts::PI * (1.0 + k as f32 / 24.0);
                            c + egui::vec2(a.cos(), a.sin()) * 40.0
                        }).collect(), top, egui::Stroke::NONE));
                        let s = if on { theme::LINK } else if resp.hovered() { theme::WEAK } else { egui::Color32::from_white_alpha(20) };
                        ui.painter().circle_stroke(c, 43.0, egui::Stroke::new(2.0_f32, s));
                        ui.painter().text(egui::pos2(c.x, r.bottom() - 14.0), egui::Align2::CENTER_CENTER, theme_name(id), egui::FontId::proportional(13.0), if on { theme::LINK } else { theme::TEXT });
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            st.pick.theme = Some(id.clone());
                        }
                    });
                });
            }
            6 => {
                let now = st.pick.game.unwrap_or(look.games.1);
                if let Some(i) = look.games.0.iter().find(|i| i.id == now) {
                    let w = ui.available_width().min(300.0);
                    let (r, _) = ui.allocate_exact_size(egui::vec2(w, w), egui::Sense::hover());
                    egui::Image::new(crate::imgload::sized(&i.image, 600)).paint_quiet(ui, r);
                    ui.label(egui::RichText::new(&i.name).font(theme::semibold(14.0)).color(egui::Color32::WHITE));
                    ui.label(egui::RichText::new(game(i.appid)).color(theme::WEAK));
                }
                if look.games.0.is_empty() {
                    theme::empty(ui, theme::icon_person, tr!("Игровых профилей нет", "No Game Profiles"), tr!("Их дают в особых изданиях игр и на распродажах.", "They come with special editions of games and from sales."));
                } else {
                    pagekit::field_label(ui, tr!("Поиск", "Filter"));
                    pagekit::field(ui, &mut st.filter, "");
                    ui.add_space(8.0);
                    let items: Vec<&Item> = look.games.0.iter().filter(|i| fits(&i.name, &game(i.appid))).collect();
                    pagekit::card(ui, "", |ui| {
                        grid(ui, 130.0, items.len() + 1, |ui, i, w| {
                            let (id, url, name, app) = if i == 0 { (0, "", tr!("Нет", "None"), 0) } else { (items[i - 1].id, items[i - 1].image.as_str(), items[i - 1].name.as_str(), items[i - 1].appid) };
                            if tile(ui, egui::vec2(w, w), url, name, &game(app), now == id) {
                                st.pick.game = Some(id);
                            }
                        });
                    });
                }
            }
            _ => {
                if net.badges.is_none() && !self.badges_ui.asked {
                    self.badges_ui.asked = true;
                    let _ = self.tx.send(Cmd::Badges);
                }
                match &net.badges {
                    None => {
                        crate::spin::spinner(ui);
                    }
                    Some(Err(e)) => {
                        ui.label(e);
                    }
                    Some(Ok(b)) => {
                        // A foil badge has the same game: only the usual one is offered.
                        let list: Vec<(BadgeId, &crate::badges::Badge)> = b
                            .list
                            .iter()
                            .filter(|x| !x.icon.is_empty() && !x.foil)
                            .filter_map(|x| Some((*look.badges.iter().find(|i| if x.appid != 0 { i.appid == x.appid } else { i.appid == 0 && i.badge == x.badge })?, x)))
                            .collect();
                        let now = st.pick.badge.or(look.favorite);
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(egui::vec2(54.0, 54.0), egui::Sense::hover());
                            ui.painter().rect_filled(r, 2.0, egui::Color32::from_black_alpha(90));
                            let chosen = list.iter().find(|x| Some(x.0) == now);
                            if let Some((_, x)) = chosen {
                                egui::Image::new(x.icon.as_str()).paint_quiet(ui, r.shrink(3.0));
                            }
                            ui.vertical(|ui| {
                                ui.add_space(8.0);
                                ui.label(egui::RichText::new(chosen.map_or(tr!("Не выбран", "None selected"), |x| x.1.title.as_str())).font(theme::semibold(14.0)).color(egui::Color32::WHITE));
                                ui.label(egui::RichText::new(trf!("доступно значков: {}", "{} badges available", list.len())).size(12.5).color(theme::WEAK));
                            });
                        });
                        pagekit::field_label(ui, tr!("Поиск", "Filter"));
                        pagekit::field(ui, &mut st.filter, "");
                        ui.add_space(8.0);
                        let list: Vec<_> = list.into_iter().filter(|x| fits(&x.1.title, &x.1.name)).collect();
                        pagekit::card(ui, "", |ui| {
                            grid(ui, 180.0, list.len(), |ui, i, w| {
                                let (id, x) = list[i];
                                let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 40.0), egui::Sense::click());
                                let on = Some(id) == now;
                                if on || resp.hovered() {
                                    ui.painter().rect_filled(r, 2.0, theme::BUTTON());
                                }
                                egui::Image::new(x.icon.as_str()).paint_quiet(ui, egui::Rect::from_min_size(r.min + egui::vec2(3.0, 3.0), egui::vec2(34.0, 34.0)));
                                let c = if on { theme::LINK } else { egui::Color32::WHITE };
                                let g = theme::fit_line(ui, &x.title, egui::FontId::proportional(13.0), c, w - 50.0);
                                ui.painter().galley(egui::pos2(r.left() + 45.0, r.center().y - g.size().y / 2.0), g, c);
                                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&x.name).clicked() {
                                    st.pick.badge = Some(id);
                                }
                            });
                        });
                    }
                }
            }
        }
        // What to send: only what differs from the worn.
        let p = &st.pick;
        let mut out: Vec<Set> = Vec::new();
        for (k, slot) in SLOTS.iter().enumerate() {
            if let Some(id) = p.slots[k].filter(|id| *id != look.slots[k].1) {
                out.push(Set::Item(*slot, id));
            }
        }
        if let Some((a, _)) = p.avatar.as_ref().filter(|a| !matches!(a.0, Set::Item(..)) && a.1 != current) {
            out.push(a.clone());
        }
        if let Some(f) = p.full.filter(|f| *f != look.full && worn(0, p) != 0) {
            out.push(Set::Full(worn(0, p), f));
        }
        if let Some(t) = p.theme.as_ref().filter(|t| **t != look.theme) {
            out.push(Set::Theme(t.clone()));
        }
        if let Some(b) = p.badge.filter(|b| Some(*b) != look.favorite) {
            out.push(Set::Badge(b));
        }
        if let Some(id) = p.game.filter(|id| *id != look.games.1) {
            let of = |id: u64| look.games.0.iter().find(|i| i.id == id).map_or(0, |i| i.appid);
            if look.games.1 != 0 {
                out.push(Set::Game(look.games.1, of(look.games.1), false));
            }
            if id != 0 {
                out.push(Set::Game(id, of(id), true));
            }
        }
        let file = p.file.clone();
        let (cancel, save) = pagekit::form_buttons(ui, !out.is_empty() || file.is_some(), true);
        if shop && theme::text_link(ui, tr!("Больше - в магазине очков", "More in the Points Shop")).clicked() {
            self.open_points();
        }
        if cancel {
            self.edit_ui.pick = Pick::default();
        }
        if save && !out.is_empty() {
            self.edit_ui.look_saving = true;
            let mut n = self.net.locked();
            n.profile_look = None;
            n.profile_edit_msg = None;
            drop(n);
            let _ = self.tx.send(Cmd::LookSet(out));
        }
        save.then_some(file).flatten().map(Cmd::AvatarUpload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owned_and_worn() {
        let owned = serde_json::json!({"avatar_frames": [{"communityitemid": "5", "image_small": "items/1/a.png", "item_title": "Frame", "name": "x"}, {"image_small": "no id"}]});
        let worn = serde_json::json!({"avatar_frame": {"communityitemid": "5"}, "profile_background": {}});
        let s = parse_items(&owned, &worn);
        assert_eq!((s[2].0.len(), s[2].1, s[2].0[0].name.as_str()), (1, 5, "Frame"));
        assert_eq!((s[0].0.len(), s[0].1), (0, 0));
        let b = parse_badges(&serde_json::json!({"badges": [{"badgeid": 13, "level": 3}, {"badgeid": 1, "appid": 70, "communityitemid": "9"}]}));
        assert_eq!(b, [BadgeId { badge: 13, appid: 0, item: 0 }, BadgeId { badge: 1, appid: 70, item: 9 }]);
    }

    #[test]
    #[ignore]
    fn look_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = SteamClient::new();
            c.restore_session().await.unwrap();
            let l = load(&c).await.unwrap();
            println!("{:?} themes {:?} now {:?} badges {} favorite {}", l.slots.each_ref().map(|s| (s.0.len(), s.1 != 0)), l.themes, l.theme, l.badges.len(), l.favorite.is_some());
        });
    }
}
