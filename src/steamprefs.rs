//! Settings that Steam keeps for the account and not on the PC: which games are marked as private,
//! what the bell, the desktop client and the phone report, and the store preferences
//! (kinds of products, hidden tags, sensitive content, platforms, text filter).

use crate::util::Locked as _;
use std::collections::{BTreeMap, HashSet};

use steam::steam_client::SteamClient;
use eframe::egui;

use crate::net::{Cmd, NetState};
use crate::settingsui::{item, on_off, searching, sub};
use crate::{theme, LauncherApp};

/// The preferences page of the store: every checkbox by its name ("os_windows", "home:software",
/// "store:5", "community:5"), the chat filter (1-3) and the hidden tags.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StorePrefs {
    pub on: BTreeMap<String, bool>,
    pub text_filter: u8,
    pub tags: Vec<String>,
}

/// The form of the page a changed setting belongs to: Steam saves each of them separately.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    General,
    Search,
    Home,
    Tags,
    Sensitive,
    TextFilter,
}

#[derive(Clone, Debug)]
pub enum PrefCmd {
    /// Private games: asked once after the login.
    Load,
    Private(u32, bool),
    LoadNotif,
    Notif(u32, u32),
    LoadStore,
    SaveStore(Form, StorePrefs),
}

#[derive(Clone, Default)]
pub struct State {
    pub private: HashSet<u32>,
    pub notif: Option<Result<BTreeMap<u32, u32>, String>>,
    pub store: Option<Result<StorePrefs, String>>,
}

/// Where a notification comes: the bits of `notification_targets`.
const BELL: u32 = 1;
const PHONE: u32 = 2;
const DESKTOP: u32 = 8;

pub fn parse_store(html: &str) -> Result<StorePrefs, String> {
    let mut p = StorePrefs::default();
    for tag in html.split("<input ").skip(1) {
        let tag = tag.split('>').next().unwrap_or("");
        let attr = |n: &str| crate::util::between(tag, &format!("{n}=\""), "\"").unwrap_or("").to_string();
        let on = tag.split_whitespace().any(|w| w.trim_end_matches('/').split('=').next() == Some("checked"));
        let (id, value) = (attr("id"), attr("value"));
        match attr("name").as_str() {
            "home_settings" => {
                p.on.insert(format!("home:{value}"), on);
            }
            "community_text_filter_setting" if on => p.text_filter = value.parse().unwrap_or(0),
            _ if tag.contains("content_descriptor_checkbox") => {
                let part = if id.ends_with("_community") { "community" } else { "store" };
                p.on.insert(format!("{part}:{value}"), on);
            }
            _ if ["preferences_checkbox", "search_preferences_checkbox", "community_preferences_checkbox"].iter().any(|c| tag.contains(&format!("\"{c}\""))) => {
                p.on.insert(id, on);
            }
            _ => {}
        }
    }
    // The hidden tags are put in by the script of the page.
    for s in html.split("AddTag( $J(").skip(1) {
        let line = s.lines().next().unwrap_or("");
        let Some(rest) = line.split_once("),").map(|x| x.1.trim_start()) else { continue };
        if !rest.starts_with('"') {
            continue;
        }
        if let Some(Ok(t)) = serde_json::Deserializer::from_str(rest).into_iter::<String>().next() {
            p.tags.push(t);
        }
    }
    if p.on.contains_key("os_windows") {
        Ok(p)
    } else {
        Err(tr!("Steam не показал настройки магазина", "Steam did not show the store preferences").into())
    }
}

/// The address and the fields of one form, exactly as the page itself sends them.
pub fn form(f: Form, p: &StorePrefs) -> (&'static str, Vec<(&'static str, String)>) {
    let on = |k: &str| p.on.get(k).copied().unwrap_or(false);
    let bit = |k: &'static str| (k, if on(k) { "1".to_string() } else { "0".to_string() });
    let list = |prefix: &str| p.on.iter().filter(|(_, on)| **on).filter_map(|(k, _)| k.strip_prefix(prefix)).map(String::from).collect::<Vec<_>>();
    match f {
        Form::General => {
            let mut v: Vec<_> = ["os_windows", "os_mac", "os_linux", "hide_store_broadcast", "disable_microtrailers", "disable_animated_marketing"].into_iter().map(bit).collect();
            v.push(("provide_deck_feedback", if on("provide_deck_feedback") { "1" } else { "2" }.into()));
            ("savepreferences", v)
        }
        Form::Search => ("savesearchpreferences", ["hide_owned", "hide_ignored", "hide_wishlist", "infiniscroll"].into_iter().map(bit).collect()),
        Form::Home => ("savehomeviewpreferences", list("home:").into_iter().map(|v| ("home_preferences[]", v)).collect()),
        Form::Tags => ("savetagpreferences", p.tags.iter().map(|t| ("downvoted_tags[]", t.clone())).collect()),
        // A checked box on the page means "hide".
        Form::Sensitive => {
            let mut v: Vec<_> = list("store:").into_iter().map(|v| ("hidden_descids_store[]", v)).collect();
            v.extend(list("community:").into_iter().map(|v| ("hidden_descids_community[]", v)));
            ("savecontentdescriptorpreferences", v)
        }
        Form::TextFilter => ("savecommunitypreferences", vec![("community_text_filter_setting", p.text_filter.to_string()), bit("community_text_filter_ignore_friends")]),
    }
}

async fn load_store(c: &SteamClient) -> Result<StorePrefs, String> {
    let web = crate::webapi::web_session(c).await?;
    let html = web.get_text(&format!("https://store.steampowered.com/account/preferences/?l={}", crate::lang::steam())).await.map_err(|e| format!("{e:#}"))?;
    parse_store(&html)
}

async fn save_store(c: &SteamClient, f: Form, p: &StorePrefs) -> Result<(), String> {
    let web = crate::webapi::web_session(c).await?;
    let (page, mut fields) = form(f, p);
    fields.push(("sessionid", web.sessionid().to_string()));
    let (code, body) = web
        .post_form_text(&format!("https://store.steampowered.com/account/{page}"), &fields, "https://store.steampowered.com/account/preferences/")
        .await
        .map_err(|e| format!("{e:#}"))?;
    let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
    // Some of the forms answer with an empty body.
    if code == 200 && (v["success"].is_null() || v["success"] == 1 || v["success"] == true) {
        Ok(())
    } else {
        Err(trf!("Steam не сохранил настройку (ответ {code})", "Steam did not save the setting (answer {code})"))
    }
}

pub fn parse_notif(v: &serde_json::Value) -> BTreeMap<u32, u32> {
    v["preferences"].as_array().into_iter().flatten().filter_map(|p| Some((p["notification_type"].as_u64()? as u32, p["notification_targets"].as_u64().unwrap_or(0) as u32))).collect()
}

/// Runs a command; the returned closure puts the answer into the state.
pub async fn run(c: &SteamClient, cmd: PrefCmd) -> Box<dyn FnOnce(&mut State) -> Option<String> + Send> {
    match cmd {
        PrefCmd::Load => {
            let r = crate::webapi::get(c, "IAccountPrivateAppsService/GetPrivateAppList/v1", &[]).await;
            Box::new(move |s| {
                if let Ok(v) = r {
                    s.private = v["private_apps"]["appids"].as_array().into_iter().flatten().filter_map(|x| x.as_u64()).map(|x| x as u32).collect();
                }
                None
            })
        }
        PrefCmd::Private(appid, on) => {
            let q = serde_json::json!({"appids": [appid], "private": on});
            let r = crate::webapi::post(c, "IAccountPrivateAppsService/ToggleAppPrivacy/v1", &[("input_json", q.to_string())]).await;
            Box::new(move |s| match r {
                Ok(_) => {
                    if on {
                        s.private.insert(appid);
                    } else {
                        s.private.remove(&appid);
                    }
                    None
                }
                Err(e) => Some(e),
            })
        }
        PrefCmd::LoadNotif => {
            let r = crate::webapi::get(c, "ISteamNotificationService/GetPreferences/v1", &[]).await.map(|v| parse_notif(&v));
            Box::new(move |s| {
                s.notif = Some(r);
                None
            })
        }
        PrefCmd::Notif(kind, targets) => {
            let q = serde_json::json!({"preferences": [{"notification_type": kind, "notification_targets": targets}]});
            let r = crate::webapi::post(c, "ISteamNotificationService/SetPreferences/v1", &[("input_json", q.to_string())]).await;
            Box::new(move |s| match r {
                Ok(_) => {
                    if let Some(Ok(m)) = &mut s.notif {
                        m.insert(kind, targets);
                    }
                    None
                }
                Err(e) => Some(e),
            })
        }
        PrefCmd::LoadStore => {
            let r = load_store(c).await;
            Box::new(move |s| {
                s.store = Some(r);
                None
            })
        }
        PrefCmd::SaveStore(f, p) => {
            let r = save_store(c, f, &p).await;
            Box::new(move |s| match r {
                Ok(()) => {
                    s.store = Some(Ok(p));
                    None
                }
                Err(e) => Some(e),
            })
        }
    }
}

/// The kinds of Steam notifications with our words, in the groups of the Steam page.
fn kinds() -> [(&'static str, Vec<(u32, &'static str)>); 4] {
    [
        (tr!("Личное", "Personal"), vec![
            (5, tr!("Приглашение дружить", "Friend invite")),
            (3, tr!("Комментарии и ответы", "Comments and replies")),
            (4, tr!("Новые предметы в инвентаре", "New inventory items")),
            (2, tr!("Подарки", "Gifts")),
            (9, tr!("Предложения обмена", "Trade offers")),
            (11, tr!("Ответ поддержки Steam", "Reply from Steam Support")),
            (12, tr!("Ваш ход в пошаговой игре", "Your turn in an asynchronous game")),
        ]),
        (tr!("Список желаемого", "Wishlist"), vec![(8, tr!("Скидка на желаемое", "Wishlist item on sale"))]),
        (tr!("Семья Steam", "Steam Family"), vec![
            (16, tr!("Приглашение в семью", "Invitation to a family")),
            (17, tr!("Просьба купить игру", "Purchase request")),
            (15, tr!("Просьба открыть доступ", "Feature access request")),
            (18, tr!("Просьба добавить время", "Playtime request")),
            (19, tr!("Ответ на просьбу купить", "Answer to a purchase request")),
            (20, tr!("Ответ о доступе", "Answer about access")),
            (21, tr!("Ответ о времени", "Answer about playtime")),
            (22, tr!("Просимая игра добавлена", "Requested game was added")),
        ]),
        (tr!("Новости магазина", "Store news"), vec![(6, tr!("Большие распродажи", "Major sales"))]),
    ]
}

impl LauncherApp {
    fn pref(&self, c: PrefCmd) {
        let _ = self.tx.send(Cmd::Prefs(c));
    }

    /// "Mark as private" of a game.
    pub(crate) fn set_private(&self, appid: u32, on: bool) {
        self.pref(PrefCmd::Private(appid, on));
    }

    /// The account's own notification settings, under the settings of Vaporust.
    pub(crate) fn steam_notif_settings(&mut self, ui: &mut egui::Ui, net: &NetState) {
        if net.account.is_none() || searching() {
            return;
        }
        if net.store.locked().first_ask("notif prefs") {
            self.pref(PrefCmd::LoadNotif);
        }
        sub(ui, tr!("Уведомления аккаунта Steam", "Steam account notifications"));
        ui.add(egui::Label::new(egui::RichText::new(tr!("Эти настройки хранит сам Steam: они действуют и в его клиенте, и на телефоне.", "Steam itself keeps these settings: they work in its client and on the phone too.")).size(12.0).color(theme::WEAK)).wrap());
        let map = match &net.prefs.notif {
            None => {
                crate::spin::spinner(ui);
                return;
            }
            Some(Err(e)) => {
                ui.colored_label(theme::ERROR, e);
                return;
            }
            Some(Ok(m)) => m,
        };
        const STEP: f32 = 92.0;
        let cols = [(BELL, tr!("ЛЕНТА", "FEED")), (DESKTOP, tr!("КЛИЕНТ", "DESKTOP")), (PHONE, tr!("ТЕЛЕФОН", "MOBILE"))];
        let x = |right: f32, i: usize| right - 50.0 - STEP * (cols.len() - 1 - i) as f32;
        let mut change = None;
        for (n, (group, rows)) in kinds().into_iter().enumerate() {
            let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), egui::Sense::hover());
            ui.painter().text(egui::pos2(r.left(), r.bottom() - 8.0), egui::Align2::LEFT_CENTER, group, theme::semibold(13.0), theme::TEXT2);
            if n == 0 {
                for (i, c) in cols.iter().enumerate() {
                    ui.painter().text(egui::pos2(x(r.right(), i), r.bottom() - 8.0), egui::Align2::CENTER_CENTER, c.1, theme::semibold(11.5), theme::SECTION);
                }
            }
            for (kind, text) in rows {
                let Some(&targets) = map.get(&kind) else { continue };
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 3.0, theme::lerp_color(theme::BG(), theme::CARD(), 0.7));
                ui.painter().text(r.left_center() + egui::vec2(12.0, 0.0), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(13.5), theme::TEXT);
                for (i, (bit, _)) in cols.iter().enumerate() {
                    let at = egui::Rect::from_center_size(egui::pos2(x(r.right(), i), r.center().y), egui::vec2(34.0, 18.0));
                    let mut a = ui.new_child(egui::UiBuilder::new().id_salt(("notif", kind, i)).max_rect(at));
                    let mut on = targets & bit != 0;
                    // The feed cannot be turned off while the client or the phone reports (as in Steam).
                    let free = *bit != BELL || targets & (DESKTOP | PHONE) == 0;
                    a.add_enabled_ui(free, |ui| {
                        if theme::toggle(ui, &mut on).changed() {
                            change = Some((kind, if on { targets | bit | BELL } else { targets & !bit }));
                        }
                    });
                }
            }
        }
        if let Some((k, t)) = change {
            self.pref(PrefCmd::Notif(k, t));
        }
    }

    /// The store preferences of the account ("Preferences" of the Steam store).
    pub(crate) fn store_prefs(&mut self, ui: &mut egui::Ui, net: &NetState) {
        if net.account.is_none() {
            return;
        }
        if net.store.locked().first_ask("store prefs") {
            self.pref(PrefCmd::LoadStore);
        }
        let old = match &net.prefs.store {
            Some(Ok(p)) => p,
            Some(Err(e)) => {
                if !searching() {
                    ui.colored_label(theme::ERROR, e);
                }
                return;
            }
            None => {
                if !searching() {
                    crate::spin::spinner(ui);
                }
                return;
            }
        };
        let mut p = old.clone();
        let mut save = None;
        // Rows of one form: the key, the caption, the hint, shown inverted.
        let mut rows = |ui: &mut egui::Ui, p: &mut StorePrefs, f: Form, list: &[(&str, &str, &str, bool)]| {
            for (key, title, desc, inverted) in list {
                let Some(v) = p.on.get_mut(*key) else { continue };
                let mut on = *v != *inverted;
                if on_off(ui, title, desc, &mut on) {
                    *v = on != *inverted;
                    save = Some(f);
                }
            }
        };
        sub(ui, tr!("Показывать в магазине", "Show in the store"));
        rows(ui, &mut p, Form::Home, &[
            ("home:early_access", tr!("Ранний доступ", "Early Access"), "", false),
            ("home:prepurchase", tr!("Предзаказы", "Prepurchase"), "", false),
            ("home:software", tr!("Программы", "Software"), "", false),
            ("home:video", tr!("Видео", "Video"), "", false),
            ("home:localized", tr!("Игры без моего языка", "Games without my language"), "", false),
            ("home:virtual_reality", tr!("Виртуальная реальность", "Virtual reality"), "", false),
        ]);
        sub(ui, tr!("Платформы", "Platforms"));
        rows(ui, &mut p, Form::General, &[("os_windows", "Windows", "", false), ("os_mac", "macOS", "", false), ("os_linux", "SteamOS + Linux", "", false)]);
        sub(ui, tr!("Поиск", "Search"));
        rows(ui, &mut p, Form::Search, &[
            ("hide_owned", tr!("Скрывать игры из моей библиотеки", "Hide items in my library"), "", false),
            ("hide_wishlist", tr!("Скрывать игры из списка желаемого", "Hide items on my wishlist"), "", false),
            ("hide_ignored", tr!("Скрывать неинтересные игры", "Hide ignored items"), "", false),
        ]);
        sub(ui, tr!("Видео на страницах", "Video on pages"));
        rows(ui, &mut p, Form::General, &[
            ("hide_store_broadcast", tr!("Показывать трансляции", "Show broadcasts"), "", true),
            ("disable_microtrailers", tr!("Короткие ролики при наведении", "Short clips on hover"), "", true),
            ("disable_animated_marketing", tr!("Анимированные баннеры", "Animated banners"), "", true),
        ]);
        sub(ui, tr!("Деликатный контент", "Mature content"));
        for (id, title) in [
            (5, tr!("Общий контент для взрослых", "General mature content")),
            (2, tr!("Частое насилие или жестокость", "Frequent violence or gore")),
            (1, tr!("Нагота или сексуальный контент", "Some nudity or sexual content")),
            (4, tr!("Частая нагота", "Frequent nudity or sexual content")),
            (3, tr!("Только для взрослых", "Adult only sexual content")),
        ] {
            item(ui, title, tr!("Показывать в магазине и в сообществе", "Show in the store and in the community"), |ui| {
                // Drawn from the right edge.
                for (part, text) in [("community", tr!("сообщество", "community")), ("store", tr!("магазин", "store"))] {
                    let Some(hidden) = p.on.get_mut(&format!("{part}:{id}")) else { continue };
                    let mut show = !*hidden;
                    if theme::toggle(ui, &mut show).changed() {
                        *hidden = !show;
                        save = Some(Form::Sensitive);
                    }
                    ui.label(egui::RichText::new(text).size(12.0).color(theme::WEAK));
                }
            });
        }
        item(ui, tr!("Скрытые метки", "Tags to exclude"), tr!("Игры с этими метками магазин не предлагает (до десяти)", "The store does not suggest games with these tags (up to ten)"), |ui| {
            let full = p.tags.len() >= 10;
            let add = ui.add_enabled(!full, egui::TextEdit::singleline(&mut self.tag_input).hint_text(tr!("Название метки", "Tag name")).desired_width(150.0));
            let word = self.tag_input.trim().to_string();
            if !word.is_empty() && add.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                if !p.tags.iter().any(|t| t.eq_ignore_ascii_case(&word)) {
                    p.tags.push(word);
                    save = Some(Form::Tags);
                }
                self.tag_input.clear();
            }
            let mut drop = None;
            for (i, t) in p.tags.iter().enumerate() {
                if ui.small_button(format!("{t}  ×")).on_hover_text(tr!("Убрать", "Remove")).clicked() {
                    drop = Some(i);
                }
            }
            if let Some(i) = drop {
                p.tags.remove(i);
                save = Some(Form::Tags);
            }
        });
        if let Some(f) = save {
            self.pref(PrefCmd::SaveStore(f, p));
        }
    }

    /// The chat text filter of the account.
    pub(crate) fn text_filter_pref(&mut self, ui: &mut egui::Ui, net: &NetState) {
        if net.account.is_none() {
            return;
        }
        if net.store.locked().first_ask("store prefs") {
            self.pref(PrefCmd::LoadStore);
        }
        let Some(Ok(old)) = &net.prefs.store else { return };
        let mut p = old.clone();
        let mut save = false;
        item(ui, tr!("Фильтр текста", "Text filter"), tr!("Что Steam закрывает звездочками в чатах и играх. Хранится в аккаунте", "What Steam covers with asterisks in chats and games. Kept in the account"), |ui| {
            let names = [(1, tr!("Ругань и оскорбления", "Profanity and slurs")), (2, tr!("Только оскорбления", "Slurs only")), (3, tr!("Не фильтровать", "No filter"))];
            let now = names.iter().find(|n| n.0 == p.text_filter).map_or("", |n| n.1);
            egui::ComboBox::from_id_salt("text_filter").width(190.0).selected_text(now).show_ui(ui, |ui| {
                for (v, name) in names {
                    save |= ui.selectable_value(&mut p.text_filter, v, name).changed();
                }
            });
        });
        if p.text_filter != 3 {
            if let Some(v) = p.on.get_mut("community_text_filter_ignore_friends") {
                save |= on_off(ui, tr!("Не фильтровать друзей", "Do not filter friends"), "", v);
            }
        }
        if save {
            self.pref(PrefCmd::SaveStore(Form::TextFilter, p));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_page_and_forms() {
        let html = r#"<input type="checkbox"  id="descriptor_5_store" class="content_descriptor_checkbox store" value="5" checked>
<input type="checkbox"  id="descriptor_5_community" class="content_descriptor_checkbox community" value="5" >
<input class="home_settings_checkbox" type="checkbox" name="home_settings" value="software" checked/>
<input class="home_settings_checkbox" type="checkbox" name="home_settings" value="video" />
<input class="search_preferences_checkbox" type="checkbox" name="hide_owned" id="hide_owned" value="1" checked="" autocomplete="off" />
<input type="radio" class="community_preferences_radiobutton" name="community_text_filter_setting" id="a" value="1"  >
<input type="radio" class="community_preferences_radiobutton" name="community_text_filter_setting" id="b" value="3" checked >
<input type="checkbox" class="preferences_checkbox" name="os_windows" value="1" id="os_windows" checked>
<script>function AddTag( $elTarget, strTagName, bSave ) {}
AddTag( $J('#tags_downvoted'), "Sports \u0026 Co", false );</script>"#;
        let p = parse_store(html).unwrap();
        assert_eq!(p.on.len(), 6);
        assert!(p.on["store:5"] && !p.on["community:5"] && p.on["home:software"] && !p.on["home:video"] && p.on["hide_owned"]);
        assert_eq!((p.text_filter, p.tags.clone()), (3, vec!["Sports & Co".to_string()]));
        assert_eq!(form(Form::Home, &p).1, vec![("home_preferences[]", "software".to_string())]);
        assert_eq!(form(Form::Sensitive, &p).1, vec![("hidden_descids_store[]", "5".to_string())]);
        assert_eq!(form(Form::General, &p).1[0], ("os_windows", "1".to_string()));
        assert!(parse_store("<html></html>").is_err());
        let n = parse_notif(&serde_json::json!({"preferences":[{"notification_type":8,"notification_targets":3}]}));
        assert_eq!(n[&8], 3);
    }
}
