//! Editing own profile inside the program (like "Edit profile" in Steam):
//! name, real name, custom URL, "about me", country; avatar; privacy settings.
//! And own nickname for a friend. All actions go through the community site with our web session.

use crate::net::{Cmd, NetState};
use crate::LauncherApp;
use aurelia::steam_client::SteamClient;
use eframe::egui;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Privacy {
    /// 1 - only me, 2 - friends, 3 - everyone.
    pub profile: u8,
    pub inventory: u8,
    pub gifts: u8,
    pub games: u8,
    pub playtime: u8,
    pub friends: u8,
    /// Comments: 1 - everyone, 0 - friends, 2 - nobody (only me).
    pub comments: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProfileEdit {
    pub persona: String,
    pub real_name: String,
    pub custom_url: String,
    pub summary: String,
    pub country: String,
    pub country_name: String,
    pub state: String,
    pub city: String,
    pub avatar_hash: String,
    pub privacy: Privacy,
    /// "Hide profile awards" as set on Steam: sent back unchanged when the profile is saved.
    pub hide_awards: bool,
}

fn unescape_attr(s: &str) -> String {
    crate::util::html_unescape(s)
}

/// Data from the data-profile-edit attribute of the /edit/info page.
pub fn parse(html: &str) -> Option<ProfileEdit> {
    let i = html.find("data-profile-edit=\"")? + "data-profile-edit=\"".len();
    let j = html[i..].find('"')? + i;
    let v: serde_json::Value = serde_json::from_str(&unescape_attr(&html[i..j])).ok()?;
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let loc = &v["LocationData"];
    let l = |k: &str| loc[k].as_str().unwrap_or("").to_string();
    let p = &v["Privacy"]["PrivacySettings"];
    let n = |k: &str| p[k].as_u64().unwrap_or(3) as u8;
    Some(ProfileEdit {
        persona: s("strPersonaName"),
        real_name: s("strRealName"),
        custom_url: s("strCustomURL"),
        summary: s("strSummary"),
        country: l("locCountryCode"),
        country_name: l("locCountry"),
        state: l("locStateCode"),
        city: l("locCityCode"),
        avatar_hash: s("strAvatarHash"),
        hide_awards: v["ProfilePreferences"]["hide_profile_awards"].as_u64().unwrap_or(0) == 1,
        privacy: Privacy {
            profile: n("PrivacyProfile"),
            inventory: n("PrivacyInventory"),
            gifts: n("PrivacyInventoryGifts"),
            games: n("PrivacyOwnedGames"),
            playtime: n("PrivacyPlaytime"),
            friends: n("PrivacyFriendsList"),
            comments: v["Privacy"]["eCommentPermission"].as_u64().unwrap_or(1) as u8,
        },
    })
}

pub async fn load(c: &SteamClient) -> Result<ProfileEdit, String> {
    let me = c.my_steam_id().ok_or(tr!("нет входа", "not logged in"))?;
    let web = crate::webapi::web_session(c).await?;
    let t = web.get_text(&format!("https://steamcommunity.com/profiles/{me}/edit/info?l={}", crate::lang::steam())).await.map_err(|e| format!("{e:#}"))?;
    parse(&t).ok_or_else(|| tr!("Steam не отдал данные профиля.", "Steam did not return the profile data.").to_string())
}

fn check(status: u16, body: &str) -> Result<(), String> {
    if status >= 400 {
        return Err(trf!("Steam ответил {status}", "Steam answered {status}"));
    }
    match serde_json::from_str::<serde_json::Value>(body) {
        Ok(v) if v["success"].as_i64() == Some(1) || v["success"].as_bool() == Some(true) => Ok(()),
        Ok(v) => Err(v["errmsg"].as_str().or(v["message"].as_str()).map(String::from).unwrap_or_else(|| trf!("Steam отказал (код {})", "Steam refused (code {})", v["success"]))),
        Err(_) => Err(tr!("Steam ответил не так, как ожидалось", "Steam answered unexpectedly").into()),
    }
}

/// Save name, URL, "about me", location.
pub async fn save(c: &SteamClient, e: &ProfileEdit) -> Result<(), String> {
    let me = c.my_steam_id().ok_or(tr!("нет входа", "not logged in"))?;
    let web = crate::webapi::web_session(c).await?;
    let fields = [
        ("sessionID", web.sessionid().to_string()),
        ("type", "profileSave".into()),
        // Steam no longer has profile web links; its own page sends these empty too.
        ("weblink_1_title", String::new()),
        ("weblink_1_url", String::new()),
        ("weblink_2_title", String::new()),
        ("weblink_2_url", String::new()),
        ("weblink_3_title", String::new()),
        ("weblink_3_url", String::new()),
        ("personaName", e.persona.clone()),
        ("real_name", e.real_name.clone()),
        ("customURL", e.custom_url.clone()),
        ("country", e.country.clone()),
        ("state", e.state.clone()),
        ("city", e.city.clone()),
        ("summary", e.summary.clone()),
        // Kept as it is on Steam (it was reset to "show" before).
        ("hide_profile_awards", if e.hide_awards { "1" } else { "0" }.into()),
        ("json", "1".into()),
    ];
    let page = format!("https://steamcommunity.com/profiles/{me}/edit/info");
    let (st, body) = web.post_form_text(&format!("https://steamcommunity.com/profiles/{me}/edit/"), &fields, &page).await.map_err(|e| format!("{e:#}"))?;
    check(st, &body)
}

/// Privacy settings.
pub async fn save_privacy(c: &SteamClient, p: &Privacy) -> Result<(), String> {
    let me = c.my_steam_id().ok_or(tr!("нет входа", "not logged in"))?;
    let web = crate::webapi::web_session(c).await?;
    let privacy = serde_json::json!({
        "PrivacyProfile": p.profile,
        "PrivacyInventory": p.inventory,
        "PrivacyInventoryGifts": p.gifts,
        "PrivacyOwnedGames": p.games,
        "PrivacyPlaytime": p.playtime,
        "PrivacyFriendsList": p.friends,
    });
    let fields = [
        ("sessionid", web.sessionid().to_string()),
        ("Privacy", privacy.to_string()),
        ("eCommentPermission", p.comments.to_string()),
    ];
    let page = format!("https://steamcommunity.com/profiles/{me}/edit/settings");
    let (st, body) = web.post_form_text(&format!("https://steamcommunity.com/profiles/{me}/ajaxsetprivacy/"), &fields, &page).await.map_err(|e| format!("{e:#}"))?;
    check(st, &body)
}

/// Upload a new avatar (jpg/png, like "Upload avatar" on the site).
pub async fn upload_avatar(c: &SteamClient, path: &std::path::Path) -> Result<(), String> {
    let me = c.my_steam_id().ok_or(tr!("нет входа", "not logged in"))?;
    let bytes = crate::util::read_limited(path, 1 << 20)
        .map_err(|e| e.to_string())?
        .ok_or(tr!("Файл больше 1 МБ: Steam такой аватар не примет.", "The file is over 1 MB: Steam does not accept such an avatar."))?;
    let web = crate::webapi::web_session(c).await?;
    let boundary = format!("----vaporust{}", chrono::Utc::now().timestamp_millis());
    let mut body = Vec::new();
    let mut field = |name: &str, value: &str| {
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
    };
    field("MAX_FILE_SIZE", &(1024 * 1024).to_string());
    field("type", "player_avatar_image");
    field("sId", &me.to_string());
    field("sessionid", web.sessionid());
    field("doSub", "1");
    field("json", "1");
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "avatar.jpg".into());
    let mime = if name.to_lowercase().ends_with(".png") { "image/png" } else { "image/jpeg" };
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"avatar\"; filename=\"{name}\"\r\nContent-Type: {mime}\r\n\r\n").as_bytes(),
    );
    body.extend_from_slice(&bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let page = format!("https://steamcommunity.com/profiles/{me}/edit/avatar");
    let (st, text) = web
        .post_raw(
            "https://steamcommunity.com/actions/FileUploader/",
            &format!("multipart/form-data; boundary={boundary}"),
            body,
            &page,
            &[],
        )
        .await
        .map_err(|e| format!("{e:#}"))?;
    check(st, &text)
}

/// Own nickname for a friend (visible only to you), empty - remove.
pub async fn set_nickname(c: &SteamClient, friend: u64, nick: &str) -> Result<(), String> {
    let web = crate::webapi::web_session(c).await?;
    let fields = [("nickname", nick.to_string()), ("sessionid", web.sessionid().to_string())];
    let page = format!("https://steamcommunity.com/profiles/{friend}/");
    let (st, body) = web
        .post_form_text(&format!("https://steamcommunity.com/profiles/{friend}/ajaxsetnickname/"), &fields, &page)
        .await
        .map_err(|e| format!("{e:#}"))?;
    if st >= 400 {
        return Err(trf!("Steam ответил {st}", "Steam answered {st}"));
    }
    match serde_json::from_str::<serde_json::Value>(&body) {
        Ok(v) if v["success"].as_i64() == Some(1) || v["success"].as_bool() == Some(true) => Ok(()),
        Ok(v) => Err(trf!("Steam отказал (код {})", "Steam refused (code {})", v["success"])),
        Err(_) => Ok(()),
    }
}

/// Countries of the profile: (code, name).
fn countries() -> Vec<(&'static str, &'static str)> {
    let mut v = vec![
        ("AE", tr!("ОАЭ", "United Arab Emirates")),
        ("AF", tr!("Афганистан", "Afghanistan")),
        ("AL", tr!("Албания", "Albania")),
        ("AM", tr!("Армения", "Armenia")),
        ("AO", tr!("Ангола", "Angola")),
        ("AR", tr!("Аргентина", "Argentina")),
        ("AT", tr!("Австрия", "Austria")),
        ("AU", tr!("Австралия", "Australia")),
        ("AZ", tr!("Азербайджан", "Azerbaijan")),
        ("BA", tr!("Босния и Герцеговина", "Bosnia & Herzegovina")),
        ("BD", tr!("Бангладеш", "Bangladesh")),
        ("BE", tr!("Бельгия", "Belgium")),
        ("BG", tr!("Болгария", "Bulgaria")),
        ("BH", tr!("Бахрейн", "Bahrain")),
        ("BO", tr!("Боливия", "Bolivia")),
        ("BR", tr!("Бразилия", "Brazil")),
        ("BY", tr!("Беларусь", "Belarus")),
        ("CA", tr!("Канада", "Canada")),
        ("CH", tr!("Швейцария", "Switzerland")),
        ("CL", tr!("Чили", "Chile")),
        ("CN", tr!("Китай", "China")),
        ("CO", tr!("Колумбия", "Colombia")),
        ("CR", tr!("Коста-Рика", "Costa Rica")),
        ("CU", tr!("Куба", "Cuba")),
        ("CY", tr!("Кипр", "Cyprus")),
        ("CZ", tr!("Чехия", "Czechia")),
        ("DE", tr!("Германия", "Germany")),
        ("DK", tr!("Дания", "Denmark")),
        ("DO", tr!("Доминиканская Республика", "Dominican Republic")),
        ("DZ", tr!("Алжир", "Algeria")),
        ("EC", tr!("Эквадор", "Ecuador")),
        ("EE", tr!("Эстония", "Estonia")),
        ("EG", tr!("Египет", "Egypt")),
        ("ES", tr!("Испания", "Spain")),
        ("ET", tr!("Эфиопия", "Ethiopia")),
        ("FI", tr!("Финляндия", "Finland")),
        ("FR", tr!("Франция", "France")),
        ("GB", tr!("Великобритания", "United Kingdom")),
        ("GE", tr!("Грузия", "Georgia")),
        ("GH", tr!("Гана", "Ghana")),
        ("GR", tr!("Греция", "Greece")),
        ("GT", tr!("Гватемала", "Guatemala")),
        ("HK", tr!("Гонконг (САР)", "Hong Kong SAR China")),
        ("HN", tr!("Гондурас", "Honduras")),
        ("HR", tr!("Хорватия", "Croatia")),
        ("HU", tr!("Венгрия", "Hungary")),
        ("ID", tr!("Индонезия", "Indonesia")),
        ("IE", tr!("Ирландия", "Ireland")),
        ("IL", tr!("Израиль", "Israel")),
        ("IN", tr!("Индия", "India")),
        ("IQ", tr!("Ирак", "Iraq")),
        ("IR", tr!("Иран", "Iran")),
        ("IS", tr!("Исландия", "Iceland")),
        ("IT", tr!("Италия", "Italy")),
        ("JM", tr!("Ямайка", "Jamaica")),
        ("JO", tr!("Иордания", "Jordan")),
        ("JP", tr!("Япония", "Japan")),
        ("KE", tr!("Кения", "Kenya")),
        ("KG", tr!("Киргизия", "Kyrgyzstan")),
        ("KH", tr!("Камбоджа", "Cambodia")),
        ("KR", tr!("Республика Корея", "South Korea")),
        ("KW", tr!("Кувейт", "Kuwait")),
        ("KZ", tr!("Казахстан", "Kazakhstan")),
        ("LA", tr!("Лаос", "Laos")),
        ("LB", tr!("Ливан", "Lebanon")),
        ("LK", tr!("Шри-Ланка", "Sri Lanka")),
        ("LT", tr!("Литва", "Lithuania")),
        ("LU", tr!("Люксембург", "Luxembourg")),
        ("LV", tr!("Латвия", "Latvia")),
        ("LY", tr!("Ливия", "Libya")),
        ("MA", tr!("Марокко", "Morocco")),
        ("MD", tr!("Молдова", "Moldova")),
        ("ME", tr!("Черногория", "Montenegro")),
        ("MG", tr!("Мадагаскар", "Madagascar")),
        ("MK", tr!("Северная Македония", "North Macedonia")),
        ("MM", tr!("Мьянма (Бирма)", "Myanmar (Burma)")),
        ("MN", tr!("Монголия", "Mongolia")),
        ("MT", tr!("Мальта", "Malta")),
        ("MX", tr!("Мексика", "Mexico")),
        ("MY", tr!("Малайзия", "Malaysia")),
        ("NG", tr!("Нигерия", "Nigeria")),
        ("NI", tr!("Никарагуа", "Nicaragua")),
        ("NL", tr!("Нидерланды", "Netherlands")),
        ("NO", tr!("Норвегия", "Norway")),
        ("NP", tr!("Непал", "Nepal")),
        ("NZ", tr!("Новая Зеландия", "New Zealand")),
        ("OM", tr!("Оман", "Oman")),
        ("PA", tr!("Панама", "Panama")),
        ("PE", tr!("Перу", "Peru")),
        ("PH", tr!("Филиппины", "Philippines")),
        ("PK", tr!("Пакистан", "Pakistan")),
        ("PL", tr!("Польша", "Poland")),
        ("PS", tr!("Палестинские территории", "Palestinian Territories")),
        ("PT", tr!("Португалия", "Portugal")),
        ("PY", tr!("Парагвай", "Paraguay")),
        ("QA", tr!("Катар", "Qatar")),
        ("RO", tr!("Румыния", "Romania")),
        ("RS", tr!("Сербия", "Serbia")),
        ("RU", tr!("Россия", "Russia")),
        ("SA", tr!("Саудовская Аравия", "Saudi Arabia")),
        ("SE", tr!("Швеция", "Sweden")),
        ("SG", tr!("Сингапур", "Singapore")),
        ("SI", tr!("Словения", "Slovenia")),
        ("SK", tr!("Словакия", "Slovakia")),
        ("SN", tr!("Сенегал", "Senegal")),
        ("SV", tr!("Сальвадор", "El Salvador")),
        ("SY", tr!("Сирия", "Syria")),
        ("TH", tr!("Таиланд", "Thailand")),
        ("TJ", tr!("Таджикистан", "Tajikistan")),
        ("TM", tr!("Туркменистан", "Turkmenistan")),
        ("TN", tr!("Тунис", "Tunisia")),
        ("TR", tr!("Турция", "Türkiye")),
        ("TW", tr!("Тайвань", "Taiwan")),
        ("TZ", tr!("Танзания", "Tanzania")),
        ("UA", tr!("Украина", "Ukraine")),
        ("UG", tr!("Уганда", "Uganda")),
        ("US", tr!("Соединенные Штаты", "United States")),
        ("UY", tr!("Уругвай", "Uruguay")),
        ("UZ", tr!("Узбекистан", "Uzbekistan")),
        ("VE", tr!("Венесуэла", "Venezuela")),
        ("VN", tr!("Вьетнам", "Vietnam")),
        ("YE", tr!("Йемен", "Yemen")),
        ("ZA", tr!("Южно-Африканская Республика", "South Africa")),
        ("ZW", tr!("Зимбабве", "Zimbabwe")),
    ];
    v.sort_by_key(|c| c.1);
    v
}

#[derive(Default)]
pub struct EditUi {
    pub data: Option<ProfileEdit>,
    pub original: Option<ProfileEdit>,
    pub asked: bool,
    pub tab: u8,
    pub look_asked: bool,
    /// Sent to Steam: which part (0 profile, 1 avatar, 2 privacy); the form waits for the answer.
    saving: Option<u8>,
}

/// The form after saving part `part`: what was saved comes fresh from Steam, unsaved edits of the
/// other parts (or everything, if Steam refused) stay.
fn after_save(form: ProfileEdit, old: &ProfileEdit, fresh: &ProfileEdit, part: u8, ok: bool) -> ProfileEdit {
    let main = |p: &ProfileEdit| ProfileEdit { privacy: Privacy::default(), avatar_hash: String::new(), ..p.clone() };
    let keep_main = main(&form) != main(old) && !(ok && part == 0);
    let keep_privacy = form.privacy != old.privacy && !(ok && part == 2);
    let privacy = if keep_privacy { form.privacy.clone() } else { fresh.privacy.clone() };
    let base = if keep_main { form } else { fresh.clone() };
    ProfileEdit { privacy, avatar_hash: fresh.avatar_hash.clone(), ..base }
}

#[allow(non_snake_case)]
fn LEVELS() -> [(u8, &'static str); 3] {
    [(3, tr!("Все", "All")), (2, tr!("Только друзья", "Friends only")), (1, tr!("Скрыто (только я)", "Private (only me)"))]
}

fn level(ui: &mut egui::Ui, label: &str, v: &mut u8) {
    ui.label(label);
    egui::ComboBox::from_id_salt(label).selected_text(LEVELS().iter().find(|(n, _)| n == v).map_or("?", |(_, l)| l)).show_ui(ui, |ui| {
        for (n, l) in LEVELS() {
            ui.selectable_value(v, n, l);
        }
    });
    ui.end_row();
}

impl LauncherApp {
    pub(crate) fn open_profile_edit(&mut self) {
        self.close_extras(crate::View::ProfileEdit);
        self.view = crate::View::ProfileEdit;
        self.edit_ui = EditUi::default();
    }

    pub(crate) fn profile_edit_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        if !self.edit_ui.asked {
            self.edit_ui.asked = true;
            let _ = self.tx.send(Cmd::ProfileEditLoad);
        }
        if self.edit_ui.data.is_none() {
            match &net.profile_edit {
                Some(Ok(e)) => {
                    self.edit_ui.data = Some(e.clone());
                    self.edit_ui.original = Some(e.clone());
                }
                Some(Err(e)) => {
                    ui.label(trf!("Не удалось загрузить профиль: {e}", "Could not load the profile: {e}"));
                    if ui.button(tr!("Повторить", "Try again")).clicked() {
                        self.net.lock().unwrap().profile_edit = None;
                        let _ = self.tx.send(Cmd::ProfileEditLoad);
                    }
                    return;
                }
                None => {
                    crate::spin::spinner(ui);
                    return;
                }
            }
        }
        let Some(mut d) = self.edit_ui.data.take() else { return };
        if let (Some(part), Some(answer)) = (self.edit_ui.saving, &net.profile_edit) {
            self.edit_ui.saving = None;
            if let Ok(fresh) = answer {
                let old = self.edit_ui.original.take().unwrap_or_default();
                d = after_save(d, &old, fresh, part, net.profile_edit_ok);
                self.edit_ui.original = Some(fresh.clone());
            }
        }
        let saving = self.edit_ui.saving.is_some();
        let orig = self.edit_ui.original.clone().unwrap_or_default();
        let mut cmd = None;
        crate::theme::page_head(ui, None, tr!("Редактирование профиля", "Edit profile"), |_| {});
        // The section menu on the left, as on the Steam profile edit page.
        egui::SidePanel::left("pe_menu").resizable(false).show_separator_line(false).exact_width(200.0).frame(egui::Frame::none().inner_margin(egui::Margin { left: 0.0, right: 14.0, top: 0.0, bottom: 0.0 })).show_inside(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut group = |ui: &mut egui::Ui, title: &str, items: &[(u8, &str)]| {
                crate::theme::caps_title(ui, title, None);
                for (i, t) in items {
                    if crate::theme::side_item(ui, self.edit_ui.tab == *i, t, None).clicked() {
                        self.edit_ui.tab = *i;
                        self.net.lock().unwrap().profile_edit_msg = None;
                    }
                }
                ui.add_space(12.0);
            };
            group(ui, tr!("Профиль", "Profile"), &[(0, tr!("Основное", "General")), (1, tr!("Аватар", "Avatar")), (2, tr!("Приватность", "Privacy Settings"))]);
            group(ui, tr!("Оформление", "Look"), &[
                (3, tr!("Фон профиля", "Profile background")),
                (4, tr!("Мини-профиль", "Mini profile")),
                (5, tr!("Рамка аватара", "Avatar frame")),
                (6, tr!("Анимированный аватар", "Animated avatar")),
                (7, tr!("Тема", "Theme")),
                (8, tr!("Избранный значок", "Featured badge")),
            ]);
        });
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(760.0));
            if saving {
                crate::spin::spinner(ui);
                ui.disable();
            }
            match self.edit_ui.tab {
                0 => {
                    egui::Grid::new("pe_main").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                        ui.label(tr!("Имя профиля", "Profile name"));
                        ui.add(egui::TextEdit::singleline(&mut d.persona).desired_width(360.0));
                        ui.end_row();
                        ui.label(tr!("Настоящее имя", "Real name"));
                        ui.add(egui::TextEdit::singleline(&mut d.real_name).desired_width(360.0).hint_text(tr!("необязательно", "optional")));
                        ui.end_row();
                        ui.label(tr!("Свой адрес", "Custom URL"));
                        ui.horizontal(|ui| {
                            ui.weak("steamcommunity.com/id/");
                            ui.add(egui::TextEdit::singleline(&mut d.custom_url).desired_width(200.0).hint_text(tr!("необязательно", "optional")));
                        });
                        ui.end_row();
                        ui.label(tr!("Страна", "Country"));
                        ui.horizontal(|ui| {
                            let all = countries();
                            let name = |c: &str| all.iter().find(|(k, _)| *k == c).map(|c| c.1);
                            let now = if d.country.is_empty() { tr!("Не показывать", "Do not show").to_string() } else { name(&d.country).map_or_else(|| if d.country_name.is_empty() { d.country.clone() } else { d.country_name.clone() }, str::to_string) };
                            egui::ComboBox::from_id_salt("pe_country").selected_text(now).width(240.0).height(320.0).show_ui(ui, |ui| {
                                ui.selectable_value(&mut d.country, String::new(), tr!("Не показывать", "Do not show"));
                                for (k, n) in &all {
                                    ui.selectable_value(&mut d.country, k.to_string(), *n);
                                }
                            });
                        });
                        ui.end_row();
                        ui.label(tr!("О себе", "Summary"));
                        ui.add(egui::TextEdit::multiline(&mut d.summary).desired_width(460.0).desired_rows(6));
                        ui.end_row();
                    });
                    ui.add_space(8.0);
                    let changed = d.persona != orig.persona
                        || d.real_name != orig.real_name
                        || d.custom_url != orig.custom_url
                        || d.summary != orig.summary
                        || d.country != orig.country;
                    ui.horizontal(|ui| {
                        if ui.add_enabled(changed && !d.persona.trim().is_empty(), egui::Button::new(tr!("Сохранить", "Save"))).clicked() {
                            if d.country != orig.country {
                                d.state.clear();
                                d.city.clear();
                            }
                            cmd = Some(Cmd::ProfileEditSave(d.clone()));
                        }
                        if changed && ui.button(tr!("Вернуть как было", "Revert")).clicked() {
                            d = orig.clone();
                        }
                    });
                    ui.weak(tr!("Изменения увидят все, кто открывает ваш профиль.", "Everyone who opens your profile sees the changes."));
                }
                1 => {
                    if !d.avatar_hash.is_empty() {
                        ui.add(
                            egui::Image::new(format!("https://avatars.fastly.steamstatic.com/{}_full.jpg", d.avatar_hash))
                                .fit_to_exact_size(egui::vec2(184.0, 184.0))
                                .rounding(4.0),
                        );
                    }
                    ui.add_space(6.0);
                    ui.label(tr!("Картинка JPG или PNG до 1 МБ; Steam сам сделает ее квадратной 184 x 184.", "A JPG or PNG image up to 1 MB; Steam makes it a 184 x 184 square itself."));
                    if ui.button(tr!("Выбрать картинку и загрузить...", "Choose an image and upload...")).clicked() {
                        if let Some(p) = rfd::FileDialog::new().add_filter(tr!("Картинка", "Image"), &["jpg", "jpeg", "png"]).pick_file() {
                            cmd = Some(Cmd::AvatarUpload(p));
                        }
                    }
                    ui.weak(tr!("Анимированные аватары и рамки покупаются в магазине очков.", "Animated avatars and frames are bought in the Points Shop."));
                }
                2 => {
                    egui::Grid::new("pe_priv").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                        level(ui, tr!("Мой профиль", "My profile"), &mut d.privacy.profile);
                        level(ui, tr!("Список игр", "Game list"), &mut d.privacy.games);
                        level(ui, tr!("Время в играх", "Playtime"), &mut d.privacy.playtime);
                        level(ui, tr!("Список друзей", "Friend list"), &mut d.privacy.friends);
                        level(ui, tr!("Инвентарь", "Inventory"), &mut d.privacy.inventory);
                        level(ui, tr!("Подарки в инвентаре", "Gifts in the inventory"), &mut d.privacy.gifts);
                        ui.label(tr!("Комментарии в профиле", "Profile comments"));
                        let names = [(1u8, tr!("Все", "All")), (0, tr!("Только друзья", "Friends only")), (2, tr!("Никто", "Nobody"))];
                        egui::ComboBox::from_id_salt("pe_comments")
                            .selected_text(names.iter().find(|(n, _)| *n == d.privacy.comments).map_or("?", |(_, l)| l))
                            .show_ui(ui, |ui| {
                                for (n, l) in names {
                                    ui.selectable_value(&mut d.privacy.comments, n, l);
                                }
                            });
                        ui.end_row();
                    });
                    ui.add_space(8.0);
                    let changed = d.privacy != orig.privacy;
                    ui.horizontal(|ui| {
                        if ui.add_enabled(changed, egui::Button::new(tr!("Сохранить", "Save"))).clicked() {
                            cmd = Some(Cmd::PrivacySave(d.privacy.clone()));
                        }
                        if changed && ui.button(tr!("Вернуть как было", "Revert")).clicked() {
                            d.privacy = orig.privacy.clone();
                        }
                    });
                    ui.weak(tr!("«Скрыто» у профиля прячет почти все: игры, друзей, комментарии.", "\"Private\" on the profile hides almost everything: games, friends, comments."));
                }
                _ => {}
            }
            if self.edit_ui.tab > 2 {
                let tab = self.edit_ui.tab - 3;
                self.profile_look_tab(ui, tab, net);
            }
            if let Some(m) = &net.profile_edit_msg {
                ui.add_space(6.0);
                ui.label(m);
            }
        });
        if let Some(c) = cmd {
            // The network task saves and reads the profile again; the form waits for that answer.
            self.edit_ui.saving = Some(match c {
                Cmd::AvatarUpload(_) => 1,
                Cmd::PrivacySave(_) => 2,
                _ => 0,
            });
            let mut n = self.net.lock().unwrap();
            n.profile_edit = None;
            n.profile_edit_msg = None;
            drop(n);
            let _ = self.tx.send(c);
        }
        self.edit_ui.data = Some(d);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn saving_one_part_keeps_edits_of_the_other() {
        use super::*;
        let old = ProfileEdit { persona: "a".into(), avatar_hash: "1".into(), ..Default::default() };
        let form = ProfileEdit { persona: "b".into(), privacy: Privacy { games: 2, ..Default::default() }, ..old.clone() };
        // The profile is saved: the name is what Steam returned, the privacy edit is still there.
        let fresh = ProfileEdit { persona: "b!".into(), avatar_hash: "2".into(), ..Default::default() };
        let r = after_save(form.clone(), &old, &fresh, 0, true);
        assert_eq!((r.persona.as_str(), r.privacy.games, r.avatar_hash.as_str()), ("b!", 2, "2"));
        // Steam refused: nothing the user typed is lost.
        let r = after_save(form, &old, &old, 0, false);
        assert_eq!((r.persona.as_str(), r.privacy.games), ("b", 2));
    }

    #[test]
    fn parse_attr() {
        let html = r#"<div id="profile_edit_config" data-profile-edit="{&quot;strPersonaName&quot;:&quot;Имя&quot;,&quot;strCustomURL&quot;:&quot;&quot;,&quot;strRealName&quot;:&quot;&quot;,&quot;strSummary&quot;:&quot;a &amp; b&quot;,&quot;strAvatarHash&quot;:&quot;ab&quot;,&quot;LocationData&quot;:{&quot;locCountry&quot;:&quot;Россия&quot;,&quot;locCountryCode&quot;:&quot;RU&quot;,&quot;locStateCode&quot;:&quot;&quot;,&quot;locCityCode&quot;:&quot;&quot;},&quot;Privacy&quot;:{&quot;PrivacySettings&quot;:{&quot;PrivacyProfile&quot;:3,&quot;PrivacyInventory&quot;:2,&quot;PrivacyInventoryGifts&quot;:1,&quot;PrivacyOwnedGames&quot;:3,&quot;PrivacyPlaytime&quot;:3,&quot;PrivacyFriendsList&quot;:3},&quot;eCommentPermission&quot;:1}}"></div>"#;
        let e = super::parse(html).unwrap();
        assert_eq!(e.persona, "Имя");
        assert_eq!(e.summary, "a & b");
        assert_eq!(e.country, "RU");
        assert_eq!(e.privacy.inventory, 2);
        assert_eq!(e.privacy.gifts, 1);
        assert_eq!(e.privacy.comments, 1);
    }
}

#[cfg(test)]
mod live {
    /// Read only: own profile data for editing (name and privacy are not printed).
    #[test]
    #[ignore]
    fn profile_edit_load_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = aurelia::steam_client::SteamClient::new().unwrap();
            c.restore_session().await.unwrap();
            let e = super::load(&c).await.unwrap();
            println!("has name: {}, summary: {} chars, avatar: {}, profile privacy: {}", !e.persona.is_empty(), e.summary.chars().count(), !e.avatar_hash.is_empty(), e.privacy.profile);
        });
    }
}

#[cfg(test)]
mod keys_live {
    /// Read only: the key names of the profile-edit data (values are not printed).
    #[test]
    #[ignore]
    fn profile_edit_keys_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = aurelia::steam_client::SteamClient::new().unwrap();
            c.restore_session().await.unwrap();
            let me = c.my_steam_id().unwrap();
            let web = crate::webapi::web_session(&c).await.unwrap();
            let t = web.get_text(&format!("https://steamcommunity.com/profiles/{me}/edit/info?l=english")).await.unwrap();
            let i = t.find("data-profile-edit=\"").unwrap() + "data-profile-edit=\"".len();
            let j = t[i..].find('"').unwrap() + i;
            let v: serde_json::Value = serde_json::from_str(&crate::util::html_unescape(&t[i..j])).unwrap();
            fn walk(v: &serde_json::Value, path: &str) {
                match v {
                    serde_json::Value::Object(m) => {
                        for (k, x) in m {
                            walk(x, &format!("{path}/{k}"));
                        }
                    }
                    serde_json::Value::Array(a) => {
                        println!("{path} [array {}]", a.len());
                        if let Some(x) = a.first() {
                            walk(x, &format!("{path}[0]"));
                        }
                    }
                    other => println!("{path} : {}", match other { serde_json::Value::String(_) => "string", serde_json::Value::Bool(_) => "bool", serde_json::Value::Number(_) => "number", _ => "null" }),
                }
            }
            walk(&v, "");
        });
    }
}
