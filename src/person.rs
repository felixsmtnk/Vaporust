//! Pages of one person, own or a friend's: badges, awards, reviews, friends, groups, artwork, videos,
//! workshop items, guides and the inventory - what the counters of a Steam profile lead to.
//! Read from the same community pages a browser shows.

use crate::net::{Cmd, NetState};
use crate::theme::QuietImage;
use crate::storewin::{ask, UiReq};
use crate::util::{between, html_unescape};
use crate::{theme, webapi, LauncherApp};
use steam::steam_client::{InventoryItem, SteamClient};
use eframe::egui::{self, Color32};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Badges,
    Awards,
    Reviews,
    Friends,
    Groups,
    Screenshots,
    Artwork,
    Videos,
    Workshop,
    Collections,
    Guides,
    Inventory,
}

impl Tab {
    /// Something the person published: one page with tabs ("Content" in Steam).
    pub fn is_content(self) -> bool {
        matches!(self, Tab::Screenshots | Tab::Artwork | Tab::Videos | Tab::Workshop | Tab::Collections | Tab::Guides)
    }

    /// By the section of a profile address (".../id/<name>/badges/").
    pub fn from_section(s: &str) -> Option<Tab> {
        Some(match s {
            "badges" | "gamecards" => Tab::Badges,
            "awards" => Tab::Awards,
            "recommended" | "reviews" => Tab::Reviews,
            "friends" => Tab::Friends,
            "groups" => Tab::Groups,
            "screenshots" => Tab::Screenshots,
            "images" => Tab::Artwork,
            "videos" => Tab::Videos,
            "myworkshopfiles" => Tab::Workshop,
            "guides" => Tab::Guides,
            "inventory" => Tab::Inventory,
            _ => return None,
        })
    }

    fn all() -> [(Tab, &'static str); 12] {
        [
            (Tab::Badges, tr!("Значки", "Badges")),
            (Tab::Inventory, tr!("Инвентарь", "Inventory")),
            (Tab::Friends, tr!("Друзья", "Friends")),
            (Tab::Groups, tr!("Группы", "Groups")),
            (Tab::Reviews, tr!("Обзоры", "Reviews")),
            (Tab::Screenshots, tr!("Скриншоты", "Screenshots")),
            (Tab::Artwork, tr!("Иллюстрации", "Artwork")),
            (Tab::Videos, tr!("Видео", "Videos")),
            (Tab::Workshop, tr!("Мастерская", "Workshop")),
            (Tab::Collections, tr!("Коллекции", "Collections")),
            (Tab::Guides, tr!("Руководства", "Guides")),
            (Tab::Awards, tr!("Награды", "Awards")),
        ]
    }

    /// The address of the page to send to somebody.
    pub(crate) fn link(self, id: u64) -> String {
        let path = self.address();
        format!("https://steamcommunity.com/profiles/{id}/{}", path.split('?').next().unwrap_or(path))
    }

    /// Pages with the filter by game and "Favorites".
    fn has_filter(self) -> bool {
        self.is_content()
    }

    /// The address of the page (its number is added after).
    fn address(self) -> &'static str {
        match self {
            Tab::Badges => "badges/?",
            Tab::Awards => "awards/?",
            Tab::Reviews => "recommended/?",
            Tab::Friends => "friends/?",
            Tab::Groups => "groups/?",
            Tab::Screenshots => "screenshots/?view=grid&",
            Tab::Artwork => "images/?view=grid&",
            Tab::Videos => "videos/?",
            Tab::Workshop => "myworkshopfiles/?",
            Tab::Collections => "myworkshopfiles/?section=collections&",
            Tab::Guides => "myworkshopfiles/?section=guides&",
            Tab::Inventory => "inventory/?",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Review {
    pub appid: u32,
    pub positive: bool,
    pub title: String,
    pub hours: String,
    pub text: String,
    pub posted: String,
    /// "3 people found this review helpful".
    pub note: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Friend {
    pub id: u64,
    pub name: String,
    pub avatar: String,
    /// The game or "Last online...".
    pub status: String,
    /// 0 - offline, 1 - online, 2 - in a game.
    pub state: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub url: String,
    pub name: String,
    pub avatar: String,
    pub info: String,
}

/// Something published: artwork, a video, a mod, a guide.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Work {
    pub id: u64,
    pub title: String,
    pub image: String,
    /// The game or a short description.
    pub info: String,
}

/// What to show on a page of published things: one game, the oldest first, the favourites.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Opt {
    pub app: u32,
    pub oldest: bool,
    pub favorites: bool,
}

impl Opt {
    fn query(self, tab: Tab) -> String {
        if !tab.has_filter() {
            return String::new();
        }
        let sort = if self.oldest { "oldestfirst" } else { "newestfirst" };
        let list = if self.favorites { "myfavorites" } else { "myfiles" };
        format!("appid={}&sort={sort}&browsefilter={list}&", self.app)
    }
}

/// The games of the filter: Steam lists those the person published something for.
fn parse_games(html: &str) -> Vec<(u32, String)> {
    html.split("({ 'appid': '")
        .skip(1)
        .filter_map(|b| Some((b.split('\'').next()?.parse().ok()?, text(between(b, ">", "<")?))))
        .filter(|g: &(u32, String)| g.0 != 0 && !g.1.is_empty())
        .collect()
}

/// Awards: the picture and "Name (x3)".
pub type AwardList = Vec<(String, String)>;

#[derive(Clone, Debug)]
pub enum Data {
    Badges(crate::badges::Badges),
    /// Received and given.
    Awards(AwardList, AwardList),
    Reviews(Vec<Review>),
    Friends(Vec<Friend>),
    Groups(Vec<Group>),
    Works(Vec<Work>),
    /// Games with items.
    Inventory(Vec<crate::invent::InvApp>),
}

/// A loaded page and whether there is a next one.
#[derive(Clone, Debug)]
pub struct Loaded {
    pub data: Data,
    /// Games of the filter.
    pub games: Vec<(u32, String)>,
    pub page: u32,
    pub more: bool,
}

fn text(s: &str) -> String {
    crate::store::plain_lines(s)
}

fn file_id(h: &str) -> Option<u64> {
    between(h, "filedetails/?id=", "\"").and_then(|i| i.split('&').next()?.parse().ok())
}

pub fn parse_reviews(html: &str) -> Vec<Review> {
    html.split("class=\"review_box\"")
        .skip(1)
        .filter_map(|b| {
            Some(Review {
                appid: between(b, "steamcommunity.com/app/", "\"")?.split('/').next()?.parse().ok()?,
                positive: b.contains("icon_thumbsUp"),
                title: between(b, "class=\"title\">", "</div>").map(text).unwrap_or_default(),
                hours: between(b, "class=\"hours\">", "</div>").map(text).unwrap_or_default(),
                text: b.split_once("class=\"content").and_then(|c| between(c.1, ">", "</div>")).map(text).unwrap_or_default(),
                posted: between(b, "class=\"posted\">", "</div>").map(text).unwrap_or_default().lines().next().unwrap_or("").trim().to_string(),
                note: between(b, "class=\"header\">", "</div>").map(text).unwrap_or_default().lines().next().unwrap_or("").trim().to_string(),
            })
        })
        .collect()
}

pub fn parse_friends(html: &str) -> Vec<Friend> {
    html.split("selectable friend_block_v2")
        .skip(1)
        .filter_map(|b| {
            let class = b.split('"').next().unwrap_or("");
            let body = between(b, "friend_block_content\">", "</div>")?;
            Some(Friend {
                id: between(b, "data-steamid=\"", "\"")?.parse().ok()?,
                name: text(body.split("<br").next()?),
                avatar: between(b, "<img src=\"", "\"").unwrap_or("").to_string(),
                status: body.split_once("friend_small_text").and_then(|s| s.1.split_once('>')).map(|s| text(s.1)).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" "),
                state: if class.contains("in-game") { 2 } else if class.contains("online") { 1 } else { 0 },
            })
        })
        .collect()
}

pub fn parse_groups(html: &str) -> Vec<Group> {
    html.split("class=\"group_block ")
        .skip(1)
        .filter_map(|b| {
            let link = b.split_once("class=\"linkTitle\"")?.1;
            Some(Group {
                url: between(link, "href=\"", "\"")?.to_string(),
                name: between(link, ">", "</a>").map(text)?,
                avatar: between(b, "<img src=\"", "\"").unwrap_or("").to_string(),
                info: b.split_once("groupMemberStat").and_then(|m| between(m.1, ">", "</a>")).map(text).unwrap_or_default(),
            })
        })
        .collect()
}

/// The search of groups: the text, the page, what came (None - on its way): groups and how many there are.
pub type GroupsFound = Option<(String, u32, Option<Result<(Vec<Group>, u32), String>>)>;

/// Groups on a page of the search.
pub const GROUPS_PAGE: u32 = 20;

fn parse_found_groups(html: &str) -> Vec<Group> {
    html.split("class=\"search_row group\"")
        .skip(1)
        .filter_map(|b| {
            let name = b.split_once("class=\"searchPersonaName\"")?.1;
            let members: u64 = between(b, "whitesmoke\">", "<").map(|n| n.chars().filter(char::is_ascii_digit).collect::<String>()).and_then(|n| n.parse().ok()).unwrap_or(0);
            let about = between(b, "search_group_summary_text\">", "</div>").map(text).unwrap_or_default();
            Some(Group {
                url: between(name, "href=\"", "\"").filter(|u| u.starts_with("https://steamcommunity.com/groups/"))?.to_string(),
                name: between(name, ">", "</a>").map(text)?,
                avatar: between(b, "<img src=\"", "\"").unwrap_or("").replace("_full.", "_medium."),
                info: [trf!("Участников: {}", "{} members", crate::store::group_digits(members)), about.replace('\n', " ")].into_iter().filter(|t| !t.trim().is_empty()).collect::<Vec<_>>().join(" · "),
            })
        })
        .collect()
}

pub async fn find_groups(client: &SteamClient, q: &str, page: u32) -> Result<(Vec<Group>, u32), String> {
    let web = webapi::web_session(client).await?;
    let url = format!("https://steamcommunity.com/search/SearchCommunityAjax?text={}&filter=groups&sessionid={}&steamid_user=false&page={}&l={}", crate::util::urlencode(q), web.sessionid(), page + 1, crate::lang::steam());
    let body = web.get_text(&url).await.map_err(|e| format!("{e:#}"))?;
    let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
    if crate::util::num(&v["success"]) != 1 {
        return Err(tr!("Поиск сейчас недоступен", "Search is not available right now").into());
    }
    Ok((parse_found_groups(v["html"].as_str().unwrap_or("")), crate::util::num(&v["search_result_count"]) as u32))
}

pub fn parse_works(html: &str, tab: Tab) -> Vec<Work> {
    match tab {
        // The picture is the background of the tile, or an <img> of the video.
        Tab::Screenshots | Tab::Artwork | Tab::Videos => html
            .split("sharedfiles/filedetails/?id=")
            .skip(1)
            .filter_map(|b| {
                let head = b.get(..b.char_indices().map(|c| c.0).find(|i| *i >= 60).unwrap_or(b.len()))?;
                let tile = b.split("</a>").next()?;
                if !tile.contains("profile_media_item") {
                    return None;
                }
                Some(Work {
                    id: head.split(['"', '&']).next()?.parse().ok()?,
                    image: between(tile, "url('", "'").or_else(|| between(tile, "<img src=\"", "\"")).map(html_unescape)?,
                    title: between(tile, "class=\"ellipsis\">", "<").map(text).unwrap_or_default(),
                    info: String::new(),
                })
            })
            .collect(),
        Tab::Guides | Tab::Collections => html
            .split("class=\"workshopItemCollectionContainer")
            .skip(1)
            .filter_map(|b| {
                Some(Work {
                    id: file_id(b)?,
                    image: picture(b),
                    title: b.split_once("workshopItemTitle").and_then(|t| between(t.1, ">", "</div>")).map(text)?,
                    info: b.split_once("workshopItemShortDesc").and_then(|t| between(t.1, ">", "</div>")).map(text).unwrap_or_default(),
                })
            })
            .collect(),
        _ => html
            .split("class=\"workshopItem\"")
            .skip(1)
            .filter_map(|b| {
                Some(Work {
                    id: file_id(b)?,
                    image: picture(b),
                    title: b.split_once("workshopItemTitle").and_then(|t| between(t.1, ">", "</div>")).map(text)?,
                    info: between(b, "workshopItemApp\">", "</div>").map(text).unwrap_or_default(),
                })
            })
            .collect(),
    }
}

fn picture(b: &str) -> String {
    b.split_once("workshopItemPreviewImage").and_then(|t| between(t.1, "src=\"", "\"")).map(html_unescape).unwrap_or_default()
}

pub fn parse_awards(html: &str) -> (AwardList, AwardList) {
    let mut parts = html.split("class=\"profile_awards_section\"").skip(1).map(|p| {
        p.split("profile_awards_header_title")
            .next()
            .unwrap_or("")
            .split("profile_award_icon\"")
            .skip(1)
            .filter_map(|a| Some((between(a, "src=\"", "\"")?.to_string(), between(a, "profile_award_name\">", "</div>").map(text)?)))
            .collect::<AwardList>()
    });
    (parts.next().unwrap_or_default(), parts.next().unwrap_or_default())
}

pub async fn load(client: &SteamClient, id: u64, tab: Tab, page: u32, opt: Opt) -> Result<Loaded, String> {
    if tab == Tab::Badges {
        return Ok(Loaded { data: Data::Badges(crate::badges::load(client, id).await?), games: Vec::new(), page: 1, more: false });
    }
    let web = webapi::web_session(client).await?;
    let url = format!("https://steamcommunity.com/profiles/{id}/{}{}l={}&p={page}", tab.address(), opt.query(tab), crate::lang::steam());
    let html = web.get_text(&url).await.map_err(|e| format!("{e:#}"))?;
    if html.contains("profile_private_info") {
        return Err(tr!("Эта страница скрыта настройками приватности.", "This page is hidden by privacy settings.").into());
    }
    let data = match tab {
        Tab::Awards => {
            let (got, given) = parse_awards(&html);
            Data::Awards(got, given)
        }
        Tab::Reviews => Data::Reviews(parse_reviews(&html)),
        Tab::Friends => Data::Friends(parse_friends(&html)),
        Tab::Groups => Data::Groups(parse_groups(&html)),
        Tab::Inventory => Data::Inventory(crate::invent::parse_app_contexts(&html).map_err(|_| tr!("Инвентарь пуст или скрыт настройками приватности.", "The inventory is empty or hidden by privacy settings.").to_string())?),
        _ => Data::Works(parse_works(&html, tab)),
    };
    let more = html.contains(&format!("p={}&", page + 1)) || html.contains(&format!("p={}\"", page + 1));
    Ok(Loaded { data, games: if tab.has_filter() { parse_games(&html) } else { Vec::new() }, page, more })
}

/// All items of a game in a person's inventory (every section of it).
pub async fn items(client: &SteamClient, id: u64, app: u32, contexts: &[u32]) -> Result<Vec<InventoryItem>, String> {
    let web = webapi::web_session(client).await?;
    let mut out = Vec::new();
    for c in contexts {
        out.extend(steam::steam_client::inventory_of(&web, id, app, *c, crate::lang::steam()).await.map_err(|e| format!("{e:#}"))?);
    }
    Ok(out)
}

pub type Items = Result<Arc<Vec<InventoryItem>>, String>;

#[derive(Default)]
pub struct PersonUi {
    pub who: Option<(u64, String, Tab)>,
    page: u32,
    opt: Opt,
    /// Pictures as a grid (otherwise the wall: large ones first).
    grid: bool,
    /// Friends, groups and items: a part of the name.
    filter: String,
    badges: u8,
    /// Inventory: the game and the item (its number in the list).
    app: Option<u32>,
    item: usize,
    review: Option<usize>,
}

impl LauncherApp {
    pub(crate) fn open_person(&mut self, id: u64, name: String, tab: Tab) {
        self.close_extras(crate::View::Person);
        self.person_ui = PersonUi { who: Some((id, name, tab)), page: 1, ..Default::default() };
        self.view = crate::View::Person;
    }

    pub(crate) fn person_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let Some((id, mut name, tab)) = self.person_ui.who.clone() else { return };
        let profile = net.profiles.get(&id).and_then(|p| p.as_ref().ok());
        if profile.is_none() && !net.profiles.contains_key(&id) && net.account.is_some() && ui.data_mut(|d| !std::mem::replace(d.get_temp_mut_or_default(egui::Id::new(("person_asked", id))), true)) {
            let _ = self.tx.send(Cmd::Social(crate::social::SocialCmd::Profile(id)));
        }
        if let Some(n) = profile.and_then(|p| p.persona_name.clone()) {
            name = n;
        }
        if name.is_empty() {
            name = crate::social::unknown_name();
        }
        let page = self.person_ui.page;
        let opt = if tab.has_filter() { self.person_ui.opt } else { Opt::default() };
        let key = (id, tab, page, opt);
        if !net.person.contains_key(&key) && net.account.is_some() {
            let mut s = self.net.locked();
            if let std::collections::hash_map::Entry::Vacant(e) = s.person.entry(key) {
                e.insert(None);
                drop(s);
                let _ = self.tx.send(Cmd::Person { id, tab, page, opt });
            }
        }
        let mut to_profile = false;
        let mut to_tab = None;
        let mut manage = false;
        egui::ScrollArea::vertical().id_salt(("person", id, tab as u8, page)).auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 1000.0, |ui| {
                ui.add_space(8.0);
                let section = Tab::all().iter().find(|t| t.0 == tab).map_or("", |t| t.1);
                let known = net.person.get(&key).and_then(|l| l.as_ref()).and_then(|l| l.as_ref().ok());
                let mut next = opt;
                to_profile = crate::pagekit::owner_head(ui, id, &name, profile.and_then(|p| p.avatar_url.as_deref()).unwrap_or(""), section, |ui| {
                    if !tab.has_filter() {
                        return;
                    }
                    // "Filter by game" and "Show: by me / favorites" stand in the head, as on Steam.
                    let w = (ui.available_width() * 0.45).min(300.0);
                    ui.allocate_ui_with_layout(egui::vec2(w, 48.0), egui::Layout::top_down(egui::Align::Max), |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.scope(|ui| {
                            ui.allocate_ui_with_layout(egui::vec2(w, 22.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let mut games = vec![(0u32, tr!("Все игры", "All games"))];
                                games.extend(known.iter().flat_map(|l| &l.games).map(|g| (g.0, g.1.as_str())));
                                crate::pagekit::link_menu(ui, &mut next.app, &games);
                                ui.label(egui::RichText::new(tr!("Игра:", "Filter by game:")).size(12.5).color(theme::TEXT2));
                            });
                            ui.allocate_ui_with_layout(egui::vec2(w, 22.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                crate::pagekit::link_menu(ui, &mut next.favorites, &[(false, tr!("свои", "By this person")), (true, tr!("избранное", "Favorites"))]);
                                ui.label(egui::RichText::new(tr!("Показать:", "Show:")).size(12.5).color(theme::TEXT2));
                            });
                        });
                    });
                });
                // Sections of the person; what they published has a row of its own.
                ui.horizontal_wrapped(|ui| {
                    for (t, label) in Tab::all().into_iter().filter(|t| t.0 == Tab::Screenshots || !t.0.is_content()) {
                        let (on, label) = if t.is_content() { (tab.is_content(), tr!("Контент", "Content")) } else { (t == tab, label) };
                        if theme::tab(ui, on, label).clicked() {
                            to_tab = Some(t);
                        }
                    }
                });
                if tab.is_content() {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        for (t, label) in Tab::all().into_iter().filter(|t| t.0.is_content()) {
                            if chip(ui, t == tab, label) {
                                to_tab = Some(t);
                            }
                        }
                    });
                    ui.add_space(8.0);
                    let bar = egui::Frame::none().fill(Color32::from_black_alpha(80)).inner_margin(egui::Margin::symmetric(10.0, 4.0));
                    bar.show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(tr!("ВИД", "VIEWING")).size(11.0).color(theme::WEAK));
                            if matches!(tab, Tab::Screenshots | Tab::Artwork) {
                                crate::pagekit::link_menu(ui, &mut self.person_ui.grid, &[(false, tr!("Стена картинок", "Image wall")), (true, tr!("Сетка", "Grid"))]);
                            }
                            crate::pagekit::link_menu(ui, &mut next.oldest, &[(false, tr!("Сначала новые", "Newest first")), (true, tr!("Сначала старые", "Oldest first"))]);
                            if tab == Tab::Screenshots && net.my_id == Some(id) {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    manage = ui.button(tr!("Управление скриншотами", "Manage screenshots")).clicked();
                                });
                            }
                        });
                    });
                }
                if next != opt {
                    self.person_ui.opt = next;
                    self.person_ui.page = 1;
                }
                ui.add_space(12.0);
                match net.person.get(&key) {
                    None | Some(None) => {
                        crate::spin::spinner(ui);
                    }
                    Some(Some(Err(e))) => {
                        theme::empty(ui, theme::icon_person, tr!("Не удалось показать", "Could not show this"), e);
                        ui.vertical_centered(|ui| {
                            if ui.button(tr!("Повторить", "Try again")).clicked() {
                                self.net.locked().person.remove(&key);
                            }
                        });
                    }
                    Some(Some(Ok(l))) => {
                        self.person_data(ui, net, id, tab, l);
                        self.person_pages(ui, l);
                    }
                }
                ui.add_space(20.0);
            });
        });
        if manage {
            self.open_shots(None);
        } else if to_profile {
            self.open_profile(id, net);
        } else if let Some(t) = to_tab {
            let me = net.my_id == Some(id);
            match t {
                Tab::Badges if me => self.open_badges(),
                Tab::Inventory if me => self.open_inventory(false),
                Tab::Friends if me => self.open_friends_page(0),
                t => self.open_person(id, name, t),
            }
        }
    }

    fn person_pages(&mut self, ui: &mut egui::Ui, l: &Loaded) {
        if l.page <= 1 && !l.more {
            return;
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(l.page > 1, egui::Button::new(tr!("< Назад", "< Previous"))).clicked() {
                self.person_ui.page -= 1;
            }
            ui.label(trf!("страница {}", "page {}", l.page));
            if ui.add_enabled(l.more, egui::Button::new(tr!("Дальше >", "Next >"))).clicked() {
                self.person_ui.page += 1;
            }
        });
    }

    fn person_data(&mut self, ui: &mut egui::Ui, net: &NetState, id: u64, tab: Tab, l: &Loaded) {
        let st = &mut self.person_ui;
        let nothing = |ui: &mut egui::Ui, icon: theme::Icon| theme::empty(ui, icon, tr!("Здесь пока пусто", "Nothing here yet"), "");
        match &l.data {
            Data::Badges(b) => {
                let mut act = None;
                crate::badges::badges_list(ui, b, false, &mut st.badges, &mut None, &mut act);
                match act {
                    Some(crate::badges::Act::Cards(app, foil)) => ask(UiReq::Cards(id, app, foil)),
                    Some(crate::badges::Act::Game(app)) => ask(UiReq::Store(app)),
                    _ => {}
                }
            }
            Data::Awards(got, given) => {
                for (title, list) in [(tr!("Полученные награды", "Awards received"), got), (tr!("Выданные награды", "Awards given"), given)] {
                    theme::caps_title(ui, title, Some(list.len()));
                    ui.add_space(6.0);
                    if list.is_empty() {
                        ui.label(egui::RichText::new(tr!("Пока ни одной.", "None yet.")).color(theme::WEAK));
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                        for (icon, name) in list {
                            let (r, _) = ui.allocate_exact_size(egui::vec2(112.0, 112.0), egui::Sense::hover());
                            ui.painter().rect_filled(r, 2.0, theme::CARD());
                            egui::Image::new(icon.as_str()).paint_quiet(ui, egui::Rect::from_center_size(r.center_top() + egui::vec2(0.0, 44.0), egui::vec2(64.0, 64.0)));
                            let mut j = egui::text::LayoutJob::single_section(crate::richtext::fix(ui, name), egui::TextFormat::simple(egui::FontId::proportional(11.5), theme::TEXT2));
                            j.wrap.max_width = 104.0;
                            j.wrap.max_rows = 2;
                            j.halign = egui::Align::Center;
                            let g = ui.painter().layout_job(j);
                            ui.painter().galley(egui::pos2(r.center().x, r.bottom() - 6.0 - g.size().y), g, theme::TEXT2);
                        }
                    });
                    ui.add_space(16.0);
                }
            }
            Data::Reviews(list) => {
                if list.is_empty() {
                    nothing(ui, theme::icon_news);
                }
                for (i, r) in list.iter().enumerate() {
                    review(ui, id, i, r, &mut st.review);
                }
            }
            Data::Friends(list) => {
                friends(ui, list, &mut st.filter);
            }
            Data::Groups(list) => {
                groups(ui, list);
            }
            Data::Works(list) => {
                if list.is_empty() {
                    nothing(ui, theme::icon_picture);
                }
                works(ui, list, tab, st.grid, id);
            }
            Data::Inventory(apps) => self.person_inventory(ui, net, id, apps),
        }
    }

    fn person_inventory(&mut self, ui: &mut egui::Ui, net: &NetState, id: u64, apps: &[crate::invent::InvApp]) {
        let st = &mut self.person_ui;
        let Some(app) = apps.iter().find(|a| Some(a.appid) == st.app).or(apps.first()) else {
            theme::empty(ui, theme::icon_box, tr!("Инвентарь пуст", "The inventory is empty"), "");
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            for a in apps {
                let on = a.appid == app.appid;
                let g = ui.painter().layout_no_wrap(format!("{}  {}", crate::richtext::fix(ui, &a.name), a.count), egui::FontId::proportional(12.5), if on { Color32::WHITE } else { theme::TEXT2 });
                let (r, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 40.0, 30.0), egui::Sense::click());
                ui.painter().rect_filled(r, 2.0, if on || resp.hovered() { theme::BUTTON() } else { theme::CARD() });
                if let Some(i) = &a.icon {
                    egui::Image::new(i.as_str()).paint_quiet(ui, egui::Rect::from_center_size(r.left_center() + egui::vec2(17.0, 0.0), egui::vec2(20.0, 20.0)));
                }
                ui.painter().galley(egui::pos2(r.left() + 32.0, r.center().y - g.size().y / 2.0), g, theme::TEXT2);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    st.app = Some(a.appid);
                    st.item = 0;
                }
            }
        });
        ui.add_space(10.0);
        let key = (id, app.appid);
        let items = match net.person_items.get(&key) {
            None => {
                let mut s = self.net.locked();
                if let std::collections::hash_map::Entry::Vacant(e) = s.person_items.entry(key) {
                    e.insert(None);
                    drop(s);
                    let _ = self.tx.send(Cmd::PersonItems { id, app: app.appid, contexts: app.contexts.iter().map(|c| c.0).collect() });
                }
                crate::spin::spinner(ui);
                return;
            }
            Some(None) => {
                crate::spin::spinner(ui);
                return;
            }
            Some(Some(Err(e))) => {
                theme::empty(ui, theme::icon_box, tr!("Предметы не загрузились", "The items did not load"), e);
                return;
            }
            Some(Some(Ok(i))) => i.clone(),
        };
        theme::search_field(ui, &mut st.filter, tr!("Поиск предметов", "Search items"), 260.0);
        ui.add_space(8.0);
        let q = st.filter.trim().to_lowercase();
        let shown: Vec<(usize, &InventoryItem)> = items.iter().enumerate().filter(|(_, i)| q.is_empty() || i.name.to_lowercase().contains(&q)).collect();
        ui.horizontal_top(|ui| {
            let side = if ui.available_width() > 640.0 { 270.0 } else { 200.0 };
            let left = ui.available_width() - side - 12.0;
            ui.vertical(|ui| {
                ui.set_width(left);
                let gap = 6.0;
                let cols = ((left + gap) / (84.0 + gap)).floor().max(2.0) as usize;
                let w = (left + gap) / cols as f32 - gap;
                ui.spacing_mut().item_spacing.y = gap;
                for l in shown.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for (n, i) in l {
                            let (r, resp) = ui.allocate_exact_size(egui::vec2(w, w), egui::Sense::click());
                            if ui.is_rect_visible(r) {
                                item_slot(ui, r, i, *n == st.item, resp.hovered());
                            }
                            if resp.on_hover_text(&i.name).clicked() {
                                st.item = *n;
                            }
                        }
                    });
                }
            });
            ui.vertical(|ui| {
                ui.set_width(side);
                if let Some(i) = items.get(st.item) {
                    item_card(ui, i);
                }
            });
        });
    }
}

/// A line of text cut to the width.
fn line(ui: &egui::Ui, at: egui::Pos2, w: f32, t: &str, f: egui::FontId, c: Color32) {
    let mut j = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, t), f, c);
    j.wrap = egui::text::TextWrapping::truncate_at_width(w.max(20.0));
    let g = ui.painter().layout_job(j);
    ui.painter().galley(at, g, c);
}

fn item_color(i: &InventoryItem) -> Color32 {
    let hex = i.name_color.as_deref().and_then(|h| u32::from_str_radix(h, 16).ok());
    hex.map_or(theme::BUTTON_HOVER(), |h| Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8))
}

fn item_slot(ui: &egui::Ui, r: egui::Rect, i: &InventoryItem, on: bool, hovered: bool) {
    ui.painter().rect_filled(r, 0.0, theme::CARD());
    if let Some(u) = &i.icon_url {
        egui::Image::new(format!("{u}/96fx96f")).paint_quiet(ui, r.shrink(5.0));
    }
    let c = if on { Color32::WHITE } else if hovered { theme::LIGHT_BLUE } else { item_color(i).gamma_multiply(0.7) };
    ui.painter().rect_stroke(r.shrink(0.5), 0.0, egui::Stroke::new(1.0_f32, c));
    if i.amount > 1 {
        ui.painter().text(r.right_bottom() - egui::vec2(4.0, 2.0), egui::Align2::RIGHT_BOTTOM, i.amount, egui::FontId::proportional(11.0), theme::TEXT);
    }
}

fn item_card(ui: &mut egui::Ui, i: &InventoryItem) {
    theme::block(ui, |ui| {
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(egui::vec2(w, (w * 0.75).min(190.0)), egui::Sense::hover());
        if let Some(u) = &i.icon_url {
            let s = r.height();
            egui::Image::new(format!("{u}/256fx256f")).paint_quiet(ui, egui::Rect::from_center_size(r.center(), egui::vec2(s, s)));
        }
        let c = if i.name_color.is_some() { item_color(i) } else { Color32::WHITE };
        ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &i.name)).font(theme::semibold(15.0)).color(c)).wrap());
        ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &i.item_type)).size(12.0).color(theme::WEAK)).wrap());
        ui.horizontal_wrapped(|ui| {
            theme::plate(ui, if i.tradable { tr!("можно обменять", "tradable") } else { tr!("не для обмена", "not tradable") });
            if i.marketable {
                theme::plate(ui, tr!("можно продать", "marketable"));
            }
        });
        for d in i.description.iter().filter(|d| !d.trim().is_empty()).take(12) {
            ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, d)).size(12.0).color(theme::TEXT2)).wrap());
        }
    });
}

fn review(ui: &mut egui::Ui, who: u64, n: usize, r: &Review, open: &mut Option<usize>) {
    theme::block(ui, |ui| {
        ui.set_width(ui.available_width());
        if !r.note.is_empty() {
            ui.label(egui::RichText::new(&r.note).size(11.5).color(theme::WEAK));
        }
        ui.horizontal_top(|ui| {
            let pic = theme::game_tile(ui, egui::vec2(160.0, 60.0), &format!("https://cdn.akamai.steamstatic.com/steam/apps/{}/capsule_184x69.jpg", r.appid), "");
            if pic.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                ask(UiReq::Store(r.appid));
            }
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                let color = if r.positive { theme::LINK } else { theme::ERROR };
                let (h, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 38.0), egui::Sense::hover());
                ui.painter().rect_filled(h, 2.0, Color32::from_black_alpha(70));
                let t = egui::Rect::from_min_size(h.min, egui::vec2(38.0, 38.0));
                ui.painter().rect_filled(t, 2.0, color.gamma_multiply(0.25));
                crate::hub::icon_thumb(ui.painter(), t.shrink(10.0), color, r.positive);
                line(ui, egui::pos2(t.right() + 9.0, h.top() + 3.0), h.width() - 60.0, &r.title, theme::semibold(13.5), Color32::WHITE);
                line(ui, egui::pos2(t.right() + 9.0, h.top() + 20.0), h.width() - 60.0, &r.hours, egui::FontId::proportional(11.5), theme::WEAK);
                let full = *open == Some(n);
                let long = r.text.chars().count() > 600;
                let t = if full { r.text.clone() } else { crate::util::excerpt(&r.text, 600) };
                ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &t)).size(13.0).color(theme::TEXT)).wrap());
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(&r.posted).size(11.5).color(theme::DIM));
                    if theme::text_link(ui, tr!("Комментарии", "Comments")).clicked() {
                        crate::reviewpage::open(&format!("https://steamcommunity.com/profiles/{who}/recommended/{}", r.appid));
                    }
                    if long && theme::text_link(ui, if full { tr!("Свернуть", "Collapse") } else { tr!("Читать целиком", "Read it all") }).clicked() {
                        *open = if full { None } else { Some(n) };
                    }
                });
            });
        });
    });
    ui.add_space(8.0);
}

fn friends(ui: &mut egui::Ui, list: &[Friend], filter: &mut String) {
    theme::search_field(ui, filter, tr!("Поиск по имени или игре", "Search by name or game"), 260.0);
    let q = filter.trim().to_lowercase();
    if list.is_empty() {
        theme::empty(ui, theme::icon_friends, tr!("Список друзей пуст или скрыт", "The friends list is empty or hidden"), "");
    }
    for (state, title) in [(2u8, tr!("В игре", "In game")), (1, tr!("В сети", "Online")), (0, tr!("Не в сети", "Offline"))] {
        let part: Vec<&Friend> = list.iter().filter(|f| f.state == state && (q.is_empty() || f.name.to_lowercase().contains(&q) || f.status.to_lowercase().contains(&q))).collect();
        if part.is_empty() {
            continue;
        }
        ui.add_space(12.0);
        theme::caps_title(ui, title, Some(part.len()));
        ui.add_space(4.0);
        let color = [theme::OFFLINE, theme::ONLINE, theme::IN_GAME][state as usize];
        let gap = 8.0;
        let cols = ((ui.available_width() + gap) / (230.0 + gap)).floor().max(1.0) as usize;
        let w = (ui.available_width() + gap) / cols as f32 - gap;
        for l in part.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for f in l {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 48.0), egui::Sense::click());
                    if ui.is_rect_visible(r) {
                        ui.painter().rect_filled(r, 2.0, if resp.hovered() { theme::BUTTON() } else { theme::CARD() });
                        let a = egui::Rect::from_min_size(r.min + egui::vec2(5.0, 5.0), egui::vec2(38.0, 38.0));
                        crate::looks::person(ui, a, f.id, &f.avatar);
                        ui.painter().rect_filled(egui::Rect::from_min_size(a.right_top(), egui::vec2(2.0, 38.0)), 0.0, color);
                        line(ui, egui::pos2(a.right() + 10.0, r.top() + 7.0), w - 62.0, &f.name, egui::FontId::proportional(13.5), color);
                        line(ui, egui::pos2(a.right() + 10.0, r.top() + 26.0), w - 62.0, &f.status, egui::FontId::proportional(11.5), theme::WEAK);
                    }
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        ask(UiReq::PersonPage(f.id, None));
                    }
                }
            });
        }
    }
}

pub fn groups(ui: &mut egui::Ui, list: &[Group]) {
    if list.is_empty() {
        theme::empty(ui, theme::icon_friends, tr!("Групп нет", "No groups"), "");
    }
    for g in list {
        let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 52.0), egui::Sense::click());
        ui.painter().rect_filled(r, 2.0, if resp.hovered() { theme::BUTTON() } else { theme::CARD() });
        let a = egui::Rect::from_min_size(r.min + egui::vec2(6.0, 6.0), egui::vec2(40.0, 40.0));
        egui::Image::new(g.avatar.as_str()).paint_quiet(ui, a);
        line(ui, egui::pos2(a.right() + 10.0, r.top() + 8.0), r.width() - 70.0, &g.name, theme::semibold(14.0), Color32::WHITE);
        line(ui, egui::pos2(a.right() + 10.0, r.top() + 28.0), r.width() - 70.0, &g.info, egui::FontId::proportional(12.0), theme::WEAK);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            ask(UiReq::Link(g.url.clone()));
        }
    }
}

/// A flat button of a row of kinds: filled when chosen.
fn chip(ui: &mut egui::Ui, on: bool, text: &str) -> bool {
    let g = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(13.0), theme::TEXT);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 24.0, 28.0), egui::Sense::click());
    ui.painter().rect_filled(r, 2.0, if on { theme::SELECTED() } else if resp.hovered() { theme::BUTTON() } else { Color32::from_black_alpha(70) });
    let c = if on || resp.hovered() { Color32::WHITE } else { theme::TEXT2 };
    ui.painter().galley_with_override_text_color(r.center() - g.size() / 2.0, g, c);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// "Image wall": the newest one over the whole width, then two, then three in a row.
fn wall(ui: &mut egui::Ui, list: &[Work], open: &dyn Fn(&egui::Ui, usize, &Work)) {
    let gap = 6.0;
    let all = ui.available_width();
    ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
    let most = if all > 700.0 { 4 } else { 3 };
    let (mut at, mut row) = (0, 1);
    while at < list.len() {
        let n = row.min(list.len() - at);
        let w = (all + gap) / n as f32 - gap;
        let h = (w * 0.5625).min(430.0);
        ui.horizontal(|ui| {
            for (i, it) in list.iter().enumerate().skip(at).take(n) {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
                if !ui.is_rect_visible(r) {
                    continue;
                }
                let url = crate::richtext::ugc_small(it.image.split('?').next().unwrap_or(""), if n == 1 { 1200 } else { 640 });
                crate::newsfeed::cover_image(ui, r, &url);
                if resp.hovered() {
                    if !it.title.is_empty() {
                        let low = egui::Rect::from_min_max(egui::pos2(r.left(), r.bottom() - 34.0), r.max);
                        ui.painter().rect_filled(low, 0.0, Color32::from_black_alpha(190));
                        line(ui, low.min + egui::vec2(10.0, 9.0), w - 20.0, &it.title, egui::FontId::proportional(13.0), Color32::WHITE);
                    }
                    ui.painter().rect_stroke(r, 0.0, egui::Stroke::new(1.5_f32, Color32::from_white_alpha(150)));
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    open(ui, i, it);
                }
            }
        });
        at += n;
        row = if row < most { row + 1 } else { 2 };
    }
}

/// Artwork, videos and mods as a grid, guides as a list.
fn works(ui: &mut egui::Ui, list: &[Work], tab: Tab, grid: bool, owner: u64) {
    let open = |ui: &egui::Ui, n: usize, w: &Work| match tab {
        Tab::Screenshots | Tab::Artwork => {
            let pic = |w: &Work| crate::viewer::Pic { url: w.image.split('?').next().unwrap_or("").to_string(), caption: w.title.clone(), file: Some((owner, w.id)), ..Default::default() };
            crate::viewer::open_pics(ui.ctx(), list.iter().map(pic).collect(), n);
        }
        Tab::Videos => {
            if let Some(v) = between(&w.image, "/vi/", "/") {
                crate::util::open_url(ui.ctx(), format!("https://www.youtube.com/watch?v={}", crate::util::urlencode(v)));
            }
        }
        _ => ask(UiReq::Link(format!("https://steamcommunity.com/sharedfiles/filedetails/?id={}", w.id))),
    };
    if matches!(tab, Tab::Guides | Tab::Collections) {
        for (n, w) in list.iter().enumerate() {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 76.0), egui::Sense::click());
            ui.painter().rect_filled(r, 2.0, if resp.hovered() { theme::BUTTON() } else { theme::CARD() });
            let p = egui::Rect::from_min_size(r.min + egui::vec2(6.0, 6.0), egui::vec2(64.0, 64.0));
            crate::newsfeed::cover_image(ui, p, &w.image);
            line(ui, egui::pos2(p.right() + 12.0, r.top() + 14.0), r.width() - 100.0, &w.title, theme::semibold(14.0), Color32::WHITE);
            line(ui, egui::pos2(p.right() + 12.0, r.top() + 38.0), r.width() - 100.0, &w.info.replace('\n', " "), egui::FontId::proportional(12.5), theme::TEXT2);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                open(ui, n, w);
            }
        }
        return;
    }
    if matches!(tab, Tab::Screenshots | Tab::Artwork) && !grid {
        wall(ui, list, &open);
        return;
    }
    let gap = 10.0;
    let cols = ((ui.available_width() + gap) / (200.0 + gap)).floor().max(1.0) as usize;
    let w = (ui.available_width() + gap) / cols as f32 - gap;
    let ph = if tab == Tab::Workshop { w * 0.75 } else { w * 0.5625 };
    ui.spacing_mut().item_spacing.y = gap;
    for (row, l) in list.chunks(cols).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (i, it) in l.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(w, ph + 42.0), egui::Sense::click());
                if ui.is_rect_visible(r) {
                    ui.painter().rect_filled(r, 2.0, theme::CARD());
                    let p = egui::Rect::from_min_size(r.min, egui::vec2(w, ph));
                    ui.painter().rect_filled(p, 0.0, Color32::from_black_alpha(90));
                    crate::newsfeed::cover_image(ui, p, &crate::richtext::ugc_small(it.image.split('?').next().unwrap_or(""), 400));
                    if tab == Tab::Videos {
                        ui.painter().circle_filled(p.center(), 20.0, Color32::from_black_alpha(170));
                        theme::icon_play(ui.painter(), egui::Rect::from_center_size(p.center(), egui::vec2(18.0, 18.0)), Color32::WHITE);
                    }
                    let title = if it.title.is_empty() { tr!("Без названия", "Untitled") } else { it.title.as_str() };
                    line(ui, p.left_bottom() + egui::vec2(9.0, if it.info.is_empty() { 13.0 } else { 5.0 }), w - 18.0, title, egui::FontId::proportional(13.0), Color32::WHITE);
                    line(ui, p.left_bottom() + egui::vec2(9.0, 23.0), w - 18.0, &it.info, egui::FontId::proportional(11.5), theme::WEAK);
                    if resp.hovered() {
                        ui.painter().rect_stroke(r, 2.0, egui::Stroke::new(1.0_f32, theme::LIGHT_BLUE));
                    }
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    open(ui, row * cols + i, it);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages() {
        let r = parse_reviews(r#"<div data-panel="{}" class="review_box"> <div class="header"> 1 person found this helpful<br>2 funny</div><a href="https://steamcommunity.com/app/70" ><img></a>
            <div class="thumb"><img src="icon_thumbsDown.png"></div><div class="title"><a href="x">Not Recommended</a></div><div class="hours"> 5 hrs </div><div class="content ">Bad<br>game </div><div class="posted"> Posted 1 May. </div></div>"#);
        assert_eq!(r, [Review { appid: 70, positive: false, title: "Not Recommended".into(), hours: "5 hrs".into(), text: "Bad\ngame".into(), posted: "Posted 1 May.".into(), note: "1 person found this helpful".into() }]);
        let f = parse_friends(r#"<div class="selectable friend_block_v2 persona in-game " data-steamid="76561198000000001" data-search="x"><img src="https://a/a.jpg"><div class="friend_block_content">A &amp; B<br> <span class="friend_small_text"> <span>Portal 2</span> </span></div></div>"#);
        assert_eq!(f, [Friend { id: 76561198000000001, name: "A & B".into(), avatar: "https://a/a.jpg".into(), status: "Portal 2".into(), state: 2 }]);
        let g = parse_groups(r#"<div class="group_block invite_row"><img src="https://a/g.jpg"><a class="linkTitle" href="https://steamcommunity.com/groups/x">X</a><a class="groupMemberStat linkStandard" href="m">5 members</a></div>"#);
        assert_eq!(g, [Group { url: "https://steamcommunity.com/groups/x".into(), name: "X".into(), avatar: "https://a/g.jpg".into(), info: "5 members".into() }]);
        let a = parse_works(r#"<a href="https://steamcommunity.com/sharedfiles/filedetails/?id=5" class="profile_media_item ugc"><div style="background-image: url('https://i/1/?imw=3&amp;x');"><q class="ellipsis">T</q></div></a><a href="https://steamcommunity.com/sharedfiles/filedetails/?id=6">other</a>"#, Tab::Artwork);
        assert_eq!(a, [Work { id: 5, title: "T".into(), image: "https://i/1/?imw=3&x".into(), info: String::new() }]);
        let w = parse_works(r#"<div data-x class="workshopItem"><a href="https://steamcommunity.com/sharedfiles/filedetails/?id=7"><img class="workshopItemPreviewImage a" src="https://i/2"></a><div class="workshopItemTitle ellipsis">Mod</div><div class="workshopItemApp">Game</div></div>"#, Tab::Workshop);
        assert_eq!(w, [Work { id: 7, title: "Mod".into(), image: "https://i/2".into(), info: "Game".into() }]);
        let (got, given) = parse_awards(r#"<div class="profile_awards_section"><img class="profile_award_icon" src="https://i/19.png"/><div class="profile_award_name">Jester (x1)</div></div><div class="profile_awards_header_title"></div><div class="profile_awards_section"></div>"#);
        assert_eq!((got.as_slice(), given.len()), ([("https://i/19.png".to_string(), "Jester (x1)".to_string())].as_slice(), 0));
        // Rubbish gives nothing and does not panic.
        for bad in ["", "<a", "class=\"review_box\"", "sharedfiles/filedetails/?id=яяяяяяяяяяяяяяяяяяяяяяяяяяяяяяяяяяяяяяя"] {
            assert!(parse_reviews(bad).is_empty() && parse_friends(bad).is_empty() && parse_groups(bad).is_empty() && parse_works(bad, Tab::Videos).is_empty());
        }
    }
}
