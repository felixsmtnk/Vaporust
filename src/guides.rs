//! Guides of a game: the list with search, order and categories, and a guide in full - header,
//! contents, sections, author, numbers, comments. Both are read from the community pages.

use crate::comments::{CommentsUi, Key};
use crate::net::{Cmd, NetState};
use crate::richtext::Item;
use crate::pagekit;
use crate::theme::{self, QuietImage};
use crate::util::between;
use steam::steam_client::SteamClient;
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    /// Empty - the home page with the categories.
    pub order: &'static str,
    pub tags: Vec<String>,
    pub page: u32,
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
    /// Popular categories of the home page.
    pub cats: Vec<Cat>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cat {
    pub tag: String,
    pub name: String,
    /// "2633 Guides".
    pub count: String,
    pub icon: String,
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
    let cats = html
        .split("class=\"guide_home_category_selection\"")
        .skip(1)
        .filter_map(|b| {
            let href = crate::util::html_unescape(between(b, "href=\"", "\"")?);
            let q = url::Url::parse(&href).ok()?;
            Some(Cat {
                tag: q.query_pairs().find(|p| p.0 == "requiredtags[]")?.1.into_owned(),
                name: between(b, "guide_home_category_name\">", "</div>").map(text)?,
                count: between(b, "guide_home_category_count\">", "</div>").map(text).unwrap_or_default(),
                icon: between(b, "guide_category_icon\" src=\"", "\"").unwrap_or("").to_string(),
            })
        })
        .collect();
    GuideList { total, list, tags, cats }
}

pub async fn load_list(client: &SteamClient, appid: u32, q: &Query) -> Result<GuideList, String> {
    let web = crate::webapi::web_session(client).await?;
    let mut url = format!("https://steamcommunity.com/app/{appid}/guides/?l={}", crate::lang::steam());
    if !q.order.is_empty() {
        url.push_str(&format!("&browsefilter={}&p={}&numperpage={PER_PAGE}", q.order, q.page + 1));
    }
    if !q.text.is_empty() {
        url.push_str(&format!("&searchText={}", crate::util::urlencode(&q.text)));
    }
    for t in &q.tags {
        url.push_str(&format!("&requiredtags%5B%5D={}", crate::util::urlencode(t)));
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
    /// Section to scroll to, and the one on the screen.
    jump: Option<usize>,
    here: usize,
    /// Categories of the filter: they stay while a list loads.
    tags: (u32, Vec<(String, String)>),
    closed: bool,
    all_cats: bool,
    comments: CommentsUi,
}

/// Five stars: `n` of them golden.
fn stars(ui: &mut egui::Ui, n: u8) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(68.0, 14.0), egui::Sense::hover());
    crate::workshopui::stars(ui.painter(), r.left_center() + egui::vec2(6.0, 0.0), n as f32 / 5.0);
}

/// A guide in the list: picture, title, stars at the right, author, the beginning of its text.
fn card(ui: &mut egui::Ui, g: &Guide) -> bool {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 82.0), egui::Sense::click());
    if !ui.is_rect_visible(r) {
        return false;
    }
    let k = if resp.hovered() { -0.6 } else { 0.0 };
    theme::vgradient_rect(ui.painter(), r, pagekit::slate_color(k), pagekit::slate_color(1.0 + k));
    let pic = egui::Rect::from_min_size(r.min + egui::vec2(8.0, 8.0), egui::vec2(66.0, 66.0));
    ui.painter().rect_filled(pic, 0.0, theme::TRACK);
    if !g.preview.is_empty() {
        egui::Image::new(g.preview.as_str()).paint_quiet(ui, pic);
    }
    let x = pic.right() + 10.0;
    let mut end = r.right() - 10.0;
    crate::workshopui::stars(ui.painter(), egui::pos2(end - 58.0, r.top() + 16.0), g.stars.unwrap_or(0) as f32 / 5.0);
    end -= 74.0;
    // Some titles consist of invisible characters only.
    let mut t = crate::richtext::fix(ui, &g.title);
    if t.trim().is_empty() {
        t = tr!("(без названия)", "(untitled)").into();
    }
    let p = |ui: &egui::Ui, y: f32, t: &str, f: egui::FontId, c: Color32, w: f32| {
        let g = theme::fit_line(ui, t, f, c, w);
        ui.painter().galley(egui::pos2(x, y), g, c);
    };
    p(ui, r.top() + 7.0, &t, theme::semibold(14.5), Color32::WHITE, end - x);
    p(ui, r.top() + 27.0, &trf!("от {}", "by {}", g.author), egui::FontId::proportional(12.0), theme::LINK, end - x);
    let mut job = egui::text::LayoutJob::simple(crate::richtext::fix(ui, &g.desc), egui::FontId::proportional(12.0), theme::TEXT2, r.right() - x - 12.0);
    job.wrap.max_rows = 2;
    let d = ui.fonts(|f| f.layout_job(job));
    ui.painter().galley(egui::pos2(x, r.top() + 44.0), d, theme::TEXT2);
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
        if let Some((a, _, Ok(l))) = &net.comm_guides {
            if *a == appid && !l.tags.is_empty() {
                self.tags = (appid, l.tags.clone());
            }
        }
        if self.tags.0 != appid {
            self.tags = (appid, Vec::new());
        }
        let before = self.query.clone();
        egui::ScrollArea::vertical().id_salt(("guides", appid, self.query.page)).auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 1160.0, |ui| {
                pagekit::dark(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(tr!("Создать свое...", "Create your own...")).on_hover_text(tr!("Редактор руководств есть только на сайте Steam", "The guide editor is only on the Steam website")).clicked() {
                                crate::util::open_url(ui.ctx(), format!("https://steamcommunity.com/sharedfiles/editguide/?appid={appid}"));
                            }
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.add(egui::Label::new(egui::RichText::new(tr!("Руководства, написанные игроками. Напишите свое и поделитесь советами с сообществом.", "Browse and rate player created guides for this game. Or create your own and share your tips with the community.")).size(13.0).color(theme::TEXT)).truncate());
                            });
                        });
                    });
                });
                ui.add_space(10.0);
                let all = ui.available_width();
                if all > 700.0 {
                    let side = 240.0;
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        ui.vertical(|ui| {
                            ui.set_width(all - side - 14.0);
                            ui.spacing_mut().item_spacing.x = 8.0;
                            self.list(ui, r, net, cmds);
                        });
                        ui.vertical(|ui| {
                            ui.set_width(side);
                            ui.spacing_mut().item_spacing.x = 8.0;
                            self.choose(ui, net.my_id);
                        });
                    });
                } else {
                    self.choose(ui, net.my_id);
                    ui.add_space(8.0);
                    self.list(ui, r, net, cmds);
                }
                ui.add_space(16.0);
            });
        });
        if (&before.text, before.order, &before.tags) != (&self.query.text, self.query.order, &self.query.tags) {
            self.query.page = 0;
        }
    }

    fn list(&mut self, ui: &mut egui::Ui, r: Option<&Result<std::sync::Arc<GuideList>, String>>, net: &NetState, cmds: &mut Vec<Cmd>) {
        if let Some(m) = &net.comm_msg {
            ui.weak(m);
        }
        // The chosen tags as green plates: a click takes one away.
        if !self.query.tags.is_empty() || !self.query.text.is_empty() {
            let mut off = None;
            ui.horizontal_wrapped(|ui| {
                for t in &self.query.tags {
                    let name = self.tags.1.iter().find(|x| x.0 == *t).map_or(t.as_str(), |x| x.1.as_str());
                    if ui.add(egui::Button::new(egui::RichText::new(format!("{name}  x")).size(12.0).color(Color32::WHITE)).fill(Color32::from_rgb(74, 107, 28))).clicked() {
                        off = Some(t.clone());
                    }
                }
                if !self.query.text.is_empty() && ui.add(egui::Button::new(egui::RichText::new(format!("\"{}\"  x", self.query.text)).size(12.0).color(Color32::WHITE)).fill(Color32::from_rgb(74, 107, 28))).clicked() {
                    self.query.text.clear();
                    self.text.clear();
                }
            });
            if let Some(o) = off {
                self.query.tags.retain(|t| *t != o);
            }
            ui.add_space(6.0);
        }
        let l = match r {
            None => {
                crate::spin::spinner(ui);
                return;
            }
            Some(Err(e)) => return theme::empty(ui, theme::icon_note, tr!("Не удалось загрузить", "Could not load"), e),
            Some(Ok(l)) => l,
        };
        if !l.cats.is_empty() && self.query.page == 0 {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(trf!("Популярные категории ({})", "Popular Categories ({})", l.cats.len())).size(15.0).color(Color32::WHITE));
                if l.cats.len() > 6 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::text_link(ui, if self.all_cats { tr!("Свернуть", "Show less") } else { tr!("Показать все", "View all") }).clicked() {
                            self.all_cats = !self.all_cats;
                        }
                    });
                }
            });
            ui.add_space(4.0);
            let gap = 6.0;
            let cols = ((ui.available_width() + gap) / (190.0 + gap)).floor().clamp(1.0, 4.0) as usize;
            let w = (ui.available_width() + gap) / cols as f32 - gap;
            for row in l.cats[..if self.all_cats { l.cats.len() } else { l.cats.len().min(2 * cols) }].chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for c in row {
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 46.0), egui::Sense::click());
                        let k = if resp.hovered() { 1.0 } else { 0.8 };
                        theme::vgradient_rect(ui.painter(), r, Color32::from_rgb(46, 106, 146).gamma_multiply(k), Color32::from_rgb(32, 74, 106).gamma_multiply(k));
                        let pic = egui::Rect::from_min_size(r.min + egui::vec2(5.0, 5.0), egui::vec2(36.0, 36.0));
                        if !c.icon.is_empty() {
                            egui::Image::new(c.icon.as_str()).paint_quiet(ui, pic);
                        }
                        let g = theme::fit_line(ui, &c.name, theme::semibold(13.0), Color32::WHITE, r.right() - pic.right() - 14.0);
                        ui.painter().galley(egui::pos2(pic.right() + 8.0, r.top() + 5.0), g, Color32::WHITE);
                        ui.painter().text(egui::pos2(pic.right() + 8.0, r.top() + 31.0), egui::Align2::LEFT_CENTER, &c.count, egui::FontId::proportional(11.5), Color32::from_rgb(140, 190, 220));
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            self.query = Query { order: "trend", tags: vec![c.tag.clone()], ..Default::default() };
                        }
                    }
                });
            }
            ui.add_space(12.0);
        }
        ui.horizontal(|ui| {
            let title = if self.query.order.is_empty() { tr!("Популярные руководства", "Popular Steam Guides") } else { orders().iter().find(|o| o.0 == self.query.order).map_or("", |o| o.1) };
            ui.label(egui::RichText::new(title).size(15.0).color(Color32::WHITE));
            if l.total > 0 {
                let first = self.query.page * PER_PAGE;
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| small(ui, &trf!("{}-{} из {}", "Showing {}-{} of {}", first + 1, first + l.list.len() as u32, crate::store::group_digits(l.total.into()))));
            }
        });
        ui.add_space(4.0);
        if l.list.is_empty() {
            theme::empty(ui, theme::icon_note, tr!("Руководств не найдено", "No guides found"), tr!("Другие слова или другая категория.", "Try other words or another category."));
            return;
        }
        ui.spacing_mut().item_spacing.y = 4.0;
        for g in &l.list {
            if card(ui, g) {
                self.jump = None;
                cmds.push(Cmd::CommGuide(g.id));
            }
        }
        ui.add_space(6.0);
        if self.query.order.is_empty() {
            if ui.button(tr!("Показать все руководства", "View all guides")).clicked() {
                self.query.order = "trend";
            }
        } else if let Some(n) = theme::pager(ui, egui::Align::Center, self.query.page, l.total.div_ceil(PER_PAGE)) {
            self.query.page = n;
        }
    }

    /// The right column: search, categories, languages, the order.
    fn choose(&mut self, ui: &mut egui::Ui, me: Option<u64>) {
        let e = theme::search_field(ui, &mut self.text, tr!("Поиск руководств", "Search guides"), ui.available_width());
        if e.lost_focus() && self.text.trim() != self.query.text {
            self.query.text = self.text.trim().to_string();
            if self.query.order.is_empty() {
                self.query.order = "trend";
            }
        }
        ui.add_space(8.0);
        pagekit::dark(ui, |ui| {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), egui::Sense::click());
            ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, tr!("ФИЛЬТР ПО КАТЕГОРИЯМ", "FILTER BY CATEGORY"), egui::FontId::proportional(12.0), if resp.hovered() { Color32::WHITE } else { theme::TEXT2 });
            theme::icon_caret(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.right() - 6.0, r.center().y), egui::vec2(9.0, 9.0)), theme::TEXT2);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.closed = !self.closed;
            }
            if self.closed {
                return;
            }
            ui.add_space(4.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            for (v, n) in self.tags.1.clone() {
                let on = self.query.tags.contains(&v);
                if check_row(ui, on, &n) {
                    self.toggle(v);
                }
            }
            ui.add_space(6.0);
            pagekit::side_title(ui, tr!("Язык", "Languages"));
            let mut lang = self.query.tags.iter().find(|t| languages().iter().any(|l| l.0 == **t)).cloned().unwrap_or_default();
            let was = lang.clone();
            theme::wrap_for(ui, 150.0);
            egui::ComboBox::from_id_salt("guide_lang").width(ui.available_width() - 4.0).selected_text(languages().iter().find(|l| l.0 == lang).map_or(tr!("любой", "any"), |l| l.1)).show_ui(ui, |ui| {
                ui.selectable_value(&mut lang, String::new(), tr!("любой", "any"));
                for (v, n) in languages() {
                    ui.selectable_value(&mut lang, v.to_string(), n);
                }
            });
            if was != lang {
                self.query.tags.retain(|t| *t != was);
                if !lang.is_empty() {
                    self.toggle(lang);
                }
            }
        });
        ui.add_space(8.0);
        pagekit::dark(ui, |ui| {
            pagekit::side_title(ui, tr!("Показать", "Browse by"));
            ui.spacing_mut().item_spacing.y = 1.0;
            let home = self.query.order.is_empty();
            if pagekit::side_row(ui, home, tr!("Главная", "Home"), "").clicked() {
                self.query = Query::default();
                self.text.clear();
            }
            for (o, n) in orders() {
                if pagekit::side_row(ui, self.query.order == o, n, "").clicked() {
                    self.query.order = o;
                }
            }
            ui.add_space(8.0);
            pagekit::side_title(ui, tr!("Ваши руководства", "Your guides"));
            if pagekit::side_row(ui, false, tr!("Написанные вами", "Guides you've made"), "").clicked() {
                crate::storewin::ask(crate::storewin::UiReq::PersonPage(me.unwrap_or(0), Some(crate::person::Tab::Guides)));
            }
        });
    }

    fn toggle(&mut self, v: String) {
        if self.query.tags.contains(&v) {
            self.query.tags.retain(|t| *t != v);
        } else {
            self.query.tags.push(v);
        }
        if self.query.order.is_empty() {
            self.query.order = "trend";
        }
    }

    fn guide(&mut self, ui: &mut egui::Ui, g: &Result<std::sync::Arc<GuideView>, String>, net: &NetState, cmds: &mut Vec<Cmd>) {
        let g = match g {
            Err(e) => {
                theme::centered(ui, 1160.0, |ui| {
                    if pagekit::crumbs(ui, &[tr!("Руководства", "Guides"), ""]).is_some() {
                        cmds.push(Cmd::CommGuideClose);
                    }
                    theme::empty(ui, theme::icon_note, tr!("Руководство не открылось", "The guide did not open"), e);
                });
                return;
            }
            Ok(g) => g.clone(),
        };
        egui::ScrollArea::vertical().id_salt(("guide", g.id)).auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 1160.0, |ui| {
                if pagekit::crumbs(ui, &[tr!("Руководства", "Guides"), &g.title]).is_some() {
                    cmds.push(Cmd::CommGuideClose);
                }
                guide_head(ui, &g);
                ui.add_space(12.0);
                if ui.available_width() < 720.0 {
                    self.index(ui, &g, f32::INFINITY);
                    self.body(ui, &g, net, cmds);
                    ui.add_space(12.0);
                    side(ui, &g);
                } else {
                    let right = 250.0;
                    let top = ui.cursor().top();
                    let x = ui.cursor().left() + ui.available_width() - right;
                    let clip = ui.clip_rect();
                    let mut low = top;
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 20.0;
                        let w = ui.available_width() - right - 20.0;
                        ui.vertical(|ui| {
                            ui.set_width(w);
                            self.body(ui, &g, net, cmds);
                        });
                        ui.vertical(|ui| {
                            ui.set_width(right);
                            side(ui, &g);
                            low = ui.cursor().top();
                        });
                    });
                    // The index goes under the column, then sticks to the top of the window.
                    if g.sections.len() > 1 {
                        let y = low.max(clip.top() + 8.0);
                        let room = clip.bottom() - y - 8.0;
                        if room > 60.0 {
                            let r = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(right, room));
                            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r));
                            self.index(&mut ui, &g, room - 60.0);
                        }
                    }
                }
                ui.add_space(20.0);
            });
        });
    }

    fn body(&mut self, ui: &mut egui::Ui, g: &GuideView, net: &NetState, cmds: &mut Vec<Cmd>) {
        self.here = 0;
        for (i, (name, items)) in g.sections.iter().enumerate() {
            if self.jump == Some(i) {
                self.jump = None;
                ui.scroll_to_cursor(Some(egui::Align::Min));
            }
            if ui.cursor().top() < ui.clip_rect().top() + 90.0 {
                self.here = i;
            }
            ui.add_space(4.0);
            ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, name)).size(20.0).color(theme::LINK)).wrap());
            ui.add_space(6.0);
            crate::richtext::show(ui, items);
            ui.add_space(18.0);
        }
        if g.owner != 0 {
            ui.label(egui::RichText::new(tr!("Комментарии", "Comments")).font(theme::semibold(16.0)).color(Color32::WHITE));
            ui.add_space(4.0);
            crate::comments::show(ui, Key::file(g.owner, g.id), true, &mut self.comments, net, cmds);
        }
    }

    /// The contents: the section on the screen is marked, a click scrolls to one.
    fn index(&mut self, ui: &mut egui::Ui, g: &GuideView, most: f32) {
        if g.sections.len() < 2 {
            return;
        }
        pagekit::dark(ui, |ui| {
            pagekit::side_title(ui, tr!("Содержание", "Guide index"));
            egui::ScrollArea::vertical().id_salt("guide_index").max_height(most).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for (i, (name, _)) in g.sections.iter().enumerate() {
                    if pagekit::side_row(ui, i == self.here, name, "").clicked() {
                        self.jump = Some(i);
                        ui.ctx().request_repaint();
                    }
                }
            });
        });
        ui.add_space(10.0);
    }
}

/// A line with a check box; true - pressed.
pub fn check_row(ui: &mut egui::Ui, on: bool, name: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 21.0), egui::Sense::click());
    let b = egui::Rect::from_min_size(egui::pos2(r.left(), r.center().y - 6.5), egui::vec2(13.0, 13.0));
    ui.painter().rect(b, 1.0, Color32::from_black_alpha(120), egui::Stroke::new(1.0_f32, theme::DIM));
    if on {
        theme::icon_check(ui.painter(), b.shrink(1.5), Color32::WHITE);
    }
    let c = if on || resp.hovered() { Color32::WHITE } else { theme::TEXT2 };
    let g = theme::fit_line(ui, name, egui::FontId::proportional(12.5), c, r.width() - 22.0);
    ui.painter().galley(egui::pos2(r.left() + 20.0, r.center().y - g.size().y / 2.0), g, c);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Languages of the guides: Steam's tag and the own name of the language.
fn languages() -> [(&'static str, &'static str); 28] {
    [
        ("English", "English"), ("Russian", "Русский"), ("Ukrainian", "Українська"), ("Spanish", "Español"), ("latam", "Español (LatAm)"), ("German", "Deutsch"), ("French", "Français"), ("Italian", "Italiano"), ("Polish", "Polski"),
        ("Portuguese", "Português"), ("brazilian", "Português (BR)"), ("Czech", "Čeština"), ("Danish", "Dansk"), ("Dutch", "Nederlands"), ("Finnish", "Suomi"), ("Greek", "Ελληνικά"), ("Hungarian", "Magyar"), ("Norwegian", "Norsk"),
        ("Romanian", "Română"), ("Swedish", "Svenska"), ("Turkish", "Türkçe"), ("Bulgarian", "Български"), ("vietnamese", "Tiếng Việt"), ("Thai", "Thai"), ("Japanese", "日本語"), ("Korean", "한국어"), ("schinese", "简体中文"), ("tchinese", "繁體中文"),
    ]
}

/// The right column: the authors, categories, dates and numbers.
fn side(ui: &mut egui::Ui, g: &GuideView) {
    if !g.creators.is_empty() {
        pagekit::dark(ui, |ui| {
            pagekit::side_title(ui, tr!("Автор", "Created by"));
            for c in &g.creators {
                creator_row(ui, c.id, &c.name, &c.avatar, &c.status);
            }
        });
        ui.add_space(10.0);
    }
    pagekit::dark(ui, |ui| {
        for (k, v) in g.tags.iter().chain(&g.dates) {
            ui.horizontal_wrapped(|ui| {
                small(ui, &format!("{}:", k.trim_end_matches(':')));
                ui.label(egui::RichText::new(crate::richtext::fix(ui, v)).size(12.5).color(theme::TEXT));
            });
            ui.add_space(3.0);
        }
        for (n, what) in &g.numbers {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(n).font(theme::semibold(12.5)).color(theme::TEXT));
                small(ui, what);
            });
        }
    });
    ui.add_space(10.0);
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
    pagekit::slate(ui, |ui| {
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
        let c = parse_list(r#"<a class="guide_home_category_selection" href="https://steamcommunity.com/app/550/guides/?browsefilter=trend&requiredtags[]=Co-op&requiredtags[]=english"><img class="guide_category_icon" src="https://i/x.png"><div class="guide_home_category_name">Co&amp;op</div> <div class="guide_home_category_count">2633 Guides</div></a>"#).cats;
        assert_eq!(c, [Cat { tag: "Co-op".into(), name: "Co&op".into(), count: "2633 Guides".into(), icon: "https://i/x.png".into() }]);
    }

    /// Live test (read only): the list with a category and the first guide of it.
    #[test]
    #[ignore]
    fn guides_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = SteamClient::new();
            c.restore_session().await.unwrap();
            let q = Query { order: "toprated", tags: vec!["Co-op".into()], page: 1, ..Default::default() };
            let l = load_list(&c, 550, &q).await.unwrap();
            println!("guides {}, on the page {}, categories {}", l.total, l.list.len(), l.tags.len());
            assert!(l.total > 100 && l.list.len() == PER_PAGE as usize && l.tags.len() > 5);
            let s = load_list(&c, 550, &Query { text: "achievement".into(), order: "trend", ..Default::default() }).await.unwrap();
            println!("search: {}", s.total);
            let g = load_guide(&c, l.list[0].id).await.unwrap();
            println!("sections {}, stars {:?}, {}, authors {}, tags {}, dates {}, numbers {}, owner {}", g.sections.len(), g.stars, g.ratings, g.creators.len(), g.tags.len(), g.dates.len(), g.numbers.len(), g.owner != 0);
            assert!(!g.title.is_empty() && !g.creators.is_empty() && g.owner != 0 && g.numbers.len() >= 2);
        });
    }
}
