//! Steam addresses opened by the program's own pages: a link to a store page, a profile, a group, a
//! mod or a guide leads there. Only what has no page here goes to the browser.

use crate::util::Shared as _;
use crate::net::Cmd;
use crate::person::Tab;
use crate::storewin::{Page, UiReq};
use crate::util::between;
use crate::LauncherApp;
use eframe::egui;

/// Where an address leads.
#[derive(Clone, Debug, PartialEq)]
pub enum Goto {
    Store(u32),
    /// A bundle (true) or a package.
    Offer(bool, u32),
    /// Another page of the store.
    StorePage(crate::storewin::Page),
    StoreTab(crate::storewin::Tab),
    Curator(u64),
    Hub(u32),
    /// A forum or a topic: its address, the game when it is a game's forum, is it a topic.
    Forum(String, Option<u32>, bool),
    Person(u64, Option<Tab>),
    /// A profile by its short name (the number is asked first).
    Vanity(String, Option<Tab>),
    Group(String),
    /// Something shared: a mod, a guide, a screenshot (its page tells which).
    File(u64),
    /// One review: its address.
    Review(String),
    Points,
    Cart,
    /// The live broadcast of a person.
    Broadcast(u64),
    /// A page of Steam Support.
    Support(String),
}

/// The page of the program for an address; None - only a browser can show it.
pub fn goto(url: &str) -> Option<Goto> {
    let u = url::Url::parse(url.trim()).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
    if u.host_str() == Some("help.steampowered.com") {
        return crate::support::page_address(u.as_str()).map(Goto::Support);
    }
    let parts: Vec<&str> = u.path_segments()?.filter(|p| !p.is_empty()).collect();
    let num = |i: usize| parts.get(i).and_then(|p| p.parse::<u64>().ok());
    let app = |i: usize| num(i).and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0);
    match (u.host_str()?, *parts.first()?) {
        ("store.steampowered.com", "app") => Some(Goto::Store(app(1)?)),
        ("store.steampowered.com", "bundle") => Some(Goto::Offer(true, app(1)?)),
        ("store.steampowered.com", "sub") => Some(Goto::Offer(false, app(1)?)),
        // "/curator/123-Name/sale/<name>", the same of a developer, a publisher, a franchise.
        ("store.steampowered.com", "curator" | "developer" | "publisher" | "franchise") if parts.get(2) == Some(&"sale") && parts.len() > 3 => {
            Some(Goto::StorePage(Page::Sale(u[..url::Position::AfterPath].replacen("http://", "https://", 1))))
        }
        ("store.steampowered.com", "charts") => Some(Goto::StoreTab(crate::storewin::Tab::Charts)),
        ("store.steampowered.com", "news") if parts.get(1..3) == Some(&["collection", "sales"]) => Some(Goto::StorePage(Page::Sales)),
        ("store.steampowered.com", "personalcalendar") => Some(Goto::StorePage(Page::Calendar)),
        // "/curator/123-Name/"
        ("store.steampowered.com", "curator") => parts.get(1)?.split('-').next()?.parse().ok().map(Goto::Curator),
        ("store.steampowered.com", "points") => Some(Goto::Points),
        ("store.steampowered.com", "cart") => Some(Goto::Cart),
        // "/app/<id>/discussions/<forum>/<topic>/", "/discussions/forum/<n>/<topic>/", the same of a group.
        ("steamcommunity.com", "app") if parts.get(2) == Some(&"discussions") => Some(Goto::Forum(u[..url::Position::AfterPath].to_string(), Some(app(1)?), parts.len() > 4)),
        ("steamcommunity.com", "discussions") => Some(Goto::Forum(u[..url::Position::AfterPath].to_string(), None, parts.len() > 3)),
        ("steamcommunity.com", "groups") if parts.get(2) == Some(&"discussions") => Some(Goto::Forum(u[..url::Position::AfterPath].to_string(), None, parts.len() > 4)),
        ("steamcommunity.com", "app") => Some(Goto::Hub(app(1)?)),
        ("steamcommunity.com", "broadcast") if parts.get(1) == Some(&"watch") => Some(Goto::Broadcast(num(2)?)),
        ("steamcommunity.com", "profiles" | "id") if crate::reviewpage::address(u.as_str()).is_some() => Some(Goto::Review(crate::reviewpage::address(u.as_str())?.0)),
        ("steamcommunity.com", "profiles") if parts.get(2) == Some(&"posthistory") => Some(Goto::Forum(format!("https://steamcommunity.com/profiles/{}/posthistory/", num(1)?), None, false)),
        ("steamcommunity.com", "profiles") => Some(Goto::Person(num(1)?, person_tab(&u, &parts)?)),
        ("steamcommunity.com", "id") => Some(Goto::Vanity(parts.get(1)?.to_string(), person_tab(&u, &parts)?)),
        ("steamcommunity.com", "groups") if parts.len() == 2 => Some(Goto::Group(format!("https://steamcommunity.com/groups/{}", parts[1]))),
        // Discussions of a mod: "/filedetails/discussions/<id>", a topic - "/filedetails/discussion/<id>/<topic>/".
        ("steamcommunity.com", "sharedfiles" | "workshop") if matches!(parts.get(2), Some(&"discussions" | &"discussion")) => {
            num(3)?;
            Some(Goto::Forum(u[..url::Position::AfterPath].to_string(), None, parts.len() > 4))
        }
        ("steamcommunity.com", "sharedfiles" | "workshop") if parts.get(1) == Some(&"filedetails") => {
            u.query_pairs().find(|q| q.0 == "id").and_then(|q| q.1.parse().ok()).map(Goto::File)
        }
        _ => None,
    }
}

/// The discussions of a mod.
pub fn mod_forum(id: u64) -> String {
    format!("https://steamcommunity.com/sharedfiles/filedetails/discussions/{id}")
}

/// The section of a person's address. None - a section the program has no page for.
fn person_tab(u: &url::Url, parts: &[&str]) -> Option<Option<Tab>> {
    match parts.get(2) {
        None => Some(None),
        Some(&"myworkshopfiles") if u.query_pairs().any(|q| q.0 == "section" && q.1 == "guides") => Some(Some(Tab::Guides)),
        // Pages of one review, one group of badges and the like are deeper: the whole section is shown.
        Some(s) => Tab::from_section(s).map(Some),
    }
}

/// What a "sharedfiles" page turned out to be.
#[derive(Clone, Debug, PartialEq)]
pub enum Shared {
    Guide(u32, String),
    Mod(u32, String),
    /// Picture address, title, SteamID64 of the author.
    Picture(String, String, u64),
}

pub fn parse_shared(html: &str) -> Option<Shared> {
    let app = || -> Option<(u32, String)> {
        let id = between(html, "steamcommunity.com/app/", "\"").and_then(|a| a.split('/').next()?.parse().ok())?;
        let name = between(html, "apphub_AppName ellipsis\">", "<").map(crate::util::html_unescape).unwrap_or_default();
        Some((id, name.trim().to_string()))
    };
    if html.contains("guideTopDescription") || html.contains("class=\"guide subSections\"") {
        return app().map(|a| Shared::Guide(a.0, a.1));
    }
    if let Some(m) = html.split_once("id=\"ActualMedia\"") {
        // The picture stands before its id or after it.
        let at = html.len() - m.1.len();
        let tag = html[..at].rfind('<').map(|i| &html[i..]).and_then(|t| t.split('>').next()).unwrap_or("");
        let link = html[..at].rfind("<a ").map(|i| &html[i..at]).and_then(|t| between(t, "href=\"", "\"")).filter(|h| h.contains("steamusercontent"));
        let src = link.or_else(|| between(tag, "src=\"", "\""))?;
        let title = between(html, "screenshotDescription\">", "<").or_else(|| between(html, "workshopItemTitle\">", "<")).map(crate::util::html_unescape).unwrap_or_default();
        let owner = between(html, "commentthread_PublishedFile_Public_", "_").and_then(|o| o.parse().ok()).unwrap_or(0);
        return Some(Shared::Picture(src.split('?').next().unwrap_or(src).replace("&amp;", "&"), title.trim().trim_matches('"').to_string(), owner));
    }
    html.contains("workshopItemTitle").then(app).flatten().map(|a| Shared::Mod(a.0, a.1))
}

impl LauncherApp {
    /// Open an address: in the program when it has such a page, otherwise in the browser.
    pub(crate) fn open_link(&mut self, ctx: &egui::Context, url: &str) {
        match goto(url) {
            Some(Goto::Store(id)) => self.open_store(Some(id), false),
            Some(Goto::Offer(bundle, id)) => self.open_store_offer(bundle, id),
            Some(Goto::Curator(id)) => self.open_curator(id),
            Some(Goto::StorePage(p)) => self.open_store_page(p),
            Some(Goto::StoreTab(t)) => {
                self.open_store(None, false);
                self.store_win.get_or_insert_with(crate::storewin::StoreWin::new).set_tab(t);
            }
            Some(Goto::Hub(id)) => {
                // The page finds out the name itself.
                self.open_community(id, String::new());
            }
            Some(Goto::Forum(url, app, topic)) => {
                match app {
                    Some(id) => {
                        self.open_community(id, String::new());
                        self.community_ui.tab = 0;
                    }
                    // A topic of a mod: the forum behind it is the list of that mod.
                    None if url.contains("/filedetails/discussion/") => {
                        let id = url.split("/discussion/").nth(1).and_then(|x| x.split('/').next()).unwrap_or("");
                        self.open_forums(Some(&mod_forum(id.parse().unwrap_or(0))));
                    }
                    None if url.trim_end_matches('/').ends_with("/discussions") && !url.contains("/groups/") => self.open_forums(None),
                    None => self.open_forums(Some(&url)),
                }
                if topic {
                    let _ = self.tx.send(Cmd::CommTopic { url, page: 0 });
                } else if let Some(id) = app {
                    self.community_ui.forum = Some((id, crate::forum::ForumUi::open(url)));
                }
            }
            Some(Goto::Person(id, tab)) => self.open_person_link(id, tab),
            Some(Goto::Vanity(name, tab)) => {
                let _ = self.tx.send(Cmd::OpenVanity(name, tab));
            }
            Some(Goto::Group(u)) => self.open_group(u),
            Some(Goto::File(id)) => {
                let _ = self.tx.send(Cmd::OpenShared(id));
            }
            Some(Goto::Review(u)) => {
                let _ = self.tx.send(Cmd::ReviewPage(u));
            }
            Some(Goto::Points) => self.open_points(),
            Some(Goto::Broadcast(id)) => self.open_broadcast(id, ""),
            Some(Goto::Cart) => self.open_cart(),
            Some(Goto::Support(u)) => self.open_support(Some(&u)),
            None => crate::util::open_url(ctx, url),
        }
    }

    pub(crate) fn open_person_link(&mut self, id: u64, tab: Option<Tab>) {
        let net = self.net.locked().clone();
        let me = net.my_id == Some(id);
        match tab {
            None => self.open_profile(id, &net),
            Some(Tab::Badges) if me => self.open_badges(),
            Some(Tab::Inventory) if me => self.open_inventory(false),
            Some(t) => {
                let name = net.roster.reading().get(&id).and_then(|f| f.persona_name.clone()).unwrap_or_default();
                self.open_person(id, name, t);
            }
        }
    }

    /// The shared thing is known: open its page.
    pub(crate) fn open_shared(&mut self, ctx: &egui::Context, id: u64, what: Option<Shared>) {
        match what {
            Some(Shared::Guide(app, name)) => {
                self.open_community(app, name);
                self.community_ui.tab = 1;
                let _ = self.tx.send(Cmd::CommGuide(id));
            }
            Some(Shared::Mod(app, name)) => {
                self.open_workshop(app, name, false);
                let mut cmds = Vec::new();
                self.ws_ui.ensure(app, &mut cmds);
                cmds.into_iter().for_each(|c| drop(self.tx.send(c)));
                self.ws_ui.open(id);
            }
            Some(Shared::Picture(url, caption, owner)) => {
                let file = Some((owner, id)).filter(|f| f.0 != 0);
                crate::viewer::open_pics(ctx, vec![crate::viewer::Pic { url, caption, file, ..Default::default() }], 0);
            }
            None => crate::util::open_url(ctx, format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}")),
        }
    }
}

/// Ask the main window to open an address (from pages without access to it).
pub fn open(url: impl Into<String>) {
    crate::storewin::ask(UiReq::Link(url.into()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let g = |u: &str| goto(u);
        assert_eq!(g("https://store.steampowered.com/app/220/HalfLife_2/?l=russian"), Some(Goto::Store(220)));
        assert_eq!(g("https://store.steampowered.com/bundle/232/"), Some(Goto::Offer(true, 232)));
        assert_eq!(g("https://store.steampowered.com/curator/1370293-The-Escapist/"), Some(Goto::Curator(1370293)));
        assert_eq!(g("https://steamcommunity.com/app/70/discussions/"), Some(Goto::Forum("https://steamcommunity.com/app/70/discussions/".into(), Some(70), false)));
        assert_eq!(g("https://steamcommunity.com/app/70/discussions/0/123/?ctp=2"), Some(Goto::Forum("https://steamcommunity.com/app/70/discussions/0/123/".into(), Some(70), true)));
        assert_eq!(g("https://steamcommunity.com/discussions/forum/1/"), Some(Goto::Forum("https://steamcommunity.com/discussions/forum/1/".into(), None, false)));
        assert_eq!(g("https://steamcommunity.com/app/70/"), Some(Goto::Hub(70)));
        assert_eq!(g("https://steamcommunity.com/broadcast/watch/76561198000000000"), Some(Goto::Broadcast(76561198000000000)));
        assert_eq!(g("https://steamcommunity.com/profiles/76561198000000000"), Some(Goto::Person(76561198000000000, None)));
        assert_eq!(g("https://steamcommunity.com/profiles/76561198000000000/badges/"), Some(Goto::Person(76561198000000000, Some(Tab::Badges))));
        assert_eq!(g("https://steamcommunity.com/id/some/recommended/70/"), Some(Goto::Review("https://steamcommunity.com/id/some/recommended/70".into())));
        assert_eq!(g("https://steamcommunity.com/id/some/recommended/"), Some(Goto::Vanity("some".into(), Some(Tab::Reviews))));
        assert_eq!(g("https://steamcommunity.com/id/some/myworkshopfiles/?section=guides"), Some(Goto::Vanity("some".into(), Some(Tab::Guides))));
        assert_eq!(g("https://steamcommunity.com/sharedfiles/filedetails/?id=123"), Some(Goto::File(123)));
        assert_eq!(g(&mod_forum(5)), Some(Goto::Forum(mod_forum(5), None, false)));
        let topic = "https://steamcommunity.com/workshop/filedetails/discussion/5/77/";
        assert_eq!(g(topic), Some(Goto::Forum(topic.into(), None, true)));
        assert_eq!(g("http://steamcommunity.com/groups/some/?x=1"), Some(Goto::Group("https://steamcommunity.com/groups/some".into())));
        // Foreign, dangerous or unknown addresses are not taken for our pages.
        for u in ["https://store.steampowered.com.evil.com/app/220", "javascript:alert(1)", "https://steamcommunity.com/login/home", "https://store.steampowered.com/app/abc", "file:///c:/x", ""] {
            assert_eq!(g(u), None, "{u}");
        }
    }

    #[test]
    fn shared_pages() {
        let guide = std::fs::read_to_string("testdata/steam/guide.html").unwrap();
        assert!(matches!(parse_shared(&guide), Some(Shared::Guide(70, _))), "{:?}", parse_shared(&guide));
        let item = std::fs::read_to_string("testdata/steam/workshop_item.html").unwrap();
        assert!(matches!(parse_shared(&item), Some(Shared::Mod(4000, _))), "{:?}", parse_shared(&item));
        assert_eq!(parse_shared("<html>"), None);
    }
}
