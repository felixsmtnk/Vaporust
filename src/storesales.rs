//! Sales of publishers, as in the store: the list of the ones that go on now and the page of each,
//! drawn by its publisher (header, tabs, sections with games and bundles, texts, pictures).

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{self, Color32, FontId, RichText};

use crate::net::Cmd;
use crate::store::{self, StoreCmd};
use crate::storewin::look::{self, Acts, Mine};
use crate::storewin::Page;
use crate::theme;

/// A sale in the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub clan: u32,
    pub gid: u64,
    pub title: String,
    pub image: String,
    pub start: u64,
    pub end: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Thing {
    App(u32),
    /// A bundle (true) or a package.
    Pack(bool, u32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Things(Vec<Thing>),
    /// Text with the codes of Steam.
    Text(String),
    /// (picture, address).
    Pictures(Vec<(String, String)>),
}

#[derive(Clone, Debug)]
pub struct Section {
    pub id: u64,
    pub title: String,
    pub subtitle: String,
    pub body: Body,
    /// Steam fills the section itself: how ("popularpurchased"...), at most so many games.
    pub smart: Option<(String, usize)>,
    /// Shown on these tabs; empty - always.
    pub tabs: Vec<u64>,
    pub back: Option<(Color32, Color32)>,
    pub text: Option<Color32>,
}

/// A bundle or a package on the page.
#[derive(Clone, Debug, Default)]
pub struct Pack {
    pub name: String,
    pub art: String,
    pub price: String,
    pub before: String,
    pub off: i32,
}

#[derive(Clone, Debug, Default)]
pub struct Sale {
    pub clan: u32,
    /// The number of the announcement: automatic sections ask by it.
    pub news: u64,
    pub title: String,
    pub subtitle: String,
    pub start: u64,
    pub end: u64,
    pub header: String,
    /// How much of the header is over the page, in points of a header 1920 wide.
    pub header_h: f32,
    pub logo: String,
    pub back: Option<Color32>,
    pub tabs: Vec<(u64, String)>,
    pub sections: Vec<Section>,
    pub packs: HashMap<(bool, u32), Pack>,
    /// The publisher: name, picture.
    pub by: (String, String),
}

const STORE: &str = "https://store.steampowered.com";
/// The full number of a group is this and its short number.
const GROUP: u64 = 103_582_791_429_521_408;
/// A page has no more parts than this.
const MAX_THINGS: usize = 400;

fn picture(clan: u32, file: &str) -> String {
    // Only a file name may stand here.
    if file.is_empty() || file.contains(['/', '\\', '?', ':']) {
        return String::new();
    }
    format!("https://clan.fastly.steamstatic.com/images/{clan}/{file}")
}

/// A list with a value for every language of Steam: the language of the program, English, any.
fn in_language(v: &serde_json::Value) -> String {
    let Some(l) = v.as_array() else { return String::new() };
    let at = |i: usize| l.get(i).and_then(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty());
    at(crate::lang::steam_number() as usize).or_else(|| at(0)).or_else(|| l.iter().find_map(|x| x.as_str().map(str::trim).filter(|s| !s.is_empty()))).unwrap_or("").to_string()
}

fn number(v: &serde_json::Value) -> u64 {
    v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0)
}

/// "rgba(12, 24, 38, 0.5)" or "#0c1826".
pub fn color(s: &str) -> Option<Color32> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix('#') {
        let n = u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6)?;
        return Some(Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8));
    }
    let l = s.split_once('(')?.1.strip_suffix(')')?;
    let v: Vec<f32> = l.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    let a = v.get(3).copied().unwrap_or(1.0).clamp(0.0, 1.0);
    let c = |i: usize| v.get(i).map(|x| x.clamp(0.0, 255.0) as u8);
    Some(Color32::from_rgba_unmultiplied(c(0)?, c(1)?, c(2)?, (a * 255.0) as u8))
}

/// Titles Steam gives by number.
fn standard_title(label: &str) -> &'static str {
    match label.strip_prefix("#Sale_default_label_").and_then(|n| n.parse::<u32>().ok()) {
        Some(1 | 261) => tr!("Со скидкой", "On sale"),
        Some(2) => tr!("Лидеры продаж", "Top sellers"),
        Some(3) => tr!("Бесплатные игры", "Free to play"),
        Some(18 | 268) => tr!("Скоро выйдут", "Coming soon"),
        Some(19) => tr!("Недавно анонсированы", "Just announced"),
        Some(20) => tr!("Недавно обновлены", "Recently updated"),
        Some(24 | 25 | 281) => tr!("Новинки", "New releases"),
        Some(26 | 267) => tr!("Избранные скидки", "Featured deals"),
        Some(28) => tr!("Играйте бесплатно", "Play for free"),
        Some(30 | 146) => tr!("Избранное", "Featured"),
        Some(40) => tr!("Гонки", "Racing"),
        Some(47 | 138) => tr!("Глубокий сюжет", "Story rich"),
        Some(57) => tr!("Для всей семьи", "Family friendly"),
        Some(77) => tr!("Больше хитов", "More hits"),
        Some(85) => tr!("Групповые ролевые игры", "Party-based RPGs"),
        Some(148 | 251) => tr!("Все игры", "All games"),
        Some(151 | 152) => tr!("Специальные предложения", "Special offers"),
        Some(211 | 212) => tr!("Популярные будущие новинки", "Popular upcoming"),
        Some(215) => tr!("Бесплатные демоверсии", "Free demos"),
        Some(246 | 280) => tr!("Дополнения", "DLC"),
        Some(260) => tr!("Рекомендовано вам", "Recommended for you"),
        _ => "",
    }
}

fn smart_title(kind: &str) -> &'static str {
    match kind {
        "popularpurchased" => tr!("Лидеры продаж", "Top sellers"),
        "discounted" | "popularpurchaseddiscounted" => tr!("Со скидкой", "On sale"),
        "all_upcoming" => tr!("Скоро выйдут", "Coming soon"),
        "all_released" => tr!("Все игры", "All games"),
        _ => "",
    }
}

/// The documents of the page "sales" of the news: (group, event), newest first.
pub fn parse_list(html: &str) -> Vec<(u32, u64)> {
    let Some(raw) = html.split("data-initialEvents=\"").nth(1).or_else(|| html.split("data-initialevents=\"").nth(1)).and_then(|t| t.split('"').next()) else { return Vec::new() };
    let v: serde_json::Value = serde_json::from_str(&crate::util::html_unescape(raw)).unwrap_or_default();
    v["documents"].as_array().into_iter().flatten().filter_map(|d| Some((u32::try_from(number(&d["clanid"])).ok()?, number(&d["unique_id"])))).filter(|d| d.0 != 0 && d.1 != 0).collect()
}

fn data(e: &serde_json::Value) -> serde_json::Value {
    e["jsondata"].as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default()
}

fn clan_of(e: &serde_json::Value) -> u32 {
    (number(&e["clan_steamid"]) & 0xffff_ffff) as u32
}

fn title_of(e: &serde_json::Value) -> String {
    let t = e["announcement_body"]["headline"].as_str().filter(|s| !s.trim().is_empty()).or(e["event_name"].as_str()).unwrap_or("");
    t.trim().to_string()
}

pub fn parse_cards(v: &serde_json::Value) -> Vec<Card> {
    v["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let (d, clan) = (data(e), clan_of(e));
            let image = ["localized_capsule_image", "localized_title_image", "localized_sale_header"].iter().map(|k| in_language(&d[*k])).find(|s| !s.is_empty()).unwrap_or_default();
            let c = Card { clan, gid: number(&e["gid"]), title: title_of(e), image: picture(clan, &image), start: number(&e["rtime32_start_time"]), end: number(&e["rtime32_end_time"]) };
            (c.gid != 0 && !c.title.is_empty()).then_some(c)
        })
        .collect()
}

async fn get(url: &str) -> Result<String, String> {
    let http = steam::core::net::steam_web_client().map_err(|e| e.to_string())?;
    http.get(url).send().await.map_err(|e| e.to_string())?.text().await.map_err(|e| e.to_string())
}

/// Sales that go on now or start soon.
pub async fn load_list() -> Result<Vec<Card>, String> {
    let l = crate::lang::steam();
    let docs = parse_list(&get(&format!("{STORE}/news/collection/sales/?l={l}")).await?);
    if docs.is_empty() {
        return Err(tr!("Steam не прислал список распродаж", "Steam did not send the list of sales").into());
    }
    let parts: Vec<_> = docs[..docs.len().min(240)]
        .chunks(60)
        .map(|p| {
            let join = |f: &dyn Fn(&(u32, u64)) -> String| p.iter().map(f).collect::<Vec<_>>().join(",");
            format!("{STORE}/events/ajaxgeteventdetails/?uniqueid_list={}&clanid_list={}&l={l}&only_summaries=true", join(&|d| d.1.to_string()), join(&|d| d.0.to_string()))
        })
        .collect();
    let mut set = tokio::task::JoinSet::new();
    for (i, url) in parts.into_iter().enumerate() {
        set.spawn(async move { (i, get(&url).await.ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).map(|v| parse_cards(&v)).unwrap_or_default()) });
    }
    let mut got: Vec<(usize, Vec<Card>)> = Vec::new();
    while let Some(r) = set.join_next().await {
        got.extend(r.ok());
    }
    got.sort_by_key(|g| g.0);
    let now = crate::util::unix_now();
    let mut out: Vec<Card> = got.into_iter().flat_map(|g| g.1).filter(|c| c.end > now).collect();
    let mut seen = std::collections::HashSet::new();
    out.retain(|c| seen.insert(c.gid));
    Ok(out)
}

/// The page of a sale from its event.
pub fn parse_sale(e: &serde_json::Value) -> Sale {
    let (d, clan) = (data(e), clan_of(e));
    let mut out = Sale {
        clan,
        news: number(&e["announcement_body"]["gid"]),
        title: title_of(e),
        subtitle: in_language(&d["localized_subtitle"]),
        start: number(&e["rtime32_start_time"]),
        end: number(&e["rtime32_end_time"]),
        header: picture(clan, &in_language(&d["localized_sale_header"])),
        logo: picture(clan, &in_language(&d["localized_sale_logo"])),
        header_h: d["sale_header_offset"].as_f64().unwrap_or(460.0).clamp(150.0, 900.0) as f32,
        back: d["sale_background_color"].as_str().and_then(color),
        ..Default::default()
    };
    let mut left = MAX_THINGS;
    for s in d["sale_sections"].as_array().into_iter().flatten().take(80) {
        let kind = s["section_type"].as_str().unwrap_or("");
        let label = |v: &serde_json::Value| {
            let own = in_language(&v["localized_label"]);
            if own.is_empty() { standard_title(v["default_label"].as_str().unwrap_or("")).to_string() } else { own }
        };
        if kind == "tabs" {
            if out.tabs.is_empty() {
                out.tabs = s["tabs"].as_array().into_iter().flatten().map(|t| (number(&t["unique_id"]), label(t))).filter(|t| !t.1.is_empty()).take(20).collect();
            }
            continue;
        }
        let mut title = label(s);
        let flavor = s["smart_section_type"].as_str().unwrap_or("");
        let mut smart = None;
        let body = match kind {
            "items" | "trailercarousel" | "sale_item_browser" => {
                let l: Vec<Thing> = s["capsules"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| {
                        let id = u32::try_from(number(&c["id"])).ok().filter(|n| *n != 0)?;
                        Some(match c["type"].as_str()? {
                            "bundle" => Thing::Pack(true, id),
                            "sub" => Thing::Pack(false, id),
                            _ => Thing::App(id),
                        })
                    })
                    .take(left)
                    .collect();
                left -= l.len();
                // "wishlist" and the recommenders are about the account, the public page has no answer.
                let auto = if kind == "sale_item_browser" { "popularpurchased" } else { flavor };
                if (s["smart_section"] == true || kind == "sale_item_browser") && !smart_title(auto).is_empty() {
                    let max = number(&s["smart_section_max_apps"]).max(number(&s["cap_item_count"])) as usize;
                    smart = Some((auto.to_string(), if max == 0 { 24 } else { max.min(48) }));
                    if title.is_empty() {
                        title = if kind == "sale_item_browser" { tr!("Все предложения", "All offers") } else { smart_title(auto) }.to_string();
                    }
                }
                Body::Things(l)
            }
            "text_section" => Body::Text(in_language(&s["text_section_contents"])),
            "title_image" | "links" => Body::Pictures(
                s["links"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|l| {
                        let p = picture(clan, &in_language(&l["localized_link_capsule"]));
                        (!p.is_empty()).then(|| (p, l["url"].as_str().filter(|u| u.starts_with("https://")).unwrap_or("").to_string()))
                    })
                    .take(24)
                    .collect(),
            ),
            _ => continue,
        };
        let empty = match &body {
            Body::Things(l) => l.is_empty() && smart.is_none(),
            Body::Text(t) => t.is_empty(),
            Body::Pictures(l) => l.is_empty(),
        };
        if empty {
            continue;
        }
        let c = |k: &str| s[k].as_str().and_then(color);
        let back = (s["disable_background"] != true).then(|| (c("background_gradient_top"), c("background_gradient_bottom"))).and_then(|b| match b {
            (None, None) => None,
            (a, b) => Some((a.or(b).unwrap_or_default(), b.or(a).unwrap_or_default())),
        });
        out.sections.push(Section {
            id: number(&s["unique_id"]),
            title,
            subtitle: in_language(&s["localized_subtitle"]),
            body,
            smart,
            tabs: s["show_on_tabs"].as_array().into_iter().flatten().map(number).collect(),
            back,
            text: c("label_color"),
        });
    }
    out
}

/// Bundles and packages with their prices.
async fn load_packs(ids: &[(bool, u32)], cc: &str) -> HashMap<(bool, u32), Pack> {
    let mut out = HashMap::new();
    for part in ids.chunks(60) {
        let q: Vec<serde_json::Value> = part.iter().map(|(b, id)| serde_json::json!({ if *b { "bundleid" } else { "packageid" }: id })).collect();
        let Ok(items) = crate::storeextra::store_items(serde_json::Value::Array(q), serde_json::json!({ "include_assets": true, "include_all_purchase_options": true }), cc).await else { continue };
        for i in items {
            // 1 - a package, 2 - a bundle.
            let (bundle, id) = (i["item_type"].as_u64() == Some(2), number(&i["id"]) as u32);
            let Some(name) = i["name"].as_str().filter(|n| !n.is_empty()) else { continue };
            let a = &i["assets"];
            let art = a["asset_url_format"].as_str().zip(a["header"].as_str().or(a["main_capsule"].as_str())).map(|(p, f)| crate::storeextra::asset(p, f)).unwrap_or_default();
            let b = &i["best_purchase_option"];
            out.insert(
                (bundle, id),
                Pack {
                    name: name.to_string(),
                    art,
                    price: b["formatted_final_price"].as_str().unwrap_or("").to_string(),
                    before: b["formatted_original_price"].as_str().or(b["formatted_price_before_bundle_discount"].as_str()).unwrap_or("").to_string(),
                    off: number(&b["discount_pct"]).max(number(&b["bundle_discount_pct"])).min(100) as i32,
                },
            );
        }
    }
    out
}

/// `key` - "<group>/<event>" or an address of a sale page in the store.
pub async fn load(key: &str, cc: &str) -> Result<Sale, String> {
    let nothing = || tr!("Распродажа уже закончилась или ее страница закрыта", "The sale is over or its page is closed").to_string();
    let l = crate::lang::steam();
    let ids = if key.starts_with(STORE) {
        let t = crate::util::html_unescape(&get(key).await?);
        let num = |k: &str| t.split(k).nth(1).map(|x| x.trim_start_matches(['"', ':']).chars().take_while(char::is_ascii_digit).collect::<String>()).and_then(|x| x.parse::<u64>().ok());
        num("\"clanAccountID\"").zip(num("\"gidEvent\""))
    } else {
        key.split_once('/').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
    };
    let (clan, gid) = ids.ok_or_else(nothing)?;
    let (event, by) = tokio::join!(
        async { get(&format!("{STORE}/events/ajaxgetpartnerevent?appid=0&clan_accountid={clan}&event_gid={gid}&l={l}")).await },
        async { get(&format!("https://steamcommunity.com/gid/{}/ajaxgetvanityandclanid/", GROUP + clan)).await }
    );
    let v: serde_json::Value = serde_json::from_str(&event?).map_err(|_| nothing())?;
    let mut s = parse_sale(&v["event"]);
    if s.title.is_empty() || s.clan as u64 != clan {
        return Err(nothing());
    }
    let who: serde_json::Value = by.ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    s.by = (who["group_name"].as_str().unwrap_or("").to_string(), who["avatar_full_url"].as_str().unwrap_or("").to_string());
    // Sections Steam fills itself: one request for every way, each section takes its own number of games.
    let mut set = tokio::task::JoinSet::new();
    let ways: std::collections::BTreeSet<String> = s.sections.iter().filter_map(|x| x.smart.as_ref().map(|m| m.0.clone())).collect();
    for way in ways.into_iter().take(8) {
        let url = format!("{STORE}/saleaction/ajaxgetsaledynamicappquery?cc={cc}&l={l}&clanAccountID={clan}&clanAnnouncementGID={}&flavor={way}&start=0&count=50&return_capsules=true&origin={STORE}", s.news);
        set.spawn(async move {
            let v: serde_json::Value = get(&url).await.ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
            (way, v["appids"].as_array().into_iter().flatten().filter_map(|x| u32::try_from(x.as_u64()?).ok()).collect::<Vec<u32>>())
        });
    }
    let mut filled: HashMap<String, Vec<u32>> = HashMap::new();
    while let Some(r) = set.join_next().await {
        filled.extend(r.ok());
    }
    for x in &mut s.sections {
        let (Some((way, max)), Body::Things(l)) = (&x.smart, &mut x.body) else { continue };
        for id in filled.get(way).into_iter().flatten() {
            if l.len() >= *max {
                break;
            }
            if !l.contains(&Thing::App(*id)) {
                l.push(Thing::App(*id));
            }
        }
    }
    s.sections.retain(|x| !matches!(&x.body, Body::Things(l) if l.is_empty()));
    let mut packs: Vec<(bool, u32)> = s.sections.iter().filter_map(|x| if let Body::Things(l) = &x.body { Some(l) } else { None }).flatten().filter_map(|t| if let Thing::Pack(b, id) = t { Some((*b, *id)) } else { None }).collect();
    packs.sort_unstable();
    packs.dedup();
    s.packs = load_packs(&packs, cc).await;
    Ok(s)
}

/// "Ends in 3 days", "Starts in 2 hours".
fn when(start: u64, end: u64, now: u64) -> String {
    let span = |t: u64| {
        let h = t.div_ceil(3600);
        if h > 48 {
            trf!("{} дн.", "{} days", h.div_ceil(24))
        } else {
            trf!("{} ч", "{} h", h.max(1))
        }
    };
    if start > now {
        trf!("Начнется через {}", "Starts in {}", span(start - now))
    } else if end > now {
        trf!("Закончится через {}", "Ends in {}", span(end - now))
    } else {
        tr!("Закончилась", "Over").to_string()
    }
}

/// The list of sales.
pub(crate) fn list_page(ui: &mut egui::Ui, st: &store::StoreState, acts: &mut Acts) {
    if st.sale_list.is_none() && st.first_ask("sale list") {
        acts.cmds.push(Cmd::Store(StoreCmd::SaleList));
    }
    egui::ScrollArea::vertical().id_salt("sales").auto_shrink([false, false]).show(ui, |ui| {
        theme::centered(ui, 1180.0, |ui| {
            theme::page_head(ui, None, tr!("Распродажи издателей", "Publisher sales"), |_| {});
            ui.label(RichText::new(tr!("Распродажи и фестивали, которые идут в магазине прямо сейчас.", "Sales and festivals going on in the store right now.")).size(12.5).color(theme::WEAK));
            ui.add_space(10.0);
            let list: Arc<Vec<Card>> = match &st.sale_list {
                None => {
                    ui.vertical_centered(crate::spin::spinner);
                    return;
                }
                Some(Err(e)) => {
                    if theme::failed(ui, e) {
                        acts.cmds.push(Cmd::Store(StoreCmd::SaleList));
                    }
                    return;
                }
                Some(Ok(l)) => l.clone(),
            };
            if list.is_empty() {
                theme::empty(ui, theme::icon_tag, tr!("Сейчас распродаж нет", "No sales now"), "");
                return;
            }
            const GAP: f32 = 12.0;
            let w = ui.available_width();
            let n = (((w + GAP) / (320.0 + GAP)).floor() as usize).max(1);
            let cw = (w + GAP) / n as f32 - GAP;
            let t = crate::util::unix_now();
            for line in list.chunks(n) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    for c in line {
                        if list_card(ui, c, cw, t) {
                            acts.page = Some(Page::Sale(format!("{}/{}", c.clan, c.gid)));
                        }
                    }
                });
                ui.add_space(GAP - ui.spacing().item_spacing.y);
            }
            ui.add_space(16.0);
        });
    });
}

fn list_card(ui: &mut egui::Ui, c: &Card, w: f32, t: u64) -> bool {
    let h = w * 9.0 / 16.0;
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, h + 60.0), egui::Sense::click());
    if !ui.is_rect_visible(r) {
        return false;
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.painter().rect_filled(r, 2.0, look::plate_bg(resp.hovered()));
    let img = egui::Rect::from_min_size(r.min, egui::vec2(w, h));
    if c.image.is_empty() {
        ui.painter().rect_filled(img, 2.0, theme::CARD());
        theme::icon_tag(ui.painter(), egui::Rect::from_center_size(img.center(), egui::vec2(30.0, 30.0)), theme::DIM);
    } else {
        crate::newsfeed::cover_image(ui, img, &c.image);
    }
    if c.start <= t {
        let g = ui.painter().layout_no_wrap(tr!("ИДЕТ СЕЙЧАС", "LIVE NOW").to_string(), theme::semibold(10.5), Color32::WHITE);
        let b = egui::Rect::from_min_size(img.left_top() + egui::vec2(0.0, 8.0), g.size() + egui::vec2(14.0, 6.0));
        ui.painter().rect_filled(b, 0.0, theme::ACCENT());
        ui.painter().galley(b.center() - g.size() / 2.0, g, Color32::WHITE);
    }
    let title = crate::richtext::fix(ui, &c.title);
    let g = theme::fit_line(ui, &title, theme::semibold(14.5), Color32::WHITE, w - 20.0);
    ui.painter().galley(egui::pos2(r.left() + 10.0, img.bottom() + 9.0), g, Color32::WHITE);
    ui.painter().text(egui::pos2(r.left() + 10.0, r.bottom() - 11.0), egui::Align2::LEFT_BOTTOM, when(c.start, c.end, t), FontId::proportional(12.0), theme::WEAK);
    resp.clicked()
}

/// The page of a sale. `tab` - the open tab of the page.
pub(crate) fn sale_page(ui: &mut egui::Ui, key: &str, tab: &mut u64, st: &store::StoreState, m: &Mine, acts: &mut Acts) {
    if !st.sale_pages.contains_key(key) && st.first_ask(format!("sale {key}")) {
        acts.cmds.push(Cmd::Store(StoreCmd::SalePage(key.to_string())));
    }
    let s: Arc<Sale> = match st.sale_pages.get(key) {
        None => {
            ui.add_space(60.0);
            ui.vertical_centered(crate::spin::spinner);
            return;
        }
        Some(Err(e)) => {
            if theme::failed(ui, e) {
                acts.cmds.push(Cmd::Store(StoreCmd::SalePage(key.to_string())));
            }
            return;
        }
        Some(Ok(s)) => s.clone(),
    };
    egui::ScrollArea::vertical().id_salt(("sale", key)).auto_shrink([false, false]).show(ui, |ui| {
        if let Some(c) = s.back {
            // The colour of the sale over the page, dimmer: the text stays light.
            let r = ui.clip_rect();
            ui.painter().rect_filled(r, 0.0, theme::lerp_color(theme::store_navy().1, c.to_opaque(), 0.16));
        }
        head(ui, &s);
        theme::centered(ui, 1180.0, |ui| {
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if !s.by.1.is_empty() {
                    ui.add(egui::Image::new(s.by.1.as_str()).fit_to_exact_size(egui::vec2(34.0, 34.0)).rounding(2.0));
                }
                if !s.by.0.is_empty() {
                    let name = crate::richtext::fix(ui, &s.by.0);
                    if ui.link(RichText::new(name).font(theme::semibold(14.0))).on_hover_text(tr!("Страница издателя", "The publisher's page")).clicked() {
                        acts.page = Some(Page::Curator(s.clan as u64));
                    }
                }
                ui.label(RichText::new(when(s.start, s.end, crate::util::unix_now())).size(12.5).color(theme::LIME));
            });
            if !s.subtitle.is_empty() {
                ui.add_space(4.0);
                let t = crate::richtext::fix(ui, &s.subtitle);
                ui.add(egui::Label::new(RichText::new(t).size(13.5).color(theme::TEXT)).wrap());
            }
            if s.tabs.len() > 1 {
                if !s.tabs.iter().any(|t| t.0 == *tab) {
                    *tab = s.tabs[0].0;
                }
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    for (id, name) in &s.tabs {
                        let name = crate::richtext::fix(ui, name);
                        theme::tab_value(ui, tab, *id, name);
                    }
                });
            }
            for x in s.sections.iter().filter(|x| x.tabs.is_empty() || s.tabs.len() < 2 || x.tabs.contains(tab)) {
                section(ui, x, &s, st, m, acts);
            }
            ui.add_space(24.0);
        });
    });
}

/// The header of the sale: its picture over the whole width, the logo over it.
fn head(ui: &mut egui::Ui, s: &Sale) {
    let w = ui.available_width();
    if s.header.is_empty() {
        ui.add_space(14.0);
        theme::centered(ui, 1180.0, |ui| {
            theme::page_head(ui, None, &crate::richtext::fix(ui, &s.title), |_| {});
        });
        return;
    }
    let h = (w * s.header_h / 1920.0).clamp(120.0, 420.0);
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
    if !ui.is_rect_visible(r) {
        return;
    }
    use crate::theme::QuietImage as _;
    // The upper part of the picture: the lower one goes behind the page in Steam.
    let img = egui::Image::new(crate::imgload::sized(&s.header, 1600));
    if let Some(z) = img.load_for_size(ui.ctx(), r.size()).ok().and_then(|p| p.size()).filter(|z| z.x > 0.0 && z.y > 0.0) {
        let k = (w / z.x).max(h / z.y);
        let part = egui::vec2(w / (z.x * k), h / (z.y * k));
        img.uv(egui::Rect::from_min_size(egui::pos2(0.5 - part.x / 2.0, 0.0), part)).paint_quiet(ui, r);
    }
    if !s.logo.is_empty() {
        let room = r.shrink2(egui::vec2(w * 0.2, h * 0.12));
        let img = egui::Image::new(crate::imgload::still(&s.logo));
        if let Some(z) = img.load_for_size(ui.ctx(), room.size()).ok().and_then(|p| p.size()).filter(|z| z.x > 0.0 && z.y > 0.0) {
            let k = (room.width() / z.x).min(room.height() / z.y).min(1.5);
            img.paint_quiet(ui, egui::Rect::from_center_size(room.center(), z * k));
        }
    }
}

fn section(ui: &mut egui::Ui, x: &Section, s: &Sale, st: &store::StoreState, m: &Mine, acts: &mut Acts) {
    ui.add_space(12.0);
    let back = ui.painter().add(egui::Shape::Noop);
    let edge = if x.back.is_some() { 14.0 } else { 0.0 };
    let r = egui::Frame::none().inner_margin(egui::Margin::same(edge)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let c = x.text.map(Color32::to_opaque).unwrap_or(Color32::WHITE);
        if !x.title.is_empty() {
            let t = crate::richtext::fix(ui, &x.title);
            ui.add(egui::Label::new(RichText::new(t).font(theme::semibold(19.0)).color(readable(c, x.back))).wrap());
        }
        if !x.subtitle.is_empty() {
            let t = crate::richtext::fix(ui, &x.subtitle);
            ui.add(egui::Label::new(RichText::new(t).size(13.0).color(readable(c, x.back).gamma_multiply(0.85))).wrap());
        }
        if !x.title.is_empty() || !x.subtitle.is_empty() {
            ui.add_space(8.0);
        }
        match &x.body {
            Body::Things(l) => things(ui, x.id, l, s, st, m, acts),
            Body::Text(t) => {
                ui.scope(|ui| {
                    ui.visuals_mut().override_text_color = Some(readable(c, x.back));
                    crate::richtext::show_blocks(ui, &store::written_blocks(t));
                });
            }
            Body::Pictures(l) => {
                let n = if l.len() == 1 { 1 } else { ((ui.available_width() / 300.0) as usize).clamp(1, l.len()) };
                let w = (ui.available_width() + 10.0) / n as f32 - 10.0;
                for line in l.chunks(n) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        for (p, url) in line {
                            let sense = if url.is_empty() { egui::Sense::hover() } else { egui::Sense::click() };
                            let img = egui::Image::new(crate::imgload::still(p)).fit_to_original_size(1.0).max_width(w).sense(sense);
                            let resp = ui.add(img);
                            if !url.is_empty() && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                crate::route::open(url.clone());
                            }
                        }
                    });
                }
            }
        }
    });
    if let Some((a, b)) = x.back {
        let q = r.response.rect;
        let mut mesh = egui::Mesh::default();
        // On a light page these colours would hide the cards: a little dimmer than the publisher wants.
        let dim = |c: Color32| theme::lerp_color(theme::store_navy().1, c.to_opaque(), 0.72 * c.a() as f32 / 255.0);
        for (p, c) in [(q.left_top(), a), (q.right_top(), a), (q.right_bottom(), b), (q.left_bottom(), b)] {
            mesh.colored_vertex(p, dim(c));
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        ui.painter().set(back, egui::Shape::mesh(mesh));
    }
}

/// The colour of the text, or white / black if it cannot be read on this background.
fn readable(c: Color32, back: Option<(Color32, Color32)>) -> Color32 {
    let light = |c: Color32| 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
    let b = back.map_or(35.0, |b| light(b.0.to_opaque()) * 0.72 * b.0.a() as f32 / 255.0 + 12.0);
    if (light(c) - b).abs() > 70.0 {
        c
    } else if b > 140.0 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

fn things(ui: &mut egui::Ui, id: u64, l: &[Thing], s: &Sale, st: &store::StoreState, m: &Mine, acts: &mut Acts) {
    const GAP: f32 = 10.0;
    let w = ui.available_width();
    let n = (((w + GAP) / (214.0 + GAP)).floor() as usize).max(2);
    let cw = (w + GAP) / n as f32 - GAP;
    // Things that are not sold in the region have no name: they are left out.
    let l: Vec<Thing> = l.iter().copied().filter(|t| !matches!(t, Thing::Pack(b, id) if !s.packs.contains_key(&(*b, *id)))).collect();
    let key = egui::Id::new(("sale_all", s.clan, id));
    let all: bool = ui.data(|d| d.get_temp(key)).unwrap_or(false);
    let shown = if all { l.len() } else { l.len().min(n * 3) };
    for line in l[..shown].chunks(n) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for t in line {
                match *t {
                    Thing::App(id) => {
                        let a = st.apps.get(&id);
                        if a.is_none() && ui.is_rect_visible(egui::Rect::from_min_size(ui.cursor().min, egui::vec2(cw, 100.0))) {
                            acts.missing.push(id);
                        }
                        if look::card(ui, id, a, cw, m).clicked() {
                            acts.page = Some(Page::Game(id));
                        }
                    }
                    Thing::Pack(b, id) => {
                        if s.packs.get(&(b, id)).is_some_and(|p| pack_card(ui, p, cw)) {
                            acts.page = Some(Page::Offer(b, id));
                        }
                    }
                }
            }
        });
        ui.add_space(GAP - ui.spacing().item_spacing.y);
    }
    if l.len() > shown && ui.button(trf!("Показать все ({})", "Show all ({})", l.len())).clicked() {
        ui.data_mut(|d| d.insert_temp(key, true));
    }
}

fn pack_card(ui: &mut egui::Ui, p: &Pack, w: f32) -> bool {
    let h = w * 215.0 / 460.0;
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, h + 27.0), egui::Sense::click());
    if !ui.is_rect_visible(r) {
        return false;
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.painter().rect_filled(r, 2.0, look::plate_bg(resp.hovered()));
    let img = egui::Rect::from_min_size(r.min, egui::vec2(w, h));
    theme::game_pic(ui, img, &p.art, &p.name);
    if !p.price.is_empty() {
        theme::price_plate(ui.painter(), img.right_bottom(), p.off, &p.before, &p.price);
    }
    let name = crate::richtext::fix(ui, &p.name);
    let g = theme::fit_line(ui, &name, FontId::proportional(12.5), theme::TEXT2, w - 16.0);
    ui.painter().galley(egui::pos2(r.left() + 8.0, img.bottom() + 13.5 - g.size().y / 2.0), g, theme::TEXT2);
    resp.on_hover_text(p.name.as_str()).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        assert_eq!(color("rgba(12, 24, 38, 1)"), Some(Color32::from_rgb(12, 24, 38)));
        assert_eq!(color("#0c1826"), Some(Color32::from_rgb(12, 24, 38)));
        assert_eq!(color("rgba(1, 2)"), None);
        assert_eq!(color("red"), None);
        assert_eq!(color("#zzzzzz"), None);
    }

    #[test]
    fn reads_a_sale() {
        let inner = serde_json::json!({
            "localized_sale_header": ["head.jpg"], "localized_sale_logo": [null, "../../evil.png"], "sale_background_color": "rgba(0, 0, 0, 1)",
            "sale_sections": [
                {"section_type": "tabs", "tabs": [{"unique_id": 1, "localized_label": ["One"]}, {"unique_id": 2, "localized_label": ["Two"]}]},
                {"section_type": "items", "unique_id": 5, "show_on_tabs": [2], "default_label": "#Sale_default_label_2", "capsules": [{"id": 10, "type": "game"}, {"id": 11, "type": "bundle"}, {"id": 12, "type": "sub"}, {"id": 0, "type": "game"}]},
                {"section_type": "items", "smart_section": true, "smart_section_type": "wishlist"},
                {"section_type": "items", "smart_section": true, "smart_section_type": "discounted", "smart_section_max_apps": 8},
                {"section_type": "links", "links": [{"url": "javascript:alert(1)", "localized_link_capsule": ["a.png"]}, {"url": "https://store.steampowered.com/app/10", "localized_link_capsule": ["b.png"]}]},
                {"section_type": "text_section", "text_section_contents": ["[b]Hi[/b]"]},
                {"section_type": "curator"}, {"section_type": 7}
            ]
        });
        let e = serde_json::json!({"gid": "5", "clan_steamid": "103582791429521409", "event_name": "Sale", "rtime32_start_time": 5, "rtime32_end_time": 9, "jsondata": inner.to_string(), "announcement_body": {"gid": "77"}});
        let s = parse_sale(&e);
        assert_eq!((s.clan, s.news, s.title.as_str()), (1, 77, "Sale"));
        assert_eq!(s.header, "https://clan.fastly.steamstatic.com/images/1/head.jpg");
        assert_eq!(s.logo, "", "a path instead of a file name");
        assert_eq!(s.tabs.len(), 2);
        assert_eq!(s.sections.len(), 4);
        assert_eq!(s.sections[0].body, Body::Things(vec![Thing::App(10), Thing::Pack(true, 11), Thing::Pack(false, 12)]));
        assert_eq!(s.sections[0].tabs, [2]);
        assert!(!s.sections[0].title.is_empty());
        assert_eq!(s.sections[1].smart, Some(("discounted".into(), 8)));
        let Body::Pictures(p) = &s.sections[2].body else { panic!() };
        assert_eq!((p[0].1.as_str(), p[1].1.is_empty()), ("", false));
        // Garbage makes an empty page, not a crash.
        assert!(parse_sale(&serde_json::json!({"jsondata": "{", "gid": []})).sections.is_empty());
        assert_eq!(parse_list("<div data-initialEvents=\"{&quot;documents&quot;:[{&quot;clanid&quot;:3,&quot;unique_id&quot;:&quot;9&quot;},{&quot;clanid&quot;:0}]}\">"), [(3, 9)]);
        assert!(parse_list("nothing").is_empty());
    }

    /// Live, no login: the list of sales and the first pages with games.
    #[test]
    #[ignore]
    fn sales_come_live() {
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let l = load_list().await.unwrap();
            println!("sales: {}", l.len());
            assert!(!l.is_empty());
            for c in l.iter().take(4) {
                let s = load(&format!("{}/{}", c.clan, c.gid), "US").await.unwrap();
                println!("{}: {} sections, {} tabs, {} packs, by {}", s.title, s.sections.len(), s.tabs.len(), s.packs.len(), s.by.0);
            }
        });
    }
}
