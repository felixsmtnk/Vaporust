//! Editing own profile inside the program (like "Edit profile" in Steam):
//! name, real name, custom URL, "about me", country; avatar; privacy settings.
//! And own nickname for a friend. All actions go through the community site with our web session.

use crate::net::{Cmd, NetState};
use crate::pagekit;
use crate::theme;
use crate::LauncherApp;
use steam::steam_client::SteamClient;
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
    let me = c.steam_id().ok_or(tr!("нет входа", "not logged in"))?;
    let web = crate::webapi::web_session(c).await?;
    let t = web.get_text(&format!("https://steamcommunity.com/profiles/{me}/edit/info?l={}", crate::lang::steam())).await.map_err(|e| format!("{e:#}"))?;
    parse(&t).ok_or_else(|| tr!("Steam не отдал данные профиля.", "Steam did not return the profile data.").to_string())
}

pub(crate) fn check(status: u16, body: &str) -> Result<(), String> {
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
    let me = c.steam_id().ok_or(tr!("нет входа", "not logged in"))?;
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
    let me = c.steam_id().ok_or(tr!("нет входа", "not logged in"))?;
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
    let me = c.steam_id().ok_or(tr!("нет входа", "not logged in"))?;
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
    /// 0 general, 1 avatar, 2 privacy, 3 background, 4 mini profile, 5 theme, 6 game profile,
    /// 7 featured badge, 8 showcases.
    pub tab: u8,
    pub look_asked: bool,
    /// Chosen on the look pages and not saved yet.
    pub pick: crate::profilelook::Pick,
    pub filter: String,
    /// "See all" of the avatars and of the frames.
    pub all: [bool; 2],
    /// The look was sent to Steam: the choice goes away when it answers.
    pub look_saving: bool,
    /// Games whose names were asked for.
    pub names: std::collections::HashSet<u32>,
    pub show: Option<crate::showcases::Form>,
    pub show_old: Option<crate::showcases::Form>,
    pub show_asked: bool,
    pub show_slot: usize,
    /// The list of own games is open to choose the favourite one.
    pub show_games: bool,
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

/// A privacy setting as Steam draws it: the blue name with its value on one line, the text under it.
fn level(ui: &mut egui::Ui, label: &str, v: &mut u8, text: &str) {
    level_row(ui, label, v, &LEVELS(), text);
}

fn level_row(ui: &mut egui::Ui, label: &str, v: &mut u8, options: &[(u8, &'static str)], text: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(format!("{label}:")).size(14.0).color(theme::LINK));
        egui::Frame::none().fill(theme::CARD()).rounding(2.0).inner_margin(egui::Margin::symmetric(8.0, 1.0)).show(ui, |ui| {
            pagekit::link_menu(ui, v, options);
        });
    });
    ui.add(egui::Label::new(egui::RichText::new(text).size(12.5).color(theme::TEXT2)).wrap());
}

fn sep(ui: &mut egui::Ui) {
    ui.add_space(8.0);
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, egui::Color32::from_white_alpha(18));
    ui.add_space(8.0);
}

impl LauncherApp {
    pub(crate) fn open_profile_edit(&mut self) {
        self.close_extras(crate::View::ProfileEdit);
        self.view = crate::View::ProfileEdit;
        self.edit_ui = EditUi::default();
    }

    /// "Edit Profile" on its privacy page.
    pub(crate) fn open_profile_privacy(&mut self) {
        self.open_profile_edit();
        self.edit_ui.tab = 2;
    }

    pub(crate) fn profile_edit_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        pagekit::community_bg(ui, false);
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
                    theme::empty(ui, theme::icon_person, tr!("Не удалось загрузить профиль", "Could not load the profile"), e);
                    ui.vertical_centered(|ui| {
                        if ui.button(tr!("Повторить", "Try again")).clicked() {
                            self.net.locked().profile_edit = None;
                            let _ = self.tx.send(Cmd::ProfileEditLoad);
                        }
                    });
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
        let mut cmd = None;
        let me = net.my_id.unwrap_or(0);
        egui::ScrollArea::vertical().id_salt(("profile_edit", self.edit_ui.tab)).auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 860.0, |ui| {
                ui.add_space(8.0);
                let avatar = format!("https://avatars.fastly.steamstatic.com/{}_full.jpg", d.avatar_hash);
                let mut back = pagekit::owner_head(ui, me, &d.persona, if d.avatar_hash.is_empty() { "" } else { &avatar }, tr!("Редактирование профиля", "Edit Profile"), |_| {});
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 24.0;
                    let side = if ui.available_width() < 640.0 { 150.0 } else { 186.0 };
                    ui.allocate_ui_with_layout(egui::vec2(side, 380.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(side);
                        back |= self.profile_edit_menu(ui);
                    });
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        if self.edit_ui.saving.is_some() || self.edit_ui.look_saving {
                            crate::spin::spinner(ui);
                            ui.disable();
                        }
                        if let Some(m) = &net.profile_edit_msg {
                            let c = if net.profile_edit_ok { theme::GOOD } else { theme::ERROR };
                            ui.add(egui::Label::new(egui::RichText::new(m).color(c)).wrap());
                            ui.add_space(8.0);
                        }
                        let orig = self.edit_ui.original.clone().unwrap_or_default();
                        match self.edit_ui.tab {
                            0 => cmd = general_page(ui, &mut d, &orig),
                            2 => cmd = privacy_page(ui, &mut d, &orig),
                            8 => self.showcases_page(ui, net),
                            _ => cmd = self.profile_look_page(ui, net, &d),
                        }
                        ui.add_space(24.0);
                    });
                });
                if back && me != 0 {
                    self.open_profile(me, net);
                }
            });
        });
        if let Some(c) = cmd {
            // The network task saves and reads the profile again; the form waits for that answer.
            self.edit_ui.saving = Some(match c {
                Cmd::AvatarUpload(_) => 1,
                Cmd::PrivacySave(_) => 2,
                _ => 0,
            });
            let mut n = self.net.locked();
            n.profile_edit = None;
            n.profile_edit_msg = None;
            drop(n);
            let _ = self.tx.send(c);
        }
        self.edit_ui.data = Some(d);
    }

    /// The menu on the left; true - "Back to your profile".
    fn profile_edit_menu(&mut self, ui: &mut egui::Ui) -> bool {
        ui.spacing_mut().item_spacing.y = 1.0;
        let back = theme::text_link(ui, tr!("Вернуться в профиль", "Back to Your Profile")).clicked();
        sep(ui);
        let mut to = None;
        let mut item = |ui: &mut egui::Ui, i: u8, t: &str| {
            if theme::side_item(ui, self.edit_ui.tab == i, t, None).clicked() {
                to = Some(i);
            }
        };
        item(ui, 0, tr!("Основное", "General"));
        item(ui, 1, tr!("Аватар", "Avatar"));
        item(ui, 3, tr!("Фон профиля", "Profile Background"));
        item(ui, 4, tr!("Мини-профиль", "Mini Profile"));
        item(ui, 5, tr!("Тема", "Theme"));
        item(ui, 6, tr!("Игровой профиль", "Game Profile"));
        item(ui, 7, tr!("Избранный значок", "Featured Badge"));
        item(ui, 8, tr!("Витрины", "Showcase Manager"));
        sep(ui);
        item(ui, 2, tr!("Приватность", "Privacy Settings"));
        if let Some(i) = to {
            self.edit_ui.tab = i;
            self.edit_ui.filter.clear();
            self.edit_ui.pick = Default::default();
            self.net.locked().profile_edit_msg = None;
        }
        ui.add_space(16.0);
        let shop = egui::Button::new(egui::RichText::new(tr!("Магазин очков Steam", "Steam Points Shop")).color(theme::LINK)).fill(egui::Color32::TRANSPARENT).stroke(egui::Stroke::new(1.0_f32, theme::LINK));
        if ui.add(shop).clicked() {
            self.open_points();
        }
        back
    }

    /// "Showcase Manager": what stands in each slot, the order and the settings.
    fn showcases_page(&mut self, ui: &mut egui::Ui, net: &NetState) {
        pagekit::form_title(ui, tr!("Витрины", "Showcase Manager"), tr!("Выберите, какие витрины показывать в профиле и в каком порядке. Новые места дают уровни Steam и магазин очков.", "Choose and customize which showcases appear on your profile page. More slots come with Steam levels and from the Points Shop."));
        let st = &mut self.edit_ui;
        if !st.show_asked {
            st.show_asked = true;
            st.show = None;
            self.net.locked().showcases = None;
            let _ = self.tx.send(Cmd::ShowcasesLoad);
            crate::spin::spinner(ui);
            return;
        }
        if st.look_saving && net.showcases.is_some() {
            st.look_saving = false;
            if net.profile_edit_ok {
                st.show = None;
            }
        }
        if st.show.is_none() {
            match &net.showcases {
                None => {
                    crate::spin::spinner(ui);
                    return;
                }
                Some(Err(e)) => {
                    theme::empty(ui, theme::icon_picture, tr!("Витрин пока нет", "No showcases yet"), e);
                    return;
                }
                Some(Ok(f)) => {
                    st.show = Some(f.clone());
                    st.show_old = Some(f.clone());
                }
            }
        }
        let Some(f) = st.show.as_mut() else { return };
        let mut swap = None;
        let n = f.slots.len();
        for i in 0..n {
            pagekit::card(ui, "", |ui| {
                ui.horizontal(|ui| {
                    // Up and down: the place of the showcase on the page.
                    if ui.add_enabled(i > 0, egui::Button::new(tr!("Выше", "Up"))).clicked() {
                        swap = Some((i, i - 1));
                    }
                    if ui.add_enabled(i + 1 < n, egui::Button::new(tr!("Ниже", "Down"))).clicked() {
                        swap = Some((i, i + 1));
                    }
                    let now = f.kind(&f.slots[i]).map_or(tr!("Не выбрано", "None selected").to_string(), |k| k.name.clone());
                    let taken: Vec<(u32, String)> = f.slots.clone();
                    egui::ComboBox::from_id_salt(("showcase", i)).selected_text(now).width(ui.available_width().min(320.0) - 10.0).height(340.0).show_ui(ui, |ui| {
                        if ui.selectable_label(f.slots[i].0 == 0, tr!("Не выбрано", "None selected")).clicked() {
                            f.slots[i] = (0, "0".into());
                        }
                        for k in &f.kinds {
                            let key = (k.id, k.purchase.clone());
                            let free = k.enabled && (taken[i] == key || !taken.contains(&key));
                            if ui.add_enabled(free, egui::SelectableLabel::new(taken[i] == key, &k.name)).clicked() {
                                f.slots[i] = key;
                                st.show_slot = i;
                            }
                        }
                    });
                });
                ui.add_space(6.0);
                let (id, purchase) = f.slots[i].clone();
                if id == 0 {
                    ui.label(egui::RichText::new(tr!("Место свободно: выберите витрину из списка.", "You've earned a slot for a showcase on your profile. Select one from the list.")).color(theme::TEXT2));
                    return;
                }
                let style = format!("profile_showcase_style_{id}_{purchase}");
                if let Some((_, list)) = f.styles.iter().find(|s| s.0 == style) {
                    let mut now = f.field(&style).to_string();
                    let list: Vec<(String, &str)> = list.iter().map(|(v, t)| (v.clone(), t.as_str())).collect();
                    let mut changed = false;
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(tr!("Вид витрины:", "Showcase style:")).color(theme::TEXT2));
                        changed = pagekit::link_menu(ui, &mut now, &list);
                    });
                    if changed {
                        f.set(&style, now);
                    }
                }
                match id {
                    8 => {
                        let (title, notes) = (format!("rgShowcaseConfig[8_{purchase}][0][title]"), format!("rgShowcaseConfig[8_{purchase}][0][notes]"));
                        let mut t = f.field(&title).to_string();
                        pagekit::field_label(ui, tr!("Заголовок", "Title"));
                        if pagekit::field(ui, &mut t, "").changed() {
                            f.set(&title, t);
                        }
                        let mut t = f.field(&notes).to_string();
                        pagekit::field_label(ui, tr!("Текст", "Text"));
                        if ui.add(egui::TextEdit::multiline(&mut t).desired_rows(5).desired_width(f32::INFINITY)).changed() {
                            f.set(&notes, t);
                        }
                    }
                    6 => {
                        let key = format!("rgShowcaseConfig[6_{purchase}][0][appid]");
                        let app: u32 = f.field(&key).parse().unwrap_or(0);
                        let name = net.owned.iter().find(|g| g.app_id == app).map(|g| g.name.clone()).unwrap_or_default();
                        ui.horizontal(|ui| {
                            if app != 0 {
                                theme::game_tile(ui, egui::vec2(184.0, 69.0), &format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{app}/capsule_184x69.jpg"), &name);
                            }
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new(&name).font(theme::semibold(14.0)).color(egui::Color32::WHITE));
                                if ui.button(tr!("Выбрать игру...", "Choose a game...")).clicked() {
                                    st.show_games = !st.show_games;
                                    st.filter.clear();
                                }
                            });
                        });
                        if st.show_games {
                            ui.add_space(6.0);
                            theme::search_field(ui, &mut st.filter, tr!("Поиск по названию", "Search by name"), 260.0);
                            let q = st.filter.trim().to_lowercase();
                            egui::ScrollArea::vertical().id_salt("showcase_games").max_height(220.0).show(ui, |ui| {
                                for g in net.owned.iter().filter(|g| q.is_empty() || g.name.to_lowercase().contains(&q)) {
                                    if theme::side_item(ui, g.app_id == app, &g.name, None).clicked() {
                                        f.set(&key, g.app_id.to_string());
                                        st.show_games = false;
                                    }
                                }
                            });
                        }
                    }
                    _ => {
                        ui.add(egui::Label::new(egui::RichText::new(tr!("Предметы этой витрины остаются такими, какими вы выбрали их в Steam.", "The items of this showcase stay as you chose them in Steam.")).size(12.5).color(theme::WEAK)).wrap());
                    }
                }
            });
            ui.add_space(8.0);
        }
        if let Some((a, b)) = swap {
            f.slots.swap(a, b);
        }
        let changed = Some(&*f) != st.show_old.as_ref();
        let (cancel, save) = pagekit::form_buttons(ui, changed, true);
        if cancel {
            st.show = st.show_old.clone();
        } else if save {
            st.look_saving = true;
            let form = Box::new(f.clone());
            let mut n = self.net.locked();
            n.showcases = None;
            n.profile_edit_msg = None;
            drop(n);
            let _ = self.tx.send(Cmd::ShowcasesSave(form));
        }
    }
}

fn general_page(ui: &mut egui::Ui, d: &mut ProfileEdit, orig: &ProfileEdit) -> Option<Cmd> {
    pagekit::form_title(ui, tr!("О себе", "About"), tr!("Имя и сведения профиля. Настоящее имя помогает друзьям найти вас в сообществе Steam. Имя и аватар видят все.", "Set your profile name and details. Providing additional information like your real name can help friends find you on the Steam Community. Your name and avatar are seen by everyone."));
    pagekit::form_section(ui, tr!("Основное", "General"));
    pagekit::field_label(ui, tr!("Имя профиля", "Profile name"));
    pagekit::field(ui, &mut d.persona, "");
    pagekit::field_label(ui, tr!("Настоящее имя", "Real name"));
    pagekit::field(ui, &mut d.real_name, "");
    pagekit::field_label(ui, tr!("Свой адрес", "Custom URL"));
    pagekit::field(ui, &mut d.custom_url, "");
    ui.label(egui::RichText::new(trf!("Профиль будет доступен по адресу: {}", "Your profile will be available at: {}", if d.custom_url.trim().is_empty() { "https://steamcommunity.com/profiles/...".to_string() } else { format!("https://steamcommunity.com/id/{}/", d.custom_url.trim()) })).size(12.0).color(theme::WEAK));
    pagekit::form_section(ui, tr!("Местоположение", "Location"));
    pagekit::field_label(ui, tr!("Страна", "Country"));
    let all = countries();
    let none = tr!("(не показывать)", "(Do not display)");
    let now = if d.country.is_empty() { none.to_string() } else { all.iter().find(|(k, _)| *k == d.country).map_or_else(|| if d.country_name.is_empty() { d.country.clone() } else { d.country_name.clone() }, |c| c.1.to_string()) };
    egui::ComboBox::from_id_salt("pe_country").selected_text(now).width(ui.available_width()).height(320.0).show_ui(ui, |ui| {
        ui.selectable_value(&mut d.country, String::new(), none);
        for (k, n) in &all {
            ui.selectable_value(&mut d.country, k.to_string(), *n);
        }
    });
    pagekit::form_section(ui, tr!("Описание", "Summary"));
    ui.add(egui::TextEdit::multiline(&mut d.summary).margin(egui::Margin::symmetric(8.0, 6.0)).desired_width(f32::INFINITY).desired_rows(6));
    pagekit::form_section(ui, tr!("Настройки профиля", "Profile preferences"));
    theme::switch(ui, true, &mut d.hide_awards, tr!("Скрыть награды сообщества в профиле", "Hide Community Awards on my profile"));
    let part = |p: &ProfileEdit| ProfileEdit { privacy: Privacy::default(), avatar_hash: String::new(), ..p.clone() };
    let (cancel, save) = pagekit::form_buttons(ui, part(d) != part(orig), !d.persona.trim().is_empty());
    if cancel {
        *d = ProfileEdit { privacy: d.privacy.clone(), ..orig.clone() };
    }
    save.then(|| {
        if d.country != orig.country {
            d.state.clear();
            d.city.clear();
        }
        Cmd::ProfileEditSave(d.clone())
    })
}

fn privacy_page(ui: &mut egui::Ui, d: &mut ProfileEdit, orig: &ProfileEdit) -> Option<Cmd> {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(tr!("Основные сведения:", "My basic details:")).size(14.0).color(theme::LINK));
        ui.label(egui::RichText::new(tr!("Открытый", "Public")).size(13.0).color(egui::Color32::WHITE));
    });
    let text = |ui: &mut egui::Ui, t: &str| ui.add(egui::Label::new(egui::RichText::new(t).size(12.5).color(theme::TEXT2)).wrap());
    text(ui, tr!("Имя и аватар видят все, кто открывает ваш профиль: по ним вас узнают в сетевых играх. Фон и мини-профиль тоже могут быть видны, даже если профиль скрыт.", "Your profile name and avatar are visible to anyone who visits your profile and are used to represent you in multiplayer games. The profile background image and miniprofile elements you choose may also be visible, even if your profile is private."));
    sep(ui);
    let p = &mut d.privacy;
    level(ui, tr!("Мой профиль", "My profile"), &mut p.profile, tr!("Описание, список друзей, значки, уровень Steam, витрины, комментарии и группы. Отдельно настраивается следующее:", "Your community profile includes your profile summary, friends list, badges, Steam Level, showcases, comments, and group membership. It also includes the following elements you can control individually:"));
    // The other settings cannot be more open than the profile itself.
    ui.horizontal_top(|ui| {
        ui.add_space(26.0);
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            sep(ui);
            level(ui, tr!("Доступ к информации об игре", "Game details"), &mut p.games, tr!("Список игр, список желаемого, достижения и часы. Здесь же решается, видно ли, что вы в игре и в какой.", "This category includes the list of all games on your Steam account, games you've wishlisted, your achievements and your playtime. This setting also controls whether you're seen as \"in-game\" and the title of the game you are playing."));
            let mut hide = p.playtime == 1;
            if p.games > 1 && theme::switch(ui, true, &mut hide, tr!("Всегда скрывать общее время в играх", "Always keep my total playtime private even if users can see my game details")).changed() {
                p.playtime = if hide { 1 } else { p.games };
            }
            sep(ui);
            level(ui, tr!("Список друзей", "Friends List"), &mut p.friends, tr!("Кто видит список друзей в вашем профиле.", "This controls who can see your list of friends on your Steam Community profile."));
            sep(ui);
            level(ui, tr!("Инвентарь", "Inventory"), &mut p.inventory, tr!("Предметы игр с обменом Steam, карточки, лишние копии игр и подарки.", "Your inventory includes items you've received in games that use Steam Trading. It also includes any Steam Trading Cards you've collected and extra copies or Steam Gifts."));
            let mut gifts = p.gifts == 1;
            if p.inventory > 1 && theme::switch(ui, true, &mut gifts, tr!("Всегда скрывать подарки Steam", "Always keep Steam Gifts private even if users can see my inventory")).changed() {
                p.gifts = if gifts { 1 } else { p.inventory };
            }
            sep(ui);
            let who = [(1u8, tr!("Все", "Anyone can leave comments")), (0, tr!("Только друзья", "Only friends can leave comments")), (2, tr!("Только я", "Only I can leave comments"))];
            level_row(ui, tr!("Кто может писать комментарии", "Can post comments on my profile"), &mut p.comments, &who, "");
            sep(ui);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(tr!("Скриншоты и предметы Мастерской:", "Screenshots & workshop items:")).size(14.0).color(theme::LINK));
                ui.label(egui::RichText::new(tr!("у каждого свое", "Per-item")).size(13.0).color(egui::Color32::WHITE));
            });
            text(ui, tr!("Доступ к ним настраивается на странице каждого предмета.", "Your screenshots and Workshop items have privacy settings per item. Visit an item's page to change its privacy settings."));
        });
    });
    let (cancel, save) = pagekit::form_buttons(ui, *p != orig.privacy, true);
    if cancel {
        *p = orig.privacy.clone();
    }
    save.then(|| Cmd::PrivacySave(p.clone()))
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
            let mut c = steam::steam_client::SteamClient::new();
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
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let me = c.steam_id().unwrap();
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
