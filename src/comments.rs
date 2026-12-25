//! Comment threads of the Steam community, one block for all of them: profiles, groups, Workshop
//! items, guides and screenshots. Steam gives a page of a thread as JSON with ready HTML
//! (comment/<kind>/render/<owner>/<item>/); writing and deleting are experimental.

use crate::net::{Cmd, NetState};
use crate::theme::{self, QuietImage};
use crate::util::between;
use crate::webapi;
use steam::steam_client::SteamClient;
use eframe::egui::{self, Color32};
use std::sync::Arc;

#[derive(Clone, Debug, Default)]
pub struct Comment {
    pub author: String,
    pub author_url: String,
    /// SteamID64 of the author (0 - not in the markup).
    pub author_id: u64,
    pub avatar: String,
    /// Author's avatar frame (a Steam item), if any.
    pub frame: String,
    pub time: u64,
    /// Emoticons stand in the text as ːnameː.
    pub text: String,
    /// Comment id (for deletion) and whether it can be deleted (own page or own comment).
    pub id: String,
    pub can_delete: bool,
    pub can_edit: bool,
    /// The text with the codes of Steam (only on the pages of forums), for editing.
    pub raw: String,
    /// By a blocked person: the page shows it only after a click.
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Profile,
    Group,
    /// Anything shared: a mod, a guide, a screenshot.
    File,
    /// A review: the author and the game.
    Review,
    /// Events of the friends feed, the item is their time: a new game, a status.
    NewGame,
    Status,
}

/// Whose thread it is: the profile, the group, or the author and the number of the shared file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub kind: Kind,
    pub owner: u64,
    pub item: u64,
}

impl Key {
    pub fn profile(id: u64) -> Key {
        Key { kind: Kind::Profile, owner: id, item: 0 }
    }

    pub fn group(id: u64) -> Key {
        Key { kind: Kind::Group, owner: id, item: 0 }
    }

    pub fn file(owner: u64, id: u64) -> Key {
        Key { kind: Kind::File, owner, item: id }
    }

    pub fn review(owner: u64, app: u32) -> Key {
        Key { kind: Kind::Review, owner, item: app as u64 }
    }

    /// Comments on a page, as on the site.
    pub fn per_page(self) -> u32 {
        if matches!(self.kind, Kind::File | Kind::Review) { 10 } else { 6 }
    }

    fn url(self, action: &str) -> String {
        let (kind, item) = match self.kind {
            Kind::Profile => ("Profile", "-1".to_string()),
            Kind::Group => ("Clan", "-1".to_string()),
            Kind::File => ("PublishedFile_Public", self.item.to_string()),
            Kind::Review => ("Recommendation", self.item.to_string()),
            Kind::NewGame => ("UserReceivedNewGame", self.item.to_string()),
            Kind::Status => ("UserStatusPublished", self.item.to_string()),
        };
        format!("https://steamcommunity.com/comment/{kind}/{action}/{}/{item}/", self.owner)
    }

    /// The page the thread is on (Steam checks the Referer of writing requests).
    fn page(self) -> String {
        match self.kind {
            Kind::Profile => format!("https://steamcommunity.com/profiles/{}/", self.owner),
            Kind::Group => format!("https://steamcommunity.com/gid/{}", self.owner),
            Kind::File => format!("https://steamcommunity.com/sharedfiles/filedetails/?id={}", self.item),
            Kind::Review => format!("https://steamcommunity.com/profiles/{}/recommended/{}/", self.owner, self.item),
            Kind::NewGame | Kind::Status => "https://steamcommunity.com/my/home/".to_string(),
        }
    }
}

/// One loaded page of a thread.
#[derive(Clone, Debug, Default)]
pub struct Thread {
    pub total: u32,
    pub start: u32,
    pub list: Vec<Comment>,
}

pub type Threads = std::collections::HashMap<Key, Result<Arc<Thread>, String>>;

/// `<img ... alt=":name:" class="emoticon">` -> ːnameː: other tags are dropped later.
fn emoticons(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(i) = rest.find("<img") {
        let end = rest[i..].find('>').map_or(rest.len(), |e| i + e + 1);
        out.push_str(&rest[..i]);
        let tag = &rest[i..end];
        if tag.contains("emoticon") {
            if let Some(name) = between(tag, "alt=\"", "\"").map(|n| n.trim_matches([':', 'ː'])).filter(|n| !n.is_empty()) {
                out.push('ː');
                out.push_str(name);
                out.push('ː');
            }
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// The text of a comment with its line breaks. Quoted lines begin with "> ".
fn lines(html: &str) -> String {
    let Some((before, rest)) = html.split_once("<blockquote") else { return plain_lines(html) };
    let rest = rest.split_once('>').map_or("", |r| r.1);
    // Quotes stand inside quotes: find the end of this one.
    let (mut depth, mut at) = (1i32, 0);
    let end = loop {
        let Some(i) = rest[at..].find('<').map(|i| at + i) else { break rest.len() };
        if rest[i..].starts_with("<blockquote") {
            depth += 1;
        } else if rest[i..].starts_with("</blockquote") {
            depth -= 1;
            if depth == 0 {
                break i;
            }
        }
        at = i + 1;
    };
    let quote = lines(&rest[..end].replacen("</div>", "<br>", 1));
    let quote: String = quote.lines().map(|l| format!("> {l}\n")).collect();
    let after = rest[end..].split_once('>').map_or("", |r| r.1);
    format!("{}\n{quote}{}", plain_lines(before), lines(after)).trim().to_string()
}

/// Text without quotes: runs of empty lines become one.
fn plain_lines(html: &str) -> String {
    let html = emoticons(html).replace("<br/>", "<br>").replace("<br />", "<br>");
    let mut out: Vec<String> = Vec::new();
    for l in html.split("<br>").map(crate::store::plain_text) {
        if !l.is_empty() || out.last().is_some_and(|p| !p.is_empty()) {
            out.push(l);
        }
    }
    out.join("\n")
}

/// Comments from comments_html (or from the markup of a page).
pub fn parse_comments(html: &str) -> Vec<Comment> {
    html.split("class=\"commentthread_comment ")
        .skip(1)
        // The stub of a hidden comment; the comment itself follows it.
        .filter(|c| !c.starts_with("hidden_post"))
        .map(|c| {
            // Avatar block: first (if present) the frame - "profile_avatar_frame", then the link with the avatar.
            // Animated avatar: a <picture> with a still copy for "reduced-motion" - we take that.
            let block = between(c, "commentthread_comment_avatar", "author_name_group")
                .or_else(|| c.split("commentthread_author_link").next())
                .unwrap_or("");
            let (frame, rest) = match block.split_once("profile_avatar_frame") {
                Some((_, f)) => {
                    let (fr, rest) = f.split_once("</div>").unwrap_or((f, ""));
                    (between(fr, "<img src=\"", "\"").unwrap_or("").to_string(), rest)
                }
                None => (String::new(), block),
            };
            let avatar = between(rest, "prefers-reduced-motion: reduce)\" srcset=\"", "\"")
                .or_else(|| between(rest, "<img src=\"", "\""))
                .or_else(|| between(rest, "<img srcset=\"", "\"").map(|s| s.split(' ').next().unwrap_or(s)))
                .unwrap_or("")
                .to_string();
            let author_url = between(c, "commentthread_author_link\" href=\"", "\"").unwrap_or("").to_string();
            let author_id = between(c, "data-miniprofile=\"", "\"").and_then(|a| a.parse::<u64>().ok()).and_then(|a| a.checked_add(crate::social::STEAMID64_BASE)).unwrap_or(0);
            let author = between(c, "<bdi>", "</bdi>").map(crate::store::plain_text).unwrap_or_default();
            let time = between(c, "data-timestamp=\"", "\"").and_then(|t| t.parse().ok()).unwrap_or(0);
            let text = c
                .split_once("commentthread_comment_text\"")
                .and_then(|t| t.1.split_once('>').map(|x| crate::util::div_inside(x.1)))
                .map(lines)
                .unwrap_or_default();
            let id = between(c, "id=\"comment_", "\"").unwrap_or("").to_string();
            let can_delete = c.contains("DeleteComment");
            let can_edit = c.contains("CCommentThread.EditComment");
            let hidden = c.split('"').next().is_some_and(|k| k.contains("commentthread_deleted_expanded"));
            Comment { author, author_url, author_id, avatar, frame, time, text: text.trim().to_string(), id, can_delete, can_edit, raw: String::new(), hidden }
        })
        .collect()
}

pub async fn load(client: &SteamClient, key: Key, start: u32) -> Result<Thread, String> {
    let web = webapi::web_session(client).await?;
    let t = web
        .get_text(&format!("{}?start={start}&count={}&l={}", key.url("render"), key.per_page(), crate::lang::steam()))
        .await
        .map_err(|e| format!("{e:#}"))?;
    let j: serde_json::Value = serde_json::from_str(&t).map_err(|_| tr!("Steam ответил непонятно.", "Steam gave an unclear answer.").to_string())?;
    if j["success"].as_bool() == Some(false) {
        return Err(reason(&j).unwrap_or_else(|| tr!("комментарии закрыты", "comments are closed").into()));
    }
    Ok(Thread { total: j["total_count"].as_u64().unwrap_or(0) as u32, start, list: parse_comments(j["comments_html"].as_str().unwrap_or("")) })
}

fn reason(v: &serde_json::Value) -> Option<String> {
    v.get("error").and_then(|e| e.as_str()).map(crate::store::plain_text).filter(|e| !e.is_empty())
}

async fn send(client: &SteamClient, key: Key, action: &str, field: (&'static str, String)) -> Result<(), String> {
    let web = webapi::web_session(client).await?;
    let fields = [
        field,
        ("start", "0".to_string()),
        ("count", key.per_page().to_string()),
        ("sessionid", web.sessionid().to_string()),
        ("feature2", "-1".to_string()),
    ];
    let (status, body) = web.post_form_text(&key.url(action), &fields, &key.page()).await.map_err(|e| format!("{e:#}"))?;
    let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
    if status == 200 && v.get("success").and_then(|s| s.as_bool()) == Some(true) {
        Ok(())
    } else {
        Err(reason(&v).unwrap_or_else(|| trf!("код {status}", "code {status}")))
    }
}

/// "Rate up" for an event of the feed.
pub async fn vote_up(client: &SteamClient, key: Key) -> Result<(), String> {
    send(client, key, "voteup", ("vote", "1".to_string())).await
}

/// "Like" of a screenshot or artwork (`up` - false: the vote against).
pub async fn vote_file(client: &SteamClient, id: u64, up: bool) -> Result<(), String> {
    let web = webapi::web_session(client).await?;
    let url = if up { "https://steamcommunity.com/sharedfiles/voteup" } else { "https://steamcommunity.com/sharedfiles/votedown" };
    let fields = [("id", id.to_string()), ("sessionid", web.sessionid().to_string())];
    let (status, body) = web
        .post_form_text(url, &fields, &format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}"))
        .await
        .map_err(|e| format!("{e:#}"))?;
    let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
    if status == 200 && v.get("success").and_then(|s| s.as_i64()) == Some(1) {
        Ok(())
    } else {
        Err(trf!("Оценка не поставлена (код {status}).", "Vote not sent (code {status})."))
    }
}

pub async fn post(client: &SteamClient, key: Key, text: &str) -> Result<(), String> {
    send(client, key, "post", ("comment", text.to_string())).await.map_err(|why| trf!("Комментарий не отправлен: {why}", "Comment not sent: {why}"))
}

/// Delete a comment (any on own page, own on someone else's).
pub async fn delete(client: &SteamClient, key: Key, gid: &str) -> Result<(), String> {
    send(client, key, "delete", ("gidcomment", gid.to_string())).await.map_err(|why| trf!("Комментарий не удален: {why}", "Comment not deleted: {why}"))
}

fn month_name(month0: u32) -> &'static str {
    let months: [&str; 12] = [tr!("янв", "Jan"), tr!("фев", "Feb"), tr!("мар", "Mar"), tr!("апр", "Apr"), tr!("мая", "May"), tr!("июн", "Jun"), tr!("июл", "Jul"), tr!("авг", "Aug"), tr!("сен", "Sep"), tr!("окт", "Oct"), tr!("ноя", "Nov"), tr!("дек", "Dec")];
    months[month0 as usize]
}

/// "18 May", with the year when it is not this one.
pub fn short_day(unix: u64) -> String {
    use chrono::{Datelike, Local, TimeZone};
    let Some(t) = Local.timestamp_opt(unix as i64, 0).single() else { return String::new() };
    let day = format!("{} {}", t.day(), month_name(t.month0()));
    if t.year() == Local::now().year() { day } else { format!("{day} {}", t.year()) }
}

/// "18 May at 18:08", with the year when it is not this one; the last day - "5 h ago".
pub fn date(unix: u64) -> String {
    use chrono::{Datelike, Local, TimeZone};
    let Some(t) = Local.timestamp_opt(unix as i64, 0).single() else { return String::new() };
    let now = Local::now();
    let ago = (now - t).num_minutes();
    if (0..60).contains(&ago) {
        return trf!("{} мин. назад", "{} min ago", ago.max(1));
    }
    if (60..24 * 60).contains(&ago) {
        return trf!("{} ч. назад", "{} h ago", ago / 60);
    }
    let month = month_name(t.month0());
    if t.year() == now.year() {
        trf!("{} {month} в {}", "{} {month} at {}", t.day(), t.format("%H:%M"))
    } else {
        trf!("{} {month} {} в {}", "{} {month} {} at {}", t.day(), t.year(), t.format("%H:%M"))
    }
}

/// The state of one comment block: the page, the text being written, the comment to delete.
#[derive(Default)]
pub struct CommentsUi {
    key: Option<Key>,
    start: u32,
    draft: String,
    /// The comment being sent: comes back to the field if Steam refuses it.
    sent: Option<String>,
    confirm: Option<String>,
}

/// Trash icon (drawn with lines, as in Steam): the comment delete button.
fn trash_button(ui: &mut egui::Ui) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let c = if resp.hovered() { theme::ERROR } else { theme::WEAK };
    let s = egui::Stroke::new(1.4_f32, c);
    let p = ui.painter();
    let m = r.center();
    // Lid with a handle.
    p.line_segment([m + egui::vec2(-6.0, -4.5), m + egui::vec2(6.0, -4.5)], s);
    p.line_segment([m + egui::vec2(-2.0, -6.5), m + egui::vec2(2.0, -6.5)], s);
    // Bin.
    let body = [m + egui::vec2(-4.5, -3.0), m + egui::vec2(-3.5, 6.5), m + egui::vec2(3.5, 6.5), m + egui::vec2(4.5, -3.0)];
    p.add(egui::Shape::line(body.to_vec(), s));
    p.line_segment([m + egui::vec2(-1.3, -1.0), m + egui::vec2(-1.1, 4.5)], s);
    p.line_segment([m + egui::vec2(1.3, -1.0), m + egui::vec2(1.1, 4.5)], s);
    resp
}

/// The text of a comment with its emoticons as pictures.
pub fn text(ui: &mut egui::Ui, s: &str) {
    theme::readable(ui);
    ui.spacing_mut().item_spacing.y = 2.0;
    let mut rest = s.lines().peekable();
    while let Some(line) = rest.next() {
        // A quote: its lines in a darker block with a bar on the left, quotes in it one level deeper.
        if let Some(first) = line.strip_prefix("> ").or((line == ">").then_some("")) {
            let mut quote = first.to_string();
            while let Some(l) = rest.next_if(|l| l.starts_with('>')) {
                quote.push('\n');
                quote.push_str(l.strip_prefix("> ").unwrap_or(""));
            }
            let f = egui::Frame::none().fill(Color32::from_black_alpha(45)).inner_margin(egui::Margin { left: 11.0, right: 8.0, top: 5.0, bottom: 6.0 }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                text(ui, &quote);
            });
            let r = f.response.rect;
            ui.painter().rect_filled(r.with_max_x(r.left() + 2.0), 0.0, theme::DIM);
            ui.add_space(3.0);
            continue;
        }
        if !line.contains('ː') {
            ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, line)).size(13.0).color(Color32::from_rgb(235, 235, 235))).wrap());
            continue;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // Every odd piece is a name between two signs.
            for (i, piece) in line.split('ː').enumerate() {
                if i % 2 == 1 && !piece.is_empty() && !piece.contains(' ') {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                    egui::Image::new(crate::chatfmt::emoticon_url(piece)).paint_quiet(ui, r);
                    resp.on_hover_text(format!(":{piece}:"));
                } else if !piece.is_empty() {
                    ui.label(egui::RichText::new(crate::richtext::fix(ui, piece)).size(13.0).color(Color32::from_rgb(235, 235, 235)));
                }
            }
        });
    }
}

/// An avatar in its frame; true when clicked.
fn avatar(ui: &mut egui::Ui, url: &str, frame: &str, size: f32) -> bool {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    ui.painter().rect_filled(r, 2.0, theme::CARD());
    if !url.is_empty() && !crate::anim::paint(ui, url, r) {
        egui::Image::new(crate::imgload::still(url)).rounding(2.0).paint_quiet(ui, r);
    }
    crate::looks::frame_url(ui, r, frame);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The name of a writer. With `menu` (forums) a click opens the menu of Steam: the profile, all posts;
/// otherwise the profile at once. True - go to the profile.
pub fn author_name(ui: &mut egui::Ui, name: &str, id: u64, url: &str, menu: bool) -> bool {
    let r = ui
        .add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, name)).size(14.0).color(Color32::from_rgb(235, 235, 235))).truncate().selectable(false).sense(egui::Sense::click()))
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if !menu || id == 0 {
        return r.clicked() && (id != 0 || !url.is_empty());
    }
    let pid = r.id.with("author_menu");
    if r.clicked() {
        ui.memory_mut(|m| m.toggle_popup(pid));
    }
    egui::popup::popup_below_widget(ui, pid, &r, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        theme::menu_style(ui);
        ui.set_min_width(170.0);
        if theme::menu_item(ui, tr!("Профиль", "View Profile")) {
            crate::route::open(format!("https://steamcommunity.com/profiles/{id}"));
        }
        if theme::menu_item(ui, tr!("Сообщения на форумах", "View Posts")) {
            crate::route::open(format!("https://steamcommunity.com/profiles/{id}/posthistory/"));
        }
    });
    false
}

/// One comment, as in Steam: the avatar, the name, the date under it, the text under the date.
/// `extra` draws what stands at the right end of the name row.
pub fn row(ui: &mut egui::Ui, m: &Comment, extra: impl FnOnce(&mut egui::Ui, bool)) {
    row_with(ui, m, false, extra)
}

/// The same; `menu` - the name opens the menu of the forum.
pub fn row_with(ui: &mut egui::Ui, m: &Comment, menu: bool, extra: impl FnOnce(&mut egui::Ui, bool)) {
    // Whether the row is hovered - by its place from the previous frame (ignoring layers,
    // otherwise a button in the row "stole" the hover from it and vanished before the click).
    let id = ui.id().with(("comment_row", &m.id));
    let hovered = ui.ctx().data(|d| d.get_temp::<egui::Rect>(id)).zip(ui.input(|i| i.pointer.hover_pos())).is_some_and(|(r, p)| r.contains(p));
    let r = ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        let mut go = avatar(ui, &m.avatar, &m.frame, 36.0);
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.horizontal(|ui| {
                go |= ui.push_id(&m.id, |ui| author_name(ui, &m.author, m.author_id, &m.author_url, menu)).inner;
                extra(ui, hovered);
            });
            if m.time > 0 {
                ui.label(egui::RichText::new(date(m.time)).size(12.5).color(theme::WEAK));
            }
            ui.add_space(1.0);
            text(ui, &m.text);
        });
        if go {
            crate::route::open(if m.author_id != 0 { format!("https://steamcommunity.com/profiles/{}", m.author_id) } else { m.author_url.clone() });
        }
    });
    ui.ctx().data_mut(|d| d.insert_temp(id, r.response.rect));
}

/// A comment thread: the page numbers, the field, the comments, the numbers again.
/// `can_write` - Steam lets this account write here.
pub fn show(ui: &mut egui::Ui, key: Key, can_write: bool, st: &mut CommentsUi, net: &NetState, cmds: &mut Vec<Cmd>) {
    pages(ui, key, st, net, egui::Align::Max, cmds);
    show_under(ui, key, can_write, st, net, cmds);
}

/// The page numbers of a thread.
pub fn pages(ui: &mut egui::Ui, key: Key, st: &mut CommentsUi, net: &NetState, side: egui::Align, cmds: &mut Vec<Cmd>) {
    let Some(Ok(t)) = net.threads.get(&key).filter(|_| st.key == Some(key)) else { return };
    if let Some(n) = theme::pager(ui, side, st.start / key.per_page(), t.total.div_ceil(key.per_page())) {
        st.start = n * key.per_page();
        cmds.push(Cmd::Thread { key, start: st.start });
    }
}

/// The thread without the numbers at its top (a page draws them in its own title).
pub fn show_under(ui: &mut egui::Ui, key: Key, can_write: bool, st: &mut CommentsUi, net: &NetState, cmds: &mut Vec<Cmd>) {
    if st.key != Some(key) {
        *st = CommentsUi { key: Some(key), ..Default::default() };
        cmds.push(Cmd::Thread { key, start: 0 });
    }
    let thread = match net.threads.get(&key) {
        None => {
            crate::spin::spinner(ui);
            return;
        }
        Some(Err(e)) => {
            ui.label(egui::RichText::new(trf!("Комментарии не загрузились: {e}", "Comments did not load: {e}")).color(theme::WEAK));
            if theme::text_link(ui, tr!("Повторить", "Try again")).clicked() {
                cmds.push(Cmd::Thread { key, start: st.start });
            }
            return;
        }
        Some(Ok(t)) => t.clone(),
    };
    if can_write {
        let me = net.my_id.and_then(|m| net.profiles.get(&m)).and_then(|p| p.as_ref().ok()).and_then(|p| p.avatar_url.clone()).unwrap_or_default();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            avatar(ui, &me, "", 36.0);
            ui.vertical(|ui| {
                // One line until something is written.
                let rows = if st.draft.is_empty() { 1 } else { 3 };
                ui.add(egui::TextEdit::multiline(&mut st.draft).hint_text(tr!("Оставить комментарий", "Add a comment")).margin(egui::Margin::symmetric(8.0, 9.0)).desired_rows(rows).desired_width(f32::INFINITY));
                if !st.draft.trim().is_empty() && crate::exp::button(ui, tr!("Отправить комментарий", "Post Comment")).clicked() {
                    let text = std::mem::take(&mut st.draft).trim().to_string();
                    st.sent = Some(text.clone());
                    cmds.push(Cmd::ThreadPost { key, text });
                    st.start = 0;
                }
            });
        });
        ui.add_space(12.0);
    }
    if let Some((_, m)) = net.thread_msg.as_ref().filter(|m| m.0 == key) {
        let (text, color) = match m {
            Ok(t) => (t, theme::WEAK),
            Err(e) => (e, theme::WARN),
        };
        ui.label(egui::RichText::new(text).size(12.0).color(color));
        if m.is_err() && st.draft.is_empty() {
            st.draft = st.sent.take().unwrap_or_default();
        }
    }
    if thread.list.is_empty() {
        ui.label(egui::RichText::new(tr!("Комментариев пока нет.", "No comments yet.")).size(12.5).color(theme::WEAK));
    }
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 20.0;
        if thread.start != st.start {
            ui.set_opacity(0.45);
        }
        for m in &thread.list {
            let shown = ui.id().with(("shown", &m.id));
            if m.hidden && !ui.data(|d| d.get_temp::<bool>(shown).unwrap_or(false)) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    let (r, _) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 0.0, Color32::from_white_alpha(12));
                    ui.label(egui::RichText::new(tr!("Вы заблокировали этого человека", "You have blocked this user")).size(13.0).color(theme::WEAK));
                    if theme::text_link(ui, tr!("Показать", "Show")).clicked() {
                        ui.data_mut(|d| d.insert_temp(shown, true));
                    }
                });
                continue;
            }
            row(ui, m, |ui, hovered| {
                let confirm = st.confirm.as_deref() == Some(m.id.as_str());
                if !m.can_delete || m.id.is_empty() || !(hovered || confirm) {
                    return;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if confirm {
                        if ui.small_button(tr!("Нет", "No")).clicked() {
                            st.confirm = None;
                        }
                        if ui.small_button(egui::RichText::new(tr!("Удалить навсегда", "Delete forever")).color(theme::ERROR)).clicked() {
                            st.sent = None;
                            cmds.push(Cmd::ThreadDelete { key, gid: m.id.clone() });
                            st.confirm = None;
                            st.start = 0;
                        }
                    } else if crate::exp::on() && trash_button(ui).on_hover_text(tr!("Удалить комментарий", "Delete the comment")).clicked() {
                        st.confirm = Some(m.id.clone());
                    }
                });
            });
        }
    });
    if thread.total > key.per_page() {
        ui.add_space(4.0);
        let (l, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
        ui.painter().rect_filled(l, 0.0, Color32::from_white_alpha(18));
        pages(ui, key, st, net, egui::Align::Center, cmds);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoticons_stay_in_the_text() {
        let html = r#"<div class="commentthread_comment responsive" id="comment_7"><a class="x commentthread_author_link" href="https://steamcommunity.com/id/a" data-miniprofile="5"><bdi>A &amp; B</bdi></a>
            <div class="commentthread_comment_text" id="comment_content_7"><img src="https://x/economy/emoticon/steamhappy" alt=":steamhappy:" class="emoticon"> hi<br>there <img src="https://x/pic.png"></div>"#;
        let c = parse_comments(html);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].author, "A & B");
        assert_eq!(c[0].text, "ːsteamhappyː hi\nthere");
        assert_eq!(c[0].id, "7");
        let c = parse_comments(&format!("<div class=\"commentthread_comment hidden_post\" id=\"hidden_comment_7\"></div>{}", html.replace("responsive", "commentthread_deleted_expanded")));
        assert!(c.len() == 1 && c[0].hidden);
        let c = parse_comments(html);
        assert!(!c[0].can_delete);
    }

    #[test]
    fn addresses() {
        assert_eq!(Key::group(9).url("render"), "https://steamcommunity.com/comment/Clan/render/9/-1/");
        assert_eq!(Key::file(9, 4).url("post"), "https://steamcommunity.com/comment/PublishedFile_Public/post/9/4/");
    }

    /// Read only: threads of a group, a mod and a profile.
    #[test]
    #[ignore]
    fn threads_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = SteamClient::new();
            c.restore_session().await.unwrap();
            // The owner of the mod is on its page: no numbers of private people in the code.
            let page = crate::webapi::web_session(&c).await.unwrap().get_text("https://steamcommunity.com/sharedfiles/filedetails/?id=121088946").await.unwrap();
            let owner = page.split("PublishedFile_Public_").filter_map(|t| t.split_once('_')).find_map(|(o, _)| o.parse().ok()).unwrap();
            for key in [Key::group(103582791434672565), Key::file(owner, 121088946), Key::profile(76561197960435530)] {
                let a = load(&c, key, 0).await.unwrap();
                let b = load(&c, key, key.per_page()).await.unwrap();
                println!("{:?}: total {}, page {}, second page {}", key.kind, a.total, a.list.len(), b.list.len());
                assert!(a.list.len() as u32 == key.per_page() && a.list[0].id != b.list[0].id);
            }
        });
    }
}
