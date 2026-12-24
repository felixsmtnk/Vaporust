//! Steam Support (help.steampowered.com): own support requests and their messages.
//! Steam Support has no API, the requests are read from its pages with the signed-in web session.
//! Adapted from SteamInRust (crates/client/src/support.rs, MIT, see THIRD_PARTY.md).
//! The help wizard (its questions, articles and search) is shown here as well; only its forms - a letter
//! to the support, a refund - stay on the Steam site.

use crate::net::{Cmd, NetState};
use crate::LauncherApp;
use eframe::egui;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ticket {
    pub id: String,
    pub open: bool,
    pub updated: String,
    pub status: String,
    pub title: String,
    pub area: String,
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub from_steam: bool,
    pub header: String,
    pub text: String,
}

fn between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let a = s.find(start)? + start.len();
    let b = s[a..].find(end)? + a;
    Some(&s[a..b])
}

fn clean(s: &str) -> String {
    let t = crate::store::plain_text(s);
    crate::util::html_unescape(&t).split_whitespace().collect::<Vec<_>>().join(" ").replace('\u{FFFD}', "")
}

pub fn parse_tickets(body: &str) -> Vec<Ticket> {
    body.split("class=\"help_request_row")
        .skip(1)
        .filter_map(|row| {
            let url = between(row, "href=\"", "\"")?.to_string();
            if !url.starts_with("https://help.steampowered.com/") {
                return None;
            }
            let id = url.rsplit('/').next().unwrap_or_default().to_string();
            Some(Ticket {
                id,
                open: !row.starts_with(" closed"),
                updated: clean(between(row, "class=\"col date_created\">", "</div>").unwrap_or_default()),
                status: clean(between(row, "class=\"col status\">", "</div>").unwrap_or_default()),
                title: clean(between(row, "class=\"help_request_name ellipsis\">", "</div>").unwrap_or_default()),
                area: clean(between(row, "class=\"help_request_area ellipsis\">", "</div>").unwrap_or_default()),
                url,
            })
        })
        .collect()
}

/// The conversation on a request's page, oldest first.
pub fn parse_messages(body: &str) -> Vec<Message> {
    body.split("help_request_message")
        .skip(1)
        .filter_map(|block| {
            let from_steam = block.starts_with(" from_steam");
            let header = clean(between(block, "class=\"author_bar_text\">", "<div style")?);
            let html = between(block, "class=\"help_request_text\">", "</div>")?;
            let text = html
                .replace("<br />", "<br>")
                .split("<br>")
                .map(|l| crate::util::html_unescape(&crate::store::plain_text(l)).trim().to_string())
                .collect::<Vec<_>>()
                .join("\n");
            Some(Message { from_steam, header, text: text.trim().to_string() })
        })
        .collect()
}

/// Steam answers with its sign-in page when the session is not valid there.
fn signed_out(body: &str) -> bool {
    body.contains("login_form") || body.contains("/login/home") && !body.contains("help_request")
}

pub async fn load_tickets(client: &steam::steam_client::SteamClient) -> Result<Vec<Ticket>, String> {
    let web = crate::webapi::web_session(client).await?;
    let body = web.get_text(&format!("https://help.steampowered.com/{}/wizard/HelpRequests", crate::lang::site())).await.map_err(|e| format!("{e:#}"))?;
    if signed_out(&body) {
        return Err(tr!("Поддержка Steam не приняла вход Vaporust. Откройте обращения в браузере.", "Steam Support did not accept the Vaporust sign-in. Open the requests in the browser.").into());
    }
    Ok(parse_tickets(&body))
}

pub async fn load_messages(client: &steam::steam_client::SteamClient, url: &str) -> Result<Vec<Message>, String> {
    if !url.starts_with("https://help.steampowered.com/") {
        return Err("bad address".into());
    }
    let web = crate::webapi::web_session(client).await?;
    let body = web.get_text(url).await.map_err(|e| format!("{e:#}"))?;
    if signed_out(&body) {
        return Err(tr!("Поддержка Steam не приняла вход Vaporust.", "Steam Support did not accept the Vaporust sign-in.").into());
    }
    Ok(parse_messages(&body))
}

/// The address of the support's first page and of the list of own requests, in the language of the program.
fn home() -> String {
    format!("https://help.steampowered.com/{}/", crate::lang::site())
}

/// A piece of a support page, in the order of the page.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Title(String),
    Section(String),
    /// A row that leads further: the text, the address, a game icon. No address - the step exists only
    /// on the site (forms: a refund, a letter to the support).
    Row(String, Option<String>, Option<String>),
    /// The game the questions are about: its picture and "Playtime: 5 hours".
    Game(String, String, Vec<(String, String)>),
    Text(Vec<crate::richtext::Item>),
    Article(Vec<crate::store::Block>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    /// The way to this page: the names and, except for the last one, addresses.
    pub crumbs: Vec<(String, Option<String>)>,
    pub pieces: Vec<Piece>,
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let at = tag.find(&format!("{name}=")).map(|i| i + name.len() + 1)?;
    let quote = tag[at..].chars().next().filter(|c| *c == '"' || *c == '\'')?;
    tag[at + 1..].split(quote).next()
}

/// A page of Steam's help wizard: titles, rows of choices and the texts between them.
pub fn parse_page(html: &str) -> Page {
    let mut page = Page::default();
    let Some(start) = html.find("wizard_content_wrapper") else { return page };
    let body = &html[start..];
    let body = body.find("id=\"wizard_perf_data\"").map_or(body, |e| &body[..e]);
    let body = body.find('>').map_or("", |i| &body[i + 1..]);
    let body = crate::util::without_scripts(body);
    let mut rest = body.as_str();
    // What belongs to no known part is text.
    let mut loose = String::new();
    fn flush(loose: &mut String, out: &mut Vec<Piece>) {
        let t = crate::richtext::parse(loose);
        loose.clear();
        if !t.is_empty() {
            out.push(Piece::Text(t));
        }
    }
    while let Some(i) = rest.find('<') {
        loose.push_str(&rest[..i]);
        rest = &rest[i..];
        if let Some(c) = rest.strip_prefix("<!--") {
            rest = c.find("-->").map_or("", |e| &c[e + 3..]);
            continue;
        }
        let Some(end) = rest.find('>') else { break };
        let (tag, after) = (&rest[..end + 1], &rest[end + 1..]);
        let class = attr(tag, "class").unwrap_or_default();
        let has = |c: &str| class.split_whitespace().any(|x| x == c);
        let link = tag.starts_with("<a ") || tag.starts_with("<button");
        let div = tag.starts_with("<div");
        if link && has("help_wizard_button") {
            flush(&mut loose, &mut page.pieces);
            let close = if tag.starts_with("<a ") { "</a>" } else { "</button>" };
            let e = after.find(close).unwrap_or(after.len());
            let text = clean(&after[..e]);
            let url = attr(tag, "href").map(crate::util::html_unescape).filter(|u| u.starts_with("https://"));
            let icon = after[..e].find("<img").and_then(|i| attr(&after[i..e], "src")).filter(|u| u.starts_with("https://")).map(crate::util::html_unescape);
            if !text.is_empty() {
                page.pieces.push(Piece::Row(text, url, icon));
            }
            rest = after[e..].strip_prefix(close).unwrap_or("");
        } else if tag.starts_with("<a ") && has("help_header") {
            rest = after.find("</a>").map_or("", |e| &after[e + 4..]);
        } else if tag.starts_with("<form") {
            rest = after.find("</form>").map_or("", |e| &after[e + 7..]);
        } else if tag.starts_with("<textarea") || tag.starts_with("<select") {
            let close = if tag.starts_with("<t") { "</textarea>" } else { "</select>" };
            rest = after.find(close).map_or("", |e| &after[e + close.len()..]);
        } else if div {
            let inner = crate::util::div_inside(after);
            let mut skip = true;
            let hidden = attr(tag, "style").is_some_and(|s| s.replace(' ', "").contains("display:none"));
            if hidden || has("create_help_request_form") || has("help_your_issue_start") || has("feature_banner") || has("help_purchase_detail_box") || has("help_app_header_divider") || tag.contains("help_search_support_form") {
            } else if has("breadcrumbs") {
                page.crumbs = inner
                    .split("breadcrumb_separator")
                    .filter_map(|c| {
                        let url = c.find("<a ").and_then(|i| attr(&c[i..], "href")).map(crate::util::html_unescape);
                        // The rest of the separator itself: "'>&gt;</span>".
                        let c = c.split_once("</span>").filter(|s| s.0.contains("&gt;")).map_or(c, |s| s.1);
                        // And the beginning of the next one.
                        let c = c.rfind('<').filter(|i| !c[*i..].contains('>')).map_or(c, |i| &c[..i]);
                        Some((clean(c), url)).filter(|c| !c.0.is_empty())
                    })
                    .collect();
            } else if has("help_page_title") || has("help_intro_text") {
                flush(&mut loose, &mut page.pieces);
                page.pieces.push(Piece::Title(clean(inner)));
            } else if has("help_section_text") {
                flush(&mut loose, &mut page.pieces);
                page.pieces.push(Piece::Section(clean(inner)));
            } else if has("help_app_header") {
                flush(&mut loose, &mut page.pieces);
                let img = inner.find("<img").and_then(|i| attr(&inner[i..], "src")).map(crate::util::html_unescape).unwrap_or_default();
                let name = inner.find("game_name").and_then(|i| inner[i..].find('>').map(|j| clean(crate::util::div_inside(&inner[i + j + 1..])))).unwrap_or_default();
                let rows = inner
                    .split("help_highlight_text")
                    .skip(1)
                    .filter_map(|r| Some((clean(crate::util::between(r, ">", "</span>")?).trim_end_matches(':').to_string(), clean(crate::util::between(r, "help_lowlight_text\">", "</span>")?))))
                    .collect();
                if !name.is_empty() {
                    page.pieces.push(Piece::Game(name, img, rows));
                }
            } else {
                // An ordinary container: what is inside is read as well.
                skip = false;
                loose.push_str(tag);
            }
            rest = if skip { after[inner.len()..].strip_prefix("</div>").unwrap_or(&after[inner.len()..]) } else { after };
        } else {
            loose.push_str(tag);
            rest = after;
        }
    }
    flush(&mut loose, &mut page.pieces);
    page
}

/// An article ("faqs/view/..."): its text is in Steam's BBCode inside the page's data.
pub fn parse_article(html: &str) -> Option<Page> {
    let v: serde_json::Value = serde_json::from_str(&crate::util::html_unescape(crate::util::between(html, "data-faqstore=\"", "\"")?)).ok()?;
    let f = v["faqs"].as_object()?.values().find(|f| f.is_object())?;
    let title = f["title"].as_str()?.trim().to_string();
    // Marks for jumping inside the article are not text.
    let mut text = f["content"].as_str()?.to_string();
    while let Some(i) = text.find("[section") {
        let Some(e) = text[i..].find(']').map(|e| i + e + 1) else { break };
        text.replace_range(i..e, "");
    }
    let text = text.replace("[/section]", "");
    let blocks = crate::store::description_blocks(&text);
    (!blocks.is_empty()).then(|| Page { crumbs: vec![(title.clone(), None)], pieces: vec![Piece::Title(title), Piece::Article(blocks)] })
}

/// A page of the support by its address, or the answers to a search ("search:words").
pub async fn load_page(client: &steam::steam_client::SteamClient, url: &str) -> Result<Page, String> {
    let web = crate::webapi::web_session(client).await?;
    if let Some(words) = url.strip_prefix("search:") {
        let q = url::form_urlencoded::byte_serialize(words.as_bytes()).collect::<String>();
        let u = format!("{}wizard/AjaxSearchResults/?sessionid={}&wizard_ajax=1&gamepad=0&text={q}&method=Home&l={}", home(), web.sessionid(), crate::lang::steam());
        let (_, body) = web.get_raw(&u, &[("X-Requested-With", "XMLHttpRequest"), ("Referer", &home())]).await.map_err(|e| format!("{e:#}"))?;
        let v: serde_json::Value = serde_json::from_str(&body).map_err(|_| tr!("Поиск по справке не ответил.", "The help search did not answer.").to_string())?;
        return Ok(parse_page(&format!("<div class=\"wizard_content_wrapper\">{}</div>", v["html"].as_str().unwrap_or_default())));
    }
    if !url.starts_with("https://help.steampowered.com/") {
        return Err("bad address".into());
    }
    let body = web.get_text(url).await.map_err(|e| format!("{e:#}"))?;
    let page = if url.contains("/faqs/") { parse_article(&body) } else { Some(parse_page(&body)) };
    page.filter(|p| !p.pieces.is_empty()).ok_or_else(|| tr!("Эта страница есть только на сайте Steam.", "This page exists only on Steam's site.").to_string())
}

#[derive(Default)]
pub struct SupportUi {
    asked: bool,
    /// The opened request.
    open: Option<String>,
    /// The pages passed, the last one is shown; empty - the first page.
    way: Vec<String>,
    search: String,
    searched: String,
    typed_at: f64,
}

/// Addresses the program shows itself: the pages of the help wizard and articles.
pub fn page_address(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://help.steampowered.com/")?;
    // "/en/wizard/..", "/wizard/..": in the language of the program.
    let rest = match rest.split_once('/') {
        Some((l, r)) if l.len() == 2 || l.len() == 5 && l.contains('-') => r,
        _ => rest,
    };
    (rest.is_empty() || rest.starts_with("wizard/") && !rest.contains("Delete") || rest.starts_with("faqs/view/")).then(|| format!("{}{rest}", home()))
}

impl LauncherApp {
    /// Steam Support at one of its pages (None - the first one).
    pub(crate) fn open_support(&mut self, url: Option<&str>) {
        self.support.way.clear();
        self.support.search.clear();
        if let Some(u) = url.and_then(page_address) {
            self.support.way.push(u);
        }
        self.close_extras(crate::View::Support);
        self.view = crate::View::Support;
    }

    pub(crate) fn support_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        use crate::theme;
        let home = home();
        let at = self.support.way.last().cloned().unwrap_or_else(|| home.clone());
        let mine = at.contains("/HelpRequests");
        let mut go: Option<String> = None;
        let mut back = false;
        egui::ScrollArea::vertical().id_salt(("support", &at)).auto_shrink([false, false]).show(ui, |ui| {
            theme::centered(ui, 780.0, |ui| {
                theme::page_head(ui, None, tr!("Поддержка Steam", "Steam Support"), |ui| {
                    if theme::text_link(ui, tr!("Открыть на сайте", "Open on the site")).clicked() {
                        crate::util::open_url(ui.ctx(), at.clone());
                    }
                    if mine && theme::text_link(ui, tr!("Обновить", "Refresh")).clicked() {
                        self.net.locked().support_messages.clear();
                        let _ = self.tx.send(Cmd::SupportTickets);
                        if let Some(u) = &self.support.open {
                            let _ = self.tx.send(Cmd::SupportMessages(u.clone()));
                        }
                    }
                });
                if net.account.is_none() {
                    theme::empty(ui, theme::icon_info, tr!("Нужен вход в аккаунт", "Sign in first"), tr!("Поддержка Steam отвечает только владельцу аккаунта.", "Steam Support answers only the owner of an account."));
                    return;
                }
                let page = net.support_pages.get(&at);
                // The way here: "Home > Games > ...".
                if !self.support.way.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        back = theme::text_link(ui, tr!("< Назад", "< Back")).clicked();
                        ui.add_space(8.0);
                        if let Some(Ok(p)) = page {
                            for (i, (name, url)) in p.crumbs.iter().enumerate() {
                                if i > 0 {
                                    ui.label(egui::RichText::new(">").color(theme::DIM));
                                }
                                match url {
                                    Some(u) => {
                                        if theme::text_link(ui, name).clicked() {
                                            go = Some(u.clone());
                                        }
                                    }
                                    None => {
                                        ui.label(egui::RichText::new(name).color(theme::TEXT2));
                                    }
                                }
                            }
                        }
                    });
                    ui.add_space(8.0);
                } else {
                    let r = theme::search_field(ui, &mut self.support.search, tr!("Поиск по темам, возможностям и играм", "Search issues, features, and games"), ui.available_width());
                    let now = ui.input(|i| i.time);
                    if r.changed() {
                        self.support.typed_at = now;
                    }
                    let words = self.support.search.trim().to_string();
                    if words != self.support.searched {
                        // Asked when the typing stops.
                        if words.chars().count() < 3 || now - self.support.typed_at > 0.6 {
                            self.support.searched = words;
                        } else {
                            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                        }
                    }
                    ui.add_space(8.0);
                }
                if mine {
                    self.support_requests(ui, net);
                    ui.add_space(20.0);
                    return;
                }
                let found = self.support.way.is_empty() && self.support.searched.chars().count() >= 3;
                let key = if found { format!("search:{}", self.support.searched) } else { at.clone() };
                match net.support_pages.get(&key) {
                    None => {
                        if self.net.locked().support_asked.insert(key.clone()) {
                            let _ = self.tx.send(Cmd::SupportPage(key));
                        }
                        crate::spin::spinner(ui);
                    }
                    Some(Err(e)) => {
                        theme::empty(ui, theme::icon_info, tr!("Не удалось показать страницу", "Could not show the page"), e);
                        ui.vertical_centered(|ui| {
                            if ui.button(tr!("Повторить", "Retry")).clicked() {
                                let mut n = self.net.locked();
                                n.support_asked.remove(&key);
                                std::sync::Arc::make_mut(&mut n.support_pages).remove(&key);
                            }
                        });
                    }
                    Some(Ok(p)) if p.pieces.is_empty() => {
                        ui.weak(tr!("Ничего не нашлось.", "Nothing found."));
                    }
                    Some(Ok(p)) => {
                        for piece in &p.pieces {
                            show_piece(ui, piece, &at, &mut go);
                        }
                    }
                }
                ui.add_space(20.0);
            });
        });
        if back {
            self.support.way.pop();
        }
        if let Some(u) = go {
            match page_address(&u) {
                Some(u) if u == home => self.support.way.clear(),
                Some(u) => {
                    // A step back by the names above does not make the way longer.
                    match self.support.way.iter().position(|w| *w == u) {
                        Some(i) => self.support.way.truncate(i + 1),
                        None => self.support.way.push(u),
                    }
                }
                None => crate::route::open(u),
            }
        }
    }

    /// Own letters to the support and the answers.
    fn support_requests(&mut self, ui: &mut egui::Ui, net: &NetState) {
        use crate::theme;
        if !self.support.asked {
            self.support.asked = true;
            let _ = self.tx.send(Cmd::SupportTickets);
        }
        theme::caps_title(ui, tr!("Мои обращения", "My requests"), None);
        let list = match &net.support_tickets {
            None => {
                crate::spin::spinner(ui);
                return;
            }
            Some(Err(e)) => {
                ui.weak(e);
                return;
            }
            Some(Ok(list)) => list,
        };
        if list.is_empty() {
            theme::empty(ui, theme::icon_info, tr!("Обращений нет", "No requests"), tr!("Письма в поддержку Steam и ответы на них появятся здесь.", "Your letters to Steam Support and the answers appear here."));
        }
        for t in list {
            let open = self.support.open.as_deref() == Some(t.url.as_str());
            let (row, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 48.0), egui::Sense::click());
            ui.painter().rect_filled(row, 2.0, if open || resp.hovered() { theme::SELECTED() } else { theme::CARD() });
            let title = crate::richtext::fix(ui, if t.title.is_empty() { &t.id } else { &t.title });
            ui.painter().text(row.left_top() + egui::vec2(14.0, 15.0), egui::Align2::LEFT_CENTER, title, theme::semibold(14.0), egui::Color32::WHITE);
            ui.painter().text(row.left_top() + egui::vec2(14.0, 34.0), egui::Align2::LEFT_CENTER, &t.area, egui::FontId::proportional(12.0), theme::WEAK);
            ui.painter().text(row.right_top() + egui::vec2(-14.0, 15.0), egui::Align2::RIGHT_CENTER, &t.status, egui::FontId::proportional(13.0), if t.open { theme::ONLINE } else { theme::WEAK });
            ui.painter().text(row.right_top() + egui::vec2(-14.0, 34.0), egui::Align2::RIGHT_CENTER, &t.updated, egui::FontId::proportional(12.0), theme::WEAK);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.support.open = (!open).then(|| t.url.clone());
                if !open && !net.support_messages.contains_key(&t.url) {
                    let _ = self.tx.send(Cmd::SupportMessages(t.url.clone()));
                }
            }
            if open {
                theme::block(ui, |ui| {
                    ui.set_width(ui.available_width());
                    match net.support_messages.get(&t.url) {
                        None => {
                            crate::spin::spinner(ui);
                        }
                        Some(Err(e)) => {
                            ui.weak(e);
                        }
                        Some(Ok(msgs)) => {
                            theme::readable(ui);
                            for m in msgs {
                                let who = if m.from_steam { theme::ACCENT() } else { theme::TEXT2 };
                                ui.label(egui::RichText::new(&m.header).color(who).size(12.0));
                                ui.label(&m.text);
                                ui.add_space(8.0);
                            }
                            if ui.button(tr!("Ответить на сайте Steam", "Reply on the Steam website")).clicked() {
                                crate::util::open_url(ui.ctx(), t.url.clone());
                            }
                        }
                    }
                });
            }
            ui.add_space(3.0);
        }
    }
}

fn show_piece(ui: &mut egui::Ui, piece: &Piece, at: &str, go: &mut Option<String>) {
    use crate::theme;
    match piece {
        Piece::Title(t) => {
            ui.add_space(8.0);
            ui.label(egui::RichText::new(crate::richtext::fix(ui, t)).font(theme::semibold(20.0)).color(egui::Color32::WHITE));
            ui.add_space(8.0);
        }
        Piece::Section(t) => {
            ui.add_space(6.0);
            theme::caps_title(ui, t, None);
        }
        Piece::Row(text, url, icon) => {
            let (row, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::click());
            let hot = resp.hovered();
            ui.painter().rect_filled(row, 2.0, if hot { theme::SELECTED() } else { theme::CARD() });
            let mut x = row.left() + 14.0;
            if let Some(i) = icon {
                theme::game_pic(ui, egui::Rect::from_min_size(egui::pos2(x - 4.0, row.center().y - 14.0), egui::vec2(28.0, 28.0)), i, "");
                x += 34.0;
            }
            let color = if hot { egui::Color32::WHITE } else { theme::TEXT };
            let mut job = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, text), egui::FontId::proportional(14.0), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(row.right() - x - 190.0);
            let g = ui.painter().layout_job(job);
            ui.painter().galley(egui::pos2(x, row.center().y - g.size().y / 2.0), g, color);
            let end = egui::Rect::from_center_size(egui::pos2(row.right() - 20.0, row.center().y), egui::vec2(12.0, 12.0));
            if url.is_some() {
                theme::icon_forward(ui.painter(), end, if hot { egui::Color32::WHITE } else { theme::WEAK });
            } else {
                ui.painter().text(egui::pos2(row.right() - 14.0, row.center().y), egui::Align2::RIGHT_CENTER, tr!("на сайте Steam", "on Steam's site"), egui::FontId::proportional(12.0), theme::WEAK);
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                match url {
                    Some(u) => *go = Some(u.clone()),
                    None => crate::util::open_url(ui.ctx(), at),
                }
            }
            ui.add_space(1.0);
        }
        Piece::Game(name, img, rows) => {
            theme::block(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(160.0, 60.0), egui::Sense::hover());
                    theme::game_pic(ui, r, img, name);
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.label(egui::RichText::new(crate::richtext::fix(ui, name)).font(theme::semibold(16.0)).color(egui::Color32::WHITE));
                        for (k, v) in rows {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(format!("{k}:")).size(12.5).color(theme::WEAK));
                                ui.label(egui::RichText::new(v).size(12.5).color(theme::TEXT));
                            });
                        }
                    });
                });
            });
            ui.add_space(4.0);
        }
        Piece::Text(items) => {
            crate::richtext::show(ui, items);
            ui.add_space(8.0);
        }
        Piece::Article(blocks) => crate::richtext::show_blocks(ui, blocks),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_requests_and_messages() {
        let page = r#"<a class="help_request_row closed" href="https://help.steampowered.com/en/wizard/HelpRequest/HT-AAAA-BBBB">
            <div class="help_request_columns"><div class="col date_created">Oct 7</div><div class="col status">Closed</div>
            <div class="col message"><div class="help_request_name ellipsis"> Refund Request </div>
            <div class="help_request_area ellipsis"> Dota 2 </div></div></div></a>
            <a class="help_request_row" href="https://evil.example/x">"#;
        let t = super::parse_tickets(page);
        assert_eq!(t.len(), 1);
        assert_eq!((t[0].id.as_str(), t[0].title.as_str(), t[0].area.as_str(), t[0].open), ("HT-AAAA-BBBB", "Refund Request", "Dota 2", false));
        let page = r#"<div class="help_request_message"> <div class="author_bar_text"> Message from you on Oct 7 <div style="x"></div> <div class="help_request_text"> Please<br>refund </div> </div>
            <div class="help_request_message from_steam"> <div class="author_bar_text"> Steam Support <div style="x"></div> <div class="help_request_text"> <b>Sorry</b> </div> </div>"#;
        let m = super::parse_messages(page);
        assert_eq!(m.len(), 2);
        assert!(!m[0].from_steam && m[1].from_steam);
        assert_eq!(m[0].text, "Please\nrefund");
        assert_eq!(m[1].text, "Sorry");
    }

    #[test]
    fn reads_wizard_pages() {
        use super::Piece;
        let page = r#"<div id="wizard_contents"> <div class="wizard_content_wrapper"> <a class="help_header" href="https://help.steampowered.com/en/">Steam Support</a>
            <div class='breadcrumbs'> <a href='https://help.steampowered.com/en/'>Home</a> <span class='breadcrumb_separator'>&gt;</span> <span class='breadcrumb_current_page'>Dota 2</span> </div>
            <div class="help_app_header"> <img src="https://a.example/x.jpg"> <div class="game_name"> <a href="x"> Dota 2 </a> </div>
            <div><span class="help_highlight_text">Playtime:</span> <span class="help_lowlight_text">5 hours</span></div> </div>
            <div class="help_page_title">What problem?</div>
            <a href="https://help.steampowered.com/en/wizard/HelpWithGameIssue/?appid=570&amp;issueid=106" class="help_wizard_button help_wizard_arrow_right"> <span>It crashes</span> </a>
            <div class="help_issue_details"><div class="feature_title">Families</div> Up to six people.<br>Read more.</div>
            <div style="display: none">hidden</div> <!-- note -->
            <a href="javascript:x();" class="help_wizard_button"><span>Contact Steam Support</span></a>
            <form><textarea>junk</textarea></form> </div> <div id="wizard_perf_data"></div>"#;
        let p = super::parse_page(page);
        assert_eq!(p.crumbs, [("Home".to_string(), Some("https://help.steampowered.com/en/".to_string())), ("Dota 2".to_string(), None)]);
        assert_eq!(p.pieces[0], Piece::Game("Dota 2".into(), "https://a.example/x.jpg".into(), vec![("Playtime".into(), "5 hours".into())]));
        assert_eq!(p.pieces[1], Piece::Title("What problem?".into()));
        assert_eq!(p.pieces[2], Piece::Row("It crashes".into(), Some("https://help.steampowered.com/en/wizard/HelpWithGameIssue/?appid=570&issueid=106".into()), None));
        assert!(matches!(&p.pieces[3], Piece::Text(_)), "{:?}", p.pieces);
        assert_eq!(p.pieces[4], Piece::Row("Contact Steam Support".into(), None, None));
        assert_eq!(p.pieces.len(), 5);
        assert!(super::parse_page("<html>").pieces.is_empty());
        let article = r#"<div data-faqstore="{&quot;faqs&quot;:{&quot;1&quot;:{&quot;title&quot;:&quot;Guide&quot;,&quot;content&quot;:&quot;[section id=a][/section][h1]Start[/h1]\nText&quot;}}}">"#;
        let p = super::parse_article(article).unwrap();
        assert_eq!(p.pieces[0], Piece::Title("Guide".into()));
        assert!(super::parse_article(r#"<div data-faqstore="{&quot;faqs&quot;:{&quot;1&quot;:null}}">"#).is_none());
    }

    #[test]
    fn own_addresses() {
        let own = |u: &str| super::page_address(u).is_some();
        assert!(own("https://help.steampowered.com/wizard/HelpWithGame/?appid=70") && own("https://help.steampowered.com/en/faqs/view/1-2") && own("https://help.steampowered.com/zh-cn/"));
        assert!(!own("https://help.steampowered.com.evil.com/en/") && !own("https://help.steampowered.com/wizard/HelpDeleteAccount") && !own("https://help.steampowered.com/en/accountdata"));
    }

    /// Live: the wizard's pages, a search and an article (read only).
    #[test]
    #[ignore]
    fn support_pages_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            for u in ["", "wizard/HelpWithGame/?appid=550", "wizard/HelpWithSteamIssue/?issueid=816", "faqs/view/054C-3167-DD7F-49D4", "search:refund"] {
                let u = if u.starts_with("search") { u.to_string() } else { format!("{}{u}", super::home()) };
                match super::load_page(&c, &u).await {
                    Ok(p) => println!("{u}: {} pieces, {} crumbs, {:?}", p.pieces.len(), p.crumbs.len(), p.pieces.iter().take(4).map(|x| format!("{x:?}").chars().take(90).collect::<String>()).collect::<Vec<_>>()),
                    Err(e) => println!("{u}: ERROR {e}"),
                }
            }
        });
    }

    /// Live: whether the Vaporust web session is accepted by Steam Support (read only).
    #[test]
    #[ignore]
    fn support_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            match super::load_tickets(&c).await {
                Ok(t) => println!("requests: {}", t.len()),
                Err(e) => println!("error: {e}"),
            }
        });
    }
}

