//! Guides of a game: the list with search, order and categories, and a guide in full - header,
//! contents, sections, author, numbers, comments. Both are read from the community pages.

use crate::comments::{CommentsUi, Key};
use crate::net::{Cmd, NetState};
use crate::richtext::Item;
use crate::theme::{self, QuietImage};
use crate::util::between;
use aurelia::steam_client::SteamClient;
use eframe::egui::{self, Color32};

#[derive(Clone, Debug, Default)]
pub struct Guide {
    pub id: u64,
    pub title: String,
    pub desc: String,
    pub preview: String,
    pub author: String,
    /// None - not enough ratings yet.
    pub stars: Option<u8>,
}

/// What the list shows: search text, order, category, page from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    pub order: &'static str,
    pub tag: String,
    pub page: u32,
}

impl Default for Query {
    fn default() -> Self {
        Query { text: String::new(), order: "trend", tag: String::new(), page: 0 }
    }
}

const PER_PAGE: u32 = 30;

fn orders() -> [(&'static str, &'static str); 3] {
    [("trend", tr!("Популярные", "Most popular")), ("toprated", tr!("С лучшей оценкой", "Top rated")), ("mostrecent", tr!("Новые", "Most recent"))]
}

#[derive(Clone, Debug, Default)]
pub struct GuideList {
    pub total: u32,
    pub list: Vec<Guide>,
    /// Categories of the filter: Steam's value and its name.
    pub tags: Vec<(String, String)>,
}

fn text(s: &str) -> String {
    crate::store::plain_text(s).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// ".../4-star.png", ".../4-star_large.png" -> 4.
fn star_count(s: &str) -> Option<u8> {
    let i = s.find("-star")?;
    s[..i].chars().next_back()?.to_digit(10).filter(|n| *n <= 5).map(|n| n as u8)
}

pub fn parse_list(html: &str) -> GuideList {
    // "31-60 of 5,616": the last number, whatever the language.
    let total = between(html, "workshopBrowsePagingInfo\">", "<")
        .map(crate::util::html_unescape)
        .and_then(|t| {
            let last = t.split(|c: char| !(c.is_ascii_digit() || matches!(c, ',' | '.' | '\u{a0}'))).rfind(|w| w.contains(|c: char| c.is_ascii_digit()))?.to_string();
            last.chars().filter(char::is_ascii_digit).collect::<String>().parse().ok()
        })
        .unwrap_or(0);
    let list = html
        .split("class=\"workshopItemCollectionContainer\"")
        .skip(1)
        .filter_map(|b| {
            Some(Guide {
                id: between(b, "data-publishedfileid=\"", "\"")?.parse().ok()?,
                title: between(b, "class=\"workshopItemTitle\">", "</div>").map(text)?,
                desc: between(b, "class=\"workshopItemShortDesc\">", "</div>").map(text).unwrap_or_default(),
                preview: b.split_once("workshopItemPreviewImage").and_then(|x| between(x.1, "src=\"", "\"")).map(crate::util::html_unescape).unwrap_or_default(),
                author: between(b, "class=\"workshopItemAuthorName\">", "</span>").map(text).unwrap_or_default(),
                stars: b.split_once("class=\"fileRating\"").and_then(|x| between(x.1, "src=\"", "\"")).and_then(star_count),
            })
        })
        .collect();
    // The checkboxes of the filter; other groups below it repeat some names.
    let mut tags: Vec<(String, String)> = Vec::new();
    for l in html.split("name=\"requiredtags[]\"").skip(1) {
        let Some(value) = between(l, "value=\"", "\"").map(crate::util::html_unescape) else { continue };
        let name = between(l, ">", "<").map(text).unwrap_or_default();
        if !name.is_empty() && !tags.iter().any(|t| t.0 == value) {
            tags.push((value, name));
        }
    }
    GuideList { total, list, tags }
}

pub async fn load_list(client: &SteamClient, appid: u32, q: &Query) -> Result<GuideList, String> {
    let web = crate::webapi::web_session(client).await?;
    let mut url = format!("https://steamcommunity.com/app/{appid}/guides/?browsefilter={}&p={}&numperpage={PER_PAGE}&l={}", q.order, q.page + 1, crate::lang::steam());
    if !q.text.is_empty() {
        url.push_str(&format!("&searchText={}", crate::util::urlencode(&q.text)));
    }
    if !q.tag.is_empty() {
        url.push_str(&format!("&requiredtags%5B%5D={}", crate::util::urlencode(&q.tag)));
    }
    let html = web.get_text(&url).await.map_err(|e| format!("{e:#}"))?;
    Ok(parse_list(&html))
}

/// A person who wrote the guide.
#[derive(Clone, Debug, Default)]
pub struct Creator {
    pub id: u64,
    pub name: String,
    pub avatar: String,
    pub status: String,
}

/// Whole guide: header, sections (heading + text with images), the right column of the page.
#[derive(Clone, Debug, Default)]
pub struct GuideView {
    pub id: u64,
    /// Whose guide it is (the owner of the comment thread).
    pub owner: u64,
    pub title: String,
    pub by: String,
    pub preview: String,
    pub stars: Option<u8>,
    /// "98 ratings".
    pub ratings: String,
    pub intro: Vec<Item>,
    pub sections: Vec<(String, Vec<Item>)>,
    pub creators: Vec<Creator>,
    /// "Category: Co-op, Characters"; "Posted: 13 Jul 2018"; "2,196: unique visitors".
    pub tags: Vec<(String, String)>,
    pub dates: Vec<(String, String)>,
    pub numbers: Vec<(String, String)>,
}

/// Parse a guide page (sharedfiles/filedetails).
pub fn parse_guide(html: &str, id: u64) -> GuideView {
    let html = &crate::util::without_scripts(html);
    let one = |start: &str| between(html, start, "</div>").map(text).unwrap_or_default();
    let list = |start: &'static str, end: &'static str| -> Vec<String> { html.split(start).skip(1).filter_map(|x| x.split(end).next()).map(text).collect() };
    let sections = html
        .split("class=\"subSection detailBox\"")
        .skip(1)
        .filter_map(|s| {
            let name = between(s, "class=\"subSectionTitle\">", "</div>").map(text)?;
            let desc = s.split_once("class=\"subSectionDesc\">").map_or("", |x| x.1);
            // The last section is followed by the comments.
            let desc = desc.split("class=\"commentthread_area\"").next().unwrap_or(desc);
            Some((name, crate::richtext::parse(desc.rsplit_once('<').map_or(desc, |x| x.0))))
        })
        .collect();
    let creators = html
        .split("class=\"friendBlock ")
        .skip(1)
        .filter_map(|b| {
            let account: u64 = between(b, "data-miniprofile=\"", "\"")?.parse().ok()?;
            Some(Creator {
                id: account.checked_add(crate::social::STEAMID64_BASE)?,
                name: between(b, "class=\"friendBlockContent\">", "<br").map(text)?,
                avatar: b.split_once("playerAvatar").and_then(|x| between(x.1, "<img src=\"", "\"")).unwrap_or("").to_string(),
                status: between(b, "class=\"friendSmallText\">", "</span>").map(text).unwrap_or_default(),
            })
        })
        .collect();
    let tags = html
        .split("class=\"workshopTags\">")
        .skip(1)
        .filter_map(|t| {
            let t = t.split("</div>").next()?;
            let (k, v) = t.split_once("</span>")?;
            Some((text(k).trim_end_matches([':', ' ']).to_string(), text(v)))
        })
        .filter(|t| !t.1.is_empty())
        .collect();
    let numbers = between(html, "class=\"stats_table\"", "</table>")
        .map(|t| {
            t.split("<tr>")
                .skip(1)
                .filter_map(|r| {
                    let mut c = r.split("<td>").skip(1).map(|c| text(c.split("</td>").next().unwrap_or("")));
                    Some((c.next()?, c.next()?))
                })
                .collect()
        })
        .unwrap_or_default();
    let owner = html
        .split_once("id=\"commentthread_PublishedFile_Public_")
        .and_then(|x| x.1.split('_').next()?.parse().ok())
        .unwrap_or(0);
    GuideView {
        id,
        owner,
        title: one("class=\"workshopItemTitle\">"),
        by: one("class=\"guideAuthors\">"),
        preview: html.split_once("class=\"guidePreviewImage\"").and_then(|x| between(x.1, "src=\"", "\"")).map(crate::util::html_unescape).unwrap_or_default(),
        stars: between(html, "class=\"fileRatingDetails\">", "</div>").and_then(star_count),
        ratings: one("class=\"numRatings\">"),
        intro: html.split_once("class=\"guideTopDescription\"").and_then(|x| between(x.1, ">", "</div>")).map(crate::richtext::parse).unwrap_or_default(),
        sections,
        creators,
        tags,
        dates: list("class=\"detailsStatLeft\">", "</div>").into_iter().zip(list("class=\"detailsStatRight\">", "</div>")).collect(),
        numbers,
    }
}

pub async fn load_guide(client: &SteamClient, id: u64) -> Result<GuideView, String> {
    let web = crate::webapi::web_session(client).await?;
    let html = web
        .get_text(&format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}&l={lang}", lang = crate::lang::steam()))
        .await
        .map_err(|e| format!("{e:#}"))?;
    let g = parse_guide(&html, id);
    if g.sections.is_empty() && g.intro.is_empty() {
        return Err(tr!("Не удалось прочитать руководство - откройте его в браузере.", "Could not read the guide - open it in the browser.").into());
    }
    Ok(g)
}

#[derive(Default)]
pub struct GuidesUi {
    pub query: Query,
    /// The text in the search field (asked for on Enter).
    text: String,
    asked: Option<(u32, Query)>,
    /// Section to scroll to.
    jump: Option<usize>,
    comments: CommentsUi,
}

/// Five stars: `n` of them golden.
fn stars(ui: &mut egui::Ui, n: u8) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(68.0, 14.0), egui::Sense::hover());
    crate::workshopui::stars(ui.painter(), r.left_center() + egui::vec2(6.0, 0.0), n as f32 / 5.0);
}

fn card(ui: &mut egui::Ui, g: &Guide) -> bool {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 108.0), egui::Sense::click());
    if !ui.is_rect_visible(r) {
        return false;
    }
    ui.painter().rect_filled(r, 2.0, if resp.hovered() { theme::BUTTON() } else { theme::CARD() });
    let pic = egui::Rect::from_min_size(r.min + egui::vec2(9.0, 9.0), egui::vec2(90.0, 90.0));
    ui.painter().rect_filled(pic, 2.0, theme::TRACK);
    if !g.preview.is_empty() {
        egui::Image::new(g.preview.as_str()).rounding(2.0).paint_quiet(ui, pic);
    }
    let inner = egui::Rect::from_min_max(egui::pos2(pic.right() + 12.0, r.top() + 9.0), r.max - egui::vec2(12.0, 8.0));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
    ui.set_clip_rect(inner.intersect(ui.clip_rect()));
    ui.spacing_mut().item_spacing.y = 3.0;
    let mut t = crate::richtext::fix(&ui, &g.title);
    // Some titles consist of invisible characters only.
    if t.trim().is_empty() {
        t = tr!("(без названия)", "(untitled)").into();
    }
    ui.add(egui::Label::new(egui::RichText::new(t).font(theme::semibold(15.0)).color(Color32::WHITE)).truncate().selectable(false));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        if let Some(n) = g.stars {
            stars(ui, n);
        }
        let by = crate::richtext::fix(ui, &g.author);
        ui.add(egui::Label::new(egui::RichText::new(trf!("от {by}", "by {by}")).size(12.0).color(theme::LINK)).truncate().selectable(false));
    });
    let mut job = egui::text::LayoutJob::simple(crate::richtext::fix(&ui, &g.desc), egui::FontId::proportional(12.5), theme::WEAK, inner.width());
    job.wrap.max_rows = 3;
    ui.add(egui::Label::new(job).selectable(false));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn small(ui: &mut egui::Ui, t: &str) {
    ui.label(egui::RichText::new(t).size(11.5).color(theme::WEAK));
}

impl GuidesUi {
    /// The list of guides, or the open guide. `cmds` - what to ask the network for.
    pub fn show(&mut self, ui: &mut egui::Ui, appid: u32, net: &NetState, cmds: &mut Vec<Cmd>) {
        if let Some(g) = &net.comm_guide {
            self.guide(ui, g, net, cmds);
            return;
        }
        let want = (appid, self.query.clone());
        if self.asked.as_ref() != Some(&want) && net.account.is_some() {
            self.asked = Some(want);
            cmds.push(Cmd::CommGuides { appid, query: self.query.clone() });
        }
        let r = match &net.comm_guides {
            Some((a, q, r)) if *a == appid && *q == self.query => Some(r),
            _ => None,
        };
        // Categories stay while the next page loads.
        let tags = match &net.comm_guides {
            Some((a, _, Ok(l))) if *a == appid => l.tags.clone(),
            _ => Vec::new(),
        };
        ui.horizontal_wrapped(|ui| {
            let e = theme::search_field(ui, &mut self.text, tr!("Поиск руководств", "Search guides"), 240.0);
            if e.lost_focus() && self.text.trim() != self.query.text {
                self.query.text = self.text.trim().to_string();
                self.query.page = 0;
            }
            let before = (self.query.order, self.query.tag.clone());
            egui::ComboBox::from_id_salt("guide_order").selected_text(orders().iter().find(|o| o.0 == self.query.order).map_or("", |o| o.1)).show_ui(ui, |ui| {
                for (k, n) in orders() {
                    ui.selectable_value(&mut self.query.order, k, n);
                }
            });
            if !tags.is_empty() || !self.query.tag.is_empty() {
                let all = tr!("Все категории", "All categories");
                let name = tags.iter().find(|t| t.0 == self.query.tag).map_or(if self.query.tag.is_empty() { all } else { self.query.tag.as_str() }, |t| t.1.as_str()).to_string();
                egui::ComboBox::from_id_salt("guide_tag").selected_text(name).width(180.0).show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.query.tag, String::new(), all);
                    for (v, n) in &tags {
                        ui.selectable_value(&mut self.query.tag, v.clone(), n);
                    }
                });
            }
            if before != (self.query.order, self.query.tag.clone()) {
                self.query.page = 0;
            }
            if let Some(Ok(l)) = r {
                ui.label(egui::RichText::new(trf!("Найдено: {}", "Found: {}", crate::store::group_digits(l.total.max(l.list.len() as u32).into()))).size(12.0).color(theme::WEAK));
            }
        });
        if let Some(m) = &net.comm_msg {
            ui.weak(m);
        }
        ui.add_space(6.0);
        let l = match r {
            None => {
                crate::spin::spinner(ui);
                return;
            }
            Some(Err(e)) => {
                ui.label(trf!("Не удалось загрузить: {e}", "Could not load: {e}"));
                return;
            }
            Some(Ok(l)) => l,
        };
        if l.list.is_empty() {
            theme::empty(ui, theme::icon_note, tr!("Руководств не найдено", "No guides found"), tr!("Другие слова или другая категория.", "Try other words or another category."));
            return;
        }
        egui::ScrollArea::vertical().id_salt(("guides", appid, self.query.page)).auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 1000.0, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                for g in &l.list {
                    if card(ui, g) {
                        self.jump = None;
                        cmds.push(Cmd::CommGuide(g.id));
                    }
                }
                ui.add_space(4.0);
                if let Some(n) = theme::pager(ui, egui::Align::Center, self.query.page, l.total.div_ceil(PER_PAGE)) {
                    self.query.page = n;
                }
                ui.add_space(12.0);
            });
        });
    }

    fn guide(&mut self, ui: &mut egui::Ui, g: &Result<std::sync::Arc<GuideView>, String>, net: &NetState, cmds: &mut Vec<Cmd>) {
        ui.horizontal(|ui| {
            if theme::text_link(ui, tr!("< К руководствам", "< Back to guides")).clicked() {
                cmds.push(Cmd::CommGuideClose);
            }
            if let Ok(g) = g {
                ui.add_space(10.0);
                if theme::text_link(ui, tr!("На сайте", "On the website")).clicked() {
                    crate::util::open_url(ui.ctx(), format!("https://steamcommunity.com/sharedfiles/filedetails/?id={}", g.id));
                }
            }
        });
        ui.add_space(6.0);
        let g = match g {
            Err(e) => {
                theme::empty(ui, theme::icon_note, tr!("Руководство не открылось", "The guide did not open"), e);
                return;
            }
            Ok(g) => g.clone(),
        };
        egui::ScrollArea::vertical().id_salt(("guide", g.id)).auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 1060.0, |ui| {
                guide_head(ui, &g);
                ui.add_space(12.0);
                if ui.available_width() < 720.0 {
                    self.index(ui, &g);
                    self.body(ui, &g, net, cmds);
                    ui.add_space(12.0);
                    side(ui, &g);
                } else {
                    let right = 250.0;
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 20.0;
                        let w = ui.available_width() - right - 20.0;
                        ui.vertical(|ui| {
                            ui.set_width(w);
                            self.body(ui, &g, net, cmds);
                        });
                        ui.vertical(|ui| {
                            ui.set_width(right);
                            self.index(ui, &g);
                            side(ui, &g);
                        });
                    });
                }
                ui.add_space(20.0);
            });
        });
    }

    fn body(&mut self, ui: &mut egui::Ui, g: &GuideView, net: &NetState, cmds: &mut Vec<Cmd>) {
        for (i, (name, items)) in g.sections.iter().enumerate() {
            if self.jump == Some(i) {
                self.jump = None;
                ui.scroll_to_cursor(Some(egui::Align::Min));
            }
            theme::block(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, name)).font(theme::semibold(18.0)).color(theme::LIGHT_BLUE)).wrap());
                ui.add_space(6.0);
                crate::richtext::show(ui, items);
            });
            ui.add_space(10.0);
        }
        if g.owner != 0 {
            ui.label(egui::RichText::new(tr!("Комментарии", "Comments")).font(theme::semibold(16.0)).color(Color32::WHITE));
            ui.add_space(4.0);
            crate::comments::show(ui, Key::file(g.owner, g.id), true, &mut self.comments, net, cmds);
        }
    }

    /// The contents; a click scrolls to the section.
    fn index(&mut self, ui: &mut egui::Ui, g: &GuideView) {
        if g.sections.len() > 1 {
            theme::block(ui, |ui| {
                ui.set_width(ui.available_width());
                small(ui, tr!("СОДЕРЖАНИЕ", "GUIDE INDEX"));
                ui.add_space(4.0);
                for (i, (name, _)) in g.sections.iter().enumerate() {
                    let t = crate::richtext::fix(ui, name);
                    let r = ui.add(egui::Label::new(egui::RichText::new(t).size(13.0).color(theme::TEXT2)).truncate().selectable(false).sense(egui::Sense::click()));
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.jump = Some(i);
                        ui.ctx().request_repaint();
                    }
                }
            });
            ui.add_space(10.0);
        }
    }
}

/// The right column: the authors, categories, dates and numbers.
fn side(ui: &mut egui::Ui, g: &GuideView) {
    if !g.creators.is_empty() {
        theme::block(ui, |ui| {
            ui.set_width(ui.available_width());
            small(ui, tr!("АВТОР", "CREATED BY"));
            ui.add_space(4.0);
            for c in &g.creators {
                creator_row(ui, c.id, &c.name, &c.avatar, &c.status);
            }
        });
        ui.add_space(10.0);
    }
    theme::block(ui, |ui| {
        ui.set_width(ui.available_width());
        for (k, v) in g.tags.iter().chain(&g.dates) {
            small(ui, k);
            ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, v)).size(12.5).color(theme::TEXT)).wrap());
            ui.add_space(4.0);
        }
        for (n, what) in &g.numbers {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(n).font(theme::semibold(12.5)).color(theme::TEXT));
                small(ui, what);
            });
        }
    });
}

/// The avatar, the name and the status of an author; a click opens the profile.
pub fn creator_row(ui: &mut egui::Ui, id: u64, name: &str, avatar: &str, status: &str) {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 2.0, Color32::from_white_alpha(14));
    }
    let a = egui::Rect::from_min_size(r.min + egui::vec2(2.0, 3.0), egui::vec2(34.0, 34.0));
    ui.painter().rect_filled(a, 2.0, theme::CARD());
    if !avatar.is_empty() {
        egui::Image::new(avatar).rounding(2.0).paint_quiet(ui, a);
    }
    let p = ui.painter_at(r);
    let y = if status.is_empty() { 0.0 } else { 8.0 };
    p.text(egui::pos2(a.right() + 9.0, r.center().y - y), egui::Align2::LEFT_CENTER, crate::richtext::fix(ui, name), egui::FontId::proportional(13.5), theme::LINK);
    if !status.is_empty() {
        p.text(egui::pos2(a.right() + 9.0, r.center().y + y), egui::Align2::LEFT_CENTER, crate::richtext::fix(ui, status), egui::FontId::proportional(11.0), theme::WEAK);
    }
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        crate::route::open(format!("https://steamcommunity.com/profiles/{id}"));
    }
}

fn guide_head(ui: &mut egui::Ui, g: &GuideView) {
    theme::block(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            if !g.preview.is_empty() {
                let (r, _) = ui.allocate_exact_size(egui::vec2(116.0, 116.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 2.0, theme::TRACK);
                egui::Image::new(g.preview.as_str()).rounding(2.0).paint_quiet(ui, r);
            }
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, &g.title)).font(theme::semibold(21.0)).color(Color32::WHITE)).wrap());
                ui.label(egui::RichText::new(crate::richtext::fix(ui, &g.by)).size(13.0).color(theme::LINK));
                ui.horizontal(|ui| {
                    if let Some(n) = g.stars {
                        stars(ui, n);
                    }
                    small(ui, &g.ratings);
                });
                ui.add_space(4.0);
                crate::richtext::show(ui, &g.intro);
                ui.horizontal_wrapped(|ui| {
                    let vote = |up| Cmd::WsVote { id: g.id, up };
                    if crate::exp::button(ui, tr!("Нравится", "Like")).clicked() {
                        crate::storewin::ask(crate::storewin::UiReq::Net(vote(true)));
                    }
                    if crate::exp::button(ui, tr!("Не нравится", "Dislike")).clicked() {
                        crate::storewin::ask(crate::storewin::UiReq::Net(vote(false)));
                    }
                    if crate::exp::button(ui, tr!("Наградить...", "Award...")).clicked() {
                        crate::storewin::ask(crate::storewin::UiReq::Award(2, g.id.to_string(), trf!("руководство «{}»", "guide \"{}\"", g.title)));
                    }
                });
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_page() {
        let html = r#"<div class="workshopBrowsePagingInfo">31–60 из 5,616</div>
            <input type="checkbox" name="requiredtags[]" id="1" value="Co-op" class="inputTagsFilter" /> Кооператив </label>
            <input type="checkbox" name="requiredtags[]" id="2" value="Co-op" class="inputTagsFilter" /> Co-op </label>
            <div class="workshopItemCollectionContainer"><a data-publishedfileid="77"><img class="workshopItemPreviewImage" src="https://i/a?x=1&amp;y=2"></a>
            <img class="fileRating" src="https://c/4-star.png?v=2" /><div class="workshopItemTitle"> A &amp; B </div>
            <div class="workshopItemAuthorLine">by <span class="workshopItemAuthorName">Me</span></div><div class="workshopItemShortDesc">Text</div></div>
            <div class="workshopItemCollectionContainer"><a data-publishedfileid="78"></a><img class="fileRating" src="https://c/not-yet.png?v=2" /><div class="workshopItemTitle">C</div></div>"#;
        let l = parse_list(html);
        assert_eq!(l.total, 5616);
        assert_eq!(l.tags, vec![("Co-op".to_string(), "Кооператив".to_string())]);
        assert_eq!(l.list.len(), 2);
        let g = &l.list[0];
        assert_eq!((g.id, g.title.as_str(), g.author.as_str(), g.stars, g.preview.as_str()), (77, "A & B", "Me", Some(4), "https://i/a?x=1&y=2"));
        assert_eq!(l.list[1].stars, None);
        assert!(parse_list("<html>").list.is_empty());
    }

    /// Live test (read only): the list with a category and the first guide of it.
    #[test]
    #[ignore]
    fn guides_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = SteamClient::new().unwrap();
            c.restore_session().await.unwrap();
            let q = Query { order: "toprated", tag: "Co-op".into(), page: 1, ..Default::default() };
            let l = load_list(&c, 550, &q).await.unwrap();
            println!("guides {}, on the page {}, categories {}", l.total, l.list.len(), l.tags.len());
            assert!(l.total > 100 && l.list.len() == PER_PAGE as usize && l.tags.len() > 5);
            let s = load_list(&c, 550, &Query { text: "achievement".into(), ..Default::default() }).await.unwrap();
            println!("search: {}", s.total);
            let g = load_guide(&c, l.list[0].id).await.unwrap();
            println!("sections {}, stars {:?}, {}, authors {}, tags {}, dates {}, numbers {}, owner {}", g.sections.len(), g.stars, g.ratings, g.creators.len(), g.tags.len(), g.dates.len(), g.numbers.len(), g.owner != 0);
            assert!(!g.title.is_empty() && !g.creators.is_empty() && g.owner != 0 && g.numbers.len() >= 2);
        });
    }
}
