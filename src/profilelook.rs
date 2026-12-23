//! The look of the own profile, as in "Edit profile" of Steam: background, mini profile background,
//! avatar frame, animated avatar, theme and the favorite badge. What is owned comes from
//! IPlayerService/GetProfileItemsOwned, what is worn from GetProfileItemsEquipped.

use crate::net::{Cmd, NetState};
use crate::theme::{self, QuietImage};
use crate::webapi;
use aurelia::steam_client::SteamClient;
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
}

fn big(v: &Value) -> u64 {
    v.as_u64().or_else(|| v.as_str()?.parse().ok()).unwrap_or(0)
}

pub fn parse_items(owned: &Value, equipped: &Value) -> [(Vec<Item>, u64); 4] {
    SLOTS.map(|s| {
        let (list, worn, _) = s.keys();
        let items = owned[list]
            .as_array()
            .into_iter()
            .flatten()
            .map(|i| {
                let t = |k: &str| i[k].as_str().unwrap_or("").to_string();
                // The large picture is a still one, the small one of animated things is a GIF.
                let path = if t("image_large").is_empty() { t("image_small") } else { t("image_large") };
                Item {
                    id: big(&i["communityitemid"]),
                    name: if t("item_title").is_empty() { t("name") } else { t("item_title") },
                    image: format!("{}{path}", crate::profile_extra::ITEMS_CDN),
                }
            })
            .filter(|i| i.id != 0)
            .collect();
        (items, big(&equipped[worn]["communityitemid"]))
    })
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
    let me = c.my_steam_id().ok_or_else(|| tr!("нет входа", "not logged in").to_string())?.to_string();
    let lang = [("language", crate::lang::steam().to_string())];
    let who = [("steamid", me.clone()), ("language", crate::lang::steam().to_string())];
    let (owned, worn, themes, badges, fav) = tokio::join!(
        webapi::get(c, "IPlayerService/GetProfileItemsOwned/v1", &lang),
        webapi::get(c, "IPlayerService/GetProfileItemsEquipped/v1", &who),
        webapi::get(c, "IPlayerService/GetProfileThemesAvailable/v1", &lang),
        webapi::get(c, "IPlayerService/GetBadges/v1", &who),
        webapi::get(c, "IPlayerService/GetFavoriteBadge/v1", &who),
    );
    let worn = worn?;
    let badges = badges.map(|v| parse_badges(&v)).unwrap_or_default();
    let favorite = fav.ok().filter(|f| f["has_favorite_badge"].as_bool().unwrap_or(false)).map(|f| {
        let (badge, item) = (big(&f["badgeid"]) as u32, big(&f["communityitemid"]));
        badges.iter().copied().find(|b| if item != 0 { b.item == item } else { b.badge == badge && b.appid == 0 }).unwrap_or(BadgeId { badge, item, appid: 0 })
    });
    Ok(Look {
        slots: parse_items(&owned?, &worn),
        themes: themes.ok().and_then(|t| Some(t["profile_themes"].as_array()?.iter().map(|t| t["theme_id"].as_str().unwrap_or("").to_string()).collect())).unwrap_or_default(),
        theme: worn["profile_theme"]["theme_id"].as_str().unwrap_or("").to_string(),
        badges,
        favorite,
    })
}

pub async fn set(c: &SteamClient, what: &Set) -> Result<(), String> {
    match what {
        Set::Item(slot, id) => webapi::post(c, &format!("IPlayerService/{}/v1", slot.keys().2), &[("communityitemid", id.to_string())]).await,
        Set::Theme(t) => webapi::post(c, "IPlayerService/SetProfileTheme/v1", &[("theme_id", t.clone())]).await,
        // A game badge is named by its item, the others by their number.
        Set::Badge(b) if b.item != 0 => webapi::post(c, "IPlayerService/SetFavoriteBadge/v1", &[("communityitemid", b.item.to_string())]).await,
        Set::Badge(b) => webapi::post(c, "IPlayerService/SetFavoriteBadge/v1", &[("badgeid", b.badge.to_string())]).await,
    }
    .map(|_| ())
}

fn theme_name(id: &str) -> &str {
    match id {
        "" => tr!("Обычная", "Default"),
        "Summer" => tr!("Лето", "Summer"),
        "Midnight" => tr!("Полночь", "Midnight"),
        "Steel" => tr!("Сталь", "Steel"),
        "Cosmic" => tr!("Космос", "Cosmic"),
        "DarkMode" => tr!("Темная", "Dark mode"),
        x => x,
    }
}

/// One thing to choose: the picture, the name, a blue border on the worn one.
fn tile(ui: &mut egui::Ui, size: egui::Vec2, image: &str, name: &str, on: bool) -> bool {
    tile_at(ui, size, image, name, on).0
}

/// The same with the place of the picture.
fn tile_at(ui: &mut egui::Ui, size: egui::Vec2, image: &str, name: &str, on: bool) -> (bool, egui::Rect) {
    let (r, resp) = ui.allocate_exact_size(size + egui::vec2(0.0, 22.0), egui::Sense::click());
    if ui.is_rect_visible(r) {
        let pr = egui::Rect::from_min_size(r.min, size);
        ui.painter().rect_filled(pr, 2.0, egui::Color32::from_black_alpha(90));
        if image.is_empty() {
            ui.painter().text(pr.center(), egui::Align2::CENTER_CENTER, tr!("Нет", "None"), egui::FontId::proportional(13.0), theme::WEAK);
        } else {
            let k = size.x.max(size.y) * 2.0;
            egui::Image::new(crate::imgload::sized(&crate::imgload::still(image), k as u32)).paint_quiet(ui, pr);
        }
        let c = if on { theme::ACCENT() } else if resp.hovered() { theme::WEAK } else { egui::Color32::TRANSPARENT };
        ui.painter().rect_stroke(pr, 2.0, egui::Stroke::new(2.0_f32, c));
        let mut j = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, name), egui::FontId::proportional(12.0), if on { egui::Color32::WHITE } else { theme::TEXT2 });
        j.wrap = egui::text::TextWrapping::truncate_at_width(size.x);
        let g = ui.painter().layout_job(j);
        ui.painter().galley(egui::pos2(pr.left(), pr.bottom() + 4.0), g, theme::TEXT2);
    }
    (resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(name).clicked() && !on, egui::Rect::from_min_size(r.min, size))
}

impl crate::LauncherApp {
    /// A tab of the "Edit profile" page: 0 background, 1 mini profile, 2 frame, 3 animated avatar,
    /// 4 theme, 5 favorite badge.
    pub(crate) fn profile_look_tab(&mut self, ui: &mut egui::Ui, tab: u8, net: &NetState) {
        if !self.edit_ui.look_asked {
            self.edit_ui.look_asked = true;
            let _ = self.tx.send(Cmd::LookLoad);
        }
        let look = match &net.profile_look {
            None => {
                crate::spin::spinner(ui);
                return;
            }
            Some(Err(e)) => {
                theme::empty(ui, theme::icon_person, tr!("Не удалось загрузить", "Could not load"), e);
                return;
            }
            Some(Ok(l)) => l,
        };
        let mut set = None;
        let hint = |ui: &mut egui::Ui, t: &str| {
            ui.label(egui::RichText::new(t).size(12.5).color(theme::WEAK));
            ui.add_space(10.0);
        };
        let mut shop = false;
        match tab {
            0..=3 => {
                let slot = SLOTS[tab as usize];
                let (items, worn) = &look.slots[tab as usize];
                hint(ui, match slot {
                    Slot::Background => tr!("Картинка за вашей страницей профиля.", "The picture behind your profile page."),
                    Slot::MiniBackground => tr!("Фон карточки, которую друзья видят при наведении на ваше имя.", "The background of the card friends see when they point at your name."),
                    Slot::Frame => tr!("Рамка вокруг аватара - видна в профиле, чате и списках друзей.", "The frame around the avatar - seen in the profile, chat and friend lists."),
                    Slot::Animated => tr!("Движущийся аватар вместо обычной картинки.", "A moving avatar instead of the usual picture."),
                });
                let size = if tab < 2 { egui::vec2(170.0, 96.0) } else { egui::vec2(96.0, 96.0) };
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(12.0, 12.0);
                    if tile(ui, size, "", tr!("Без него", "Nothing"), *worn == 0) {
                        set = Some(Set::Item(slot, 0));
                    }
                    for i in items {
                        if tile(ui, size, &i.image, &i.name, *worn == i.id) {
                            set = Some(Set::Item(slot, i.id));
                        }
                    }
                });
                ui.add_space(12.0);
                shop = theme::text_link(ui, tr!("Больше - в магазине очков", "More in the Points Shop")).clicked();
            }
            4 => {
                hint(ui, tr!("Цвета вашей страницы профиля: их видят все, кто ее открывает.", "The colors of your profile page: everyone who opens it sees them."));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(12.0, 12.0);
                    for t in &look.themes {
                        let size = egui::vec2(150.0, 84.0);
                        let (hit, at) = tile_at(ui, size, "", theme_name(t), *t == look.theme);
                        crate::profileui::theme_sample(ui, at.shrink(2.0), t);
                        if hit {
                            set = Some(Set::Theme(t.clone()));
                        }
                    }
                });
            }
            _ => {
                hint(ui, tr!("Значок рядом с уровнем в профиле.", "The badge beside the level in the profile."));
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
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(12.0, 12.0);
                            for x in b.list.iter().filter(|x| !x.icon.is_empty()) {
                                // A foil badge has the same game: only the usual one is offered.
                                let Some(id) = look.badges.iter().find(|i| !x.foil && if x.appid != 0 { i.appid == x.appid } else { i.appid == 0 && i.badge == x.badge }) else { continue };
                                if tile(ui, egui::vec2(80.0, 80.0), &x.icon, &x.title, look.favorite == Some(*id)) {
                                    set = Some(Set::Badge(*id));
                                }
                            }
                        });
                    }
                }
            }
        }
        if shop {
            self.open_points();
        }
        if let Some(s) = set {
            if crate::exp::on() {
                self.net.lock().unwrap().profile_look = None;
                let _ = self.tx.send(Cmd::LookSet(s));
            } else {
                self.net.lock().unwrap().profile_edit_msg = Some(crate::exp::HINT().to_string());
            }
        }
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
            let mut c = SteamClient::new().unwrap();
            c.restore_session().await.unwrap();
            let l = load(&c).await.unwrap();
            println!("{:?} themes {:?} now {:?} badges {} favorite {}", l.slots.each_ref().map(|s| (s.0.len(), s.1 != 0)), l.themes, l.theme, l.badges.len(), l.favorite.is_some());
        });
    }
}
