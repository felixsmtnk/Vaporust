//! Chat window - a separate Windows window (deferred egui viewport).
//! It repaints on its own without touching the main window: sticker animations and image
//! loading do not force the library to repaint.

use crate::util::{Locked as _, Shared as _};
use crate::net::{Cmd, NetState, Shared};
use crate::{anim, chatfmt};
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::UnboundedSender;

pub fn viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("vaporust_chat")
}

/// State of the open chat.
pub struct ChatWin {
    pub id: u64,
    pub name: String,
    input: String,
    picker_open: bool,
    /// Panel tab: 0 recent, 1 emoticons, 2 stickers, 3 effects.
    picker_tab: u8,
    /// Search in the panel.
    picker_find: String,
    /// When the friend was last told that we are typing.
    typing_sent: Option<std::time::Instant>,
    /// Older messages were asked for: how many lines there were and how high they stood.
    older_from: Option<(usize, f32)>,
    /// Broken effect icons have already been reloaded once.
    icons_retried: bool,
    /// When we last asked for the list of own effects.
    effects_asked: Option<std::time::Instant>,
    emoticons_requested: bool,
    /// Animated sticker frames (live while the chat is open).
    anims: anim::Cache,
    /// Messages already parsed from BBCode (by text): parsing every line on every frame is a waste.
    parsed: std::collections::HashMap<String, Vec<chatfmt::Seg>>,
    /// Whether V was pressed in the previous frame (for Ctrl+V with an image).
    v_was_down: bool,
    /// Put the cursor into the input field (right after opening).
    focus_input: bool,
    /// Running room effect and time of the last one shown (to avoid repeats).
    effect: Option<crate::effects::Effect>,
    effect_seen: u64,
    /// Search in the conversation (empty - show everything).
    search: String,
    /// The search field is open (magnifier or Ctrl+F) and needs the cursor.
    search_open: bool,
    focus_search: bool,
    /// Copy of the network state and the change number it was taken at (do not copy every frame).
    snap: Option<NetState>,
    snap_gen: u64,
    /// Open conversations (tabs): friend and name; the current one - id.
    pub tabs: Vec<(u64, String)>,
    /// Unsent text of other tabs.
    drafts: std::collections::HashMap<u64, String>,
    /// Reply to a message: (author, text without formatting).
    reply: Option<(String, String)>,
}

impl ChatWin {
    /// Switch to a conversation (a new one is added as a tab).
    pub fn switch_to(&mut self, id: u64, name: String) {
        if !self.tabs.iter().any(|(t, _)| *t == id) {
            self.tabs.push((id, name.clone()));
        }
        if self.id != id {
            let old = std::mem::take(&mut self.input);
            self.drafts.insert(self.id, old);
            self.input = self.drafts.remove(&id).unwrap_or_default();
            self.id = id;
            self.name = name;
            self.reply = None;
            self.older_from = None;
            self.search.clear();
            self.search_open = false;
            self.focus_input = true;
        }
    }

    pub fn new(id: u64, name: String) -> Self {
        Self {
            tabs: vec![(id, name.clone())],
            drafts: Default::default(),
            reply: None,
            id,
            name,
            input: String::new(),
            picker_open: false,
            picker_tab: 1,
            picker_find: String::new(),
            typing_sent: None,
            older_from: None,
            icons_retried: false,
            effects_asked: None,
            emoticons_requested: false,
            anims: Default::default(),
            parsed: Default::default(),
            v_was_down: false,
            focus_input: true,
            effect: None,
            effect_seen: 0,
            search: String::new(),
            search_open: false,
            focus_search: false,
            snap: None,
            snap_gen: u64::MAX,
        }
    }
}

pub type SharedChat = Arc<Mutex<Option<ChatWin>>>;

/// Called from the main window's frame while the chat is open.
pub fn show(ctx: &egui::Context, chat: &SharedChat, net: &Shared, tx: &UnboundedSender<Cmd>) {
    let title = match chat.locked().as_ref() {
        Some(c) => trf!("Чат: {}", "Chat: {}", c.name),
        None => return,
    };
    crate::notify::set_chat_window(true);
    let (chat, net, tx) = (chat.clone(), net.clone(), tx.clone());
    ctx.show_viewport_deferred(
        viewport_id(),
        egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([520.0, 580.0])
            .with_min_inner_size([360.0, 320.0])
            .with_icon(crate::icons::icon(crate::icons::Kind::Chat))
            .with_decorations(crate::winframe::system()),
        move |ctx, _class| {
            crate::winframe::title_bar_auto(ctx);
            let mut guard = chat.locked();
            let Some(win) = guard.as_mut() else { return };
            // Network state snapshot: copied again only when it changed.
            let gen = net.gen();
            if win.snap.is_none() || win.snap_gen != gen {
                let mut s = net.locked().clone();
                crate::demo::clean(&mut s);
                win.snap = Some(s);
                win.snap_gen = gen;
            }
            let snapshot = win.snap.take().unwrap_or_default();
            egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| win.frame(ui, &snapshot, &net, &tx));
            win.snap = Some(snapshot);
            if ctx.input(|i| i.viewport().close_requested()) {
                *guard = None;
                crate::notify::set_open_chat(0);
                crate::notify::set_chat_window(false);
                // Large chat images are no longer needed (avatars stay for the main window).
                crate::imgload::forget_large(ctx);
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            }
        },
    );
}

/// Images from non-Steam sites the user asked to show (this run only).
static REVEALED: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// A link to a non-Steam site waiting for "Open?" confirmation.
static PENDING_LINK: Mutex<Option<String>> = Mutex::new(None);

/// Settings.room_effects and Settings.chat_pictures (the chat window has no access to the settings).
pub static ROOM_EFFECTS: AtomicBool = AtomicBool::new(true);
pub static PICTURES: AtomicBool = AtomicBool::new(true);

/// Emoticons ("e:name") and stickers ("s:name") used last, newest first. Kept in the settings;
/// None - not read from them yet.
pub static RECENT: Mutex<Option<Vec<String>>> = Mutex::new(None);

fn used(what: String) {
    let mut g = RECENT.locked();
    let list = g.get_or_insert_with(Vec::new);
    list.retain(|x| *x != what);
    list.insert(0, what);
    list.truncate(32);
}

pub fn image_revealed(url: &str) -> bool {
    REVEALED.lock().map(|v| v.iter().any(|u| u == url)).unwrap_or(false)
}

pub fn reveal_image(url: &str) {
    if let Ok(mut v) = REVEALED.lock() {
        v.push(url.to_string());
    }
}

/// Open a link from a message: Steam sites at once, others after a warning
/// (a fake "Steam" link is the most common way accounts are stolen).
pub fn open_link(ctx: &egui::Context, url: &str) {
    // The browser gets the address as the parser normalized it - the same one that was checked.
    let Some(u) = chatfmt::parsed(url) else {
        return; // not http(s), or with a user name inside: file://, steam://... from a message are not opened
    };
    let host = chatfmt::host_of(url);
    if u.scheme() == "https" && chatfmt::is_steam_host(&host) {
        // Pages the program has itself open in the main window, others in the browser.
        crate::route::open(u.as_str());
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    } else if let Ok(mut p) = PENDING_LINK.lock() {
        *p = Some(u.to_string());
    }
}

/// "You are leaving Steam" window over the chat.
/// Section tour: show the question about a link.
pub fn tour_link(url: Option<String>) {
    *PENDING_LINK.locked() = url;
}

pub(crate) fn link_warning(ctx: &egui::Context) {
    let Some(url) = PENDING_LINK.lock().ok().and_then(|p| p.clone()) else { return };
    let host = chatfmt::host_of(&url);
    let mut close = false;
    crate::theme::win(tr!("Ссылка на другой сайт", "Link to another site"), 440.0)
        .show(ctx, |ui| {
            ui.set_max_width(380.0);
            ui.label(tr!(
                "Ссылка ведет не на сайт Steam. Не вводите на нем логин и пароль Steam.",
                "The link does not lead to a Steam site. Do not enter your Steam login and password there."
            ));
            ui.add_space(4.0);
            ui.label(egui::RichText::new(&host).strong().size(16.0));
            ui.add(egui::Label::new(egui::RichText::new(&url).small().weak()).wrap());
            ui.add_space(6.0);
            crate::theme::dialog_buttons(ui, |ui| {
                if crate::theme::accent_button(ui, tr!("Открыть", "Open")).clicked() {
                    crate::util::open_url(ctx, &url);
                    close = true;
                }
                if ui.button(tr!("Отмена", "Cancel")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    close = true;
                }
            });
        });
    if close {
        if let Ok(mut p) = PENDING_LINK.lock() {
            *p = None;
        }
    }
}

impl ChatWin {
    /// The whole chat drawn inside `ui`: a separate window or the right side of the main window.
    pub fn frame(&mut self, ui: &mut egui::Ui, net: &NetState, shared: &Shared, tx: &UnboundedSender<Cmd>) {
        let ctx_owned = ui.ctx().clone();
        let ctx = &ctx_owned;
        link_warning(ctx);
        let id = self.id;
        // For notifications: no sound if the chat with this very friend is active.
        crate::notify::set_open_chat(id);
        // The window is open and active - so everything is read.
        if ctx.input(|i| i.focused) && net.chats.get(&id).is_some_and(|c| c.unread > 0) {
            if let Some(c) = std::sync::Arc::make_mut(&mut shared.locked().chats).get_mut(&id) {
                c.unread = 0;
            }
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
        if self.input.is_empty() && net.chats.get(&id).is_some_and(|c| c.unsent.is_some()) {
            if let Some(text) = std::sync::Arc::make_mut(&mut shared.locked().chats).get_mut(&id).and_then(|c| c.unsent.take()) {
                self.input = text;
            }
        }
        let empty = crate::net::Conversation::default();
        // A reference, not a copy: the whole conversation was copied on every frame.
        let conv = net.chats.get(&id).unwrap_or(&empty);
        let mut send = None;
        let mut send_image: Option<std::path::PathBuf> = None;

        // Bottom part: status, emoticon panel, input field.
        egui::TopBottomPanel::bottom("chat_input")
            .frame(egui::Frame::none().fill(crate::theme::TOP()).inner_margin(egui::Margin::symmetric(10.0, 8.0)))
            .show_inside(ui, |ui| {
            if conv
                .typing_at
                .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(6))
            {
                ui.weak(trf!("{} печатает...", "{} is typing...", self.name));
            }
            if let Some(s) = &conv.status {
                ui.horizontal(|ui| {
                    crate::spin::spinner(ui);
                    ui.weak(s);
                });
            }
            if let Some(e) = &conv.error {
                ui.colored_label(crate::theme::ERROR, e);
            }
            if let Some(n) = &conv.status_note {
                ui.colored_label(crate::theme::GOOD, n);
            }
            // "Effects" tab open - reread own effects (may have been bought), at most once per 20 s.
            if self.picker_open
                && self.picker_tab == 3
                && self.effects_asked.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(20))
            {
                self.effects_asked = Some(std::time::Instant::now());
                let _ = tx.send(Cmd::LoadChatEffects);
            }
            if self.picker_open {
                egui::Frame::none().fill(crate::theme::SIDEBAR()).rounding(6.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                    if let Some(msg) = self.picker(ui, net) {
                        send = Some(msg);
                    }
                });
                ui.add_space(6.0);
            }
            // Reply to a message: above the input field - who we reply to (sent as a quote).
            if let Some((who, text)) = self.reply.clone() {
                ui.horizontal(|ui| {
                    let (bar, _) = ui.allocate_exact_size(egui::vec2(3.0, 18.0), egui::Sense::hover());
                    ui.painter().rect_filled(bar, 1.0, crate::theme::ACCENT());
                    ui.label(egui::RichText::new(trf!("Ответ {who}:", "Reply to {who}:")).color(crate::theme::WEAK));
                    let short: String = text.chars().take(60).collect();
                    ui.add(egui::Label::new(egui::RichText::new(short).italics()).truncate());
                    if icon_button(ui, egui::vec2(22.0, 22.0), false, tr!("Не отвечать", "Cancel reply"), draw_cross).clicked() {
                        self.reply = None;
                    }
                });
                ui.add_space(4.0);
            }
            ui.horizontal(|ui| {
                const H: f32 = FIELD_H;
                const TOOLS: f32 = 68.0;
                ui.spacing_mut().item_spacing.x = 6.0;
                let field_w = ui.available_width() - TOOLS - 6.0;
                let focus = std::mem::take(&mut self.focus_input);
                let (edit, go) = input_field(ui, &mut self.input, field_w, focus);
                let field = edit.rect;
                // Tell the friend that we are typing, as Steam does.
                if edit.changed() && !self.input.trim().is_empty() && self.typing_sent.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(5)) {
                    self.typing_sent = Some(std::time::Instant::now());
                    let _ = tx.send(Cmd::Typing(id));
                }
                // Emoticons and pictures: one group beside the field.
                let (tools, _) = ui.allocate_exact_size(egui::vec2(TOOLS, field.height()), egui::Sense::hover());
                let tools = tools.with_min_y(tools.bottom() - H);
                ui.painter().rect_filled(tools, 3.0, crate::theme::CARD());
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(tools).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let size = egui::vec2(TOOLS / 2.0, H);
                    let smile = icon_button(ui, size, self.picker_open, tr!("Смайлики, стикеры и эффекты", "Emoticons, stickers and effects"), draw_smiley);
                    if smile.clicked() {
                        self.picker_open = !self.picker_open;
                        self.picker_find.clear();
                        if self.picker_open && RECENT.locked().as_ref().is_some_and(|r| !r.is_empty()) {
                            self.picker_tab = 0;
                        }
                        if self.picker_open && net.emoticons.is_none() && !self.emoticons_requested {
                            self.emoticons_requested = true;
                            let _ = tx.send(Cmd::LoadEmoticons);
                        }
                    }
                    let pic = icon_button(
                        ui,
                        size,
                        false,
                        tr!("Отправить картинку (или перетащите файл в окно, или Ctrl+V; правый щелчок - последний скриншот)", "Send an image (or drag a file into the window, or Ctrl+V; right click - the latest screenshot)"),
                        draw_picture,
                    );
                    if pic.clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .set_title(tr!("Картинка для отправки", "Image to send"))
                            .add_filter(tr!("Картинки", "Images"), &["png", "jpg", "jpeg", "gif", "webp", "bmp"])
                            .pick_file()
                        {
                            send_image = Some(path);
                        }
                    }
                    // The newest Steam screenshot on this PC, in one click (as SteamInRust's "+" menu).
                    pic.context_menu(|ui| {
                        crate::theme::menu_style(ui);
                        if ui.button(tr!("Отправить последний скриншот", "Send the latest screenshot")).clicked() {
                            let newest = crate::local::find_steam().and_then(|s| crate::shots::scan_local(&s.dir).into_iter().next());
                            match newest {
                                Some(s) => send_image = Some(s.path),
                                None => crate::popup::push(crate::popup::Kind::Info, tr!("Скриншоты", "Screenshots"), tr!("На этом ПК нет скриншотов Steam.", "There are no Steam screenshots on this PC.")),
                            }
                            ui.close_menu();
                        }
                    });
                });
                if go {
                    let text = std::mem::take(&mut self.input).trim().to_string();
                    self.typing_sent = None;
                    let mut msg = crate::emoticons_to_bbcode(&text, net);
                    // A reply is a quote with the author before the text (Steam shows it as a block).
                    if let Some((who, quoted)) = self.reply.take() {
                        let q: String = quoted.chars().take(300).collect();
                        // The name in quotes: otherwise a space cuts it ("John Doe" -> "John"); quotes
                        // and brackets in the name itself would break the tag.
                        let who: String = who.chars().filter(|c| !matches!(c, '"' | '[' | ']')).collect();
                        msg = format!("[quote author=\"{who}\"]{q}[/quote]\n{msg}");
                    }
                    send = Some(msg);
                }
            });
        });

        // Header, as in Steam: friend's avatar, name and status; on the right - magnifier (search, Ctrl+F).
        let friend = net.roster.reading().get(&id).cloned();
        // A chat opened right after login has no name yet: fill it in when Steam sends the friend list.
        let unnamed = |n: &str| n.is_empty() || n == crate::social::unknown_name();
        if self.tabs.iter().any(|(_, n)| unnamed(n)) {
            let roster = net.roster.reading();
            for (tid, name) in self.tabs.iter_mut().filter(|(_, n)| unnamed(n)) {
                if let Some(n) = roster.get(tid).and_then(|f| f.nickname.clone().or_else(|| f.persona_name.clone())).filter(|n| !n.is_empty()) {
                    *name = n;
                    if *tid == id {
                        self.name = name.clone();
                        ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                    }
                } else if name.is_empty() {
                    *name = crate::social::unknown_name();
                    if *tid == id {
                        self.name = name.clone();
                    }
                }
            }
        }
        let friend_avatar = friend
            .as_ref()
            .and_then(|f| f.avatar_hash.as_ref())
            .map(|h| format!("https://avatars.fastly.steamstatic.com/{h}_medium.jpg"));
        let me = net.my_id.and_then(|m| net.profiles.get(&m)).and_then(|p| p.as_ref().ok());
        let my_avatar = me.and_then(|p| p.avatar_url.clone());
        // A quote carries the real name of its author, not "You".
        let my_name = me.and_then(|p| p.persona_name.clone()).unwrap_or_default();
        let (_, status_color) = status_of(net, friend.as_ref());
        // Ctrl+F - search, Esc - close search.
        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) {
            self.search_open = true;
            self.focus_search = true;
        }
        // Esc closes one thing at a time: the search, the panel, the reply.
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.search_open {
                self.search_open = false;
                self.search.clear();
            } else if self.picker_open {
                self.picker_open = false;
            } else {
                self.reply = None;
            }
            self.focus_input = true;
        }
        // Conversation tabs, as in the Steam chat window: the picture, the name and what the friend does.
        let mut switch: Option<(u64, String)> = None;
        let mut close_tab: Option<u64> = None;
        egui::TopBottomPanel::top("chat_tabs").frame(egui::Frame::none().fill(crate::theme::TOP()).inner_margin(egui::Margin { left: 4.0, right: 6.0, top: 4.0, bottom: 0.0 })).show_separator_line(false).show_inside(ui, |ui| {
            const TAB: f32 = 42.0;
            let row = ui.available_rect_before_wrap();
            let row = row.with_max_y(row.top() + TAB);
            ui.allocate_rect(row, egui::Sense::hover());
            let tools = row.with_min_x(row.right() - 64.0);
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(tools).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let tip = tr!("Поиск в переписке (Ctrl+F)", "Search the conversation (Ctrl+F)");
                if icon_button(ui, egui::vec2(30.0, 30.0), self.search_open, tip, draw_magnifier).clicked() {
                    self.search_open = !self.search_open;
                    self.focus_search = self.search_open;
                    if !self.search_open {
                        self.search.clear();
                    }
                }
                let tip = tr!("Создать групповой чат с этим другом", "Start a group chat with this friend");
                if icon_button(ui, egui::vec2(30.0, 30.0), false, tip, draw_add_person).clicked() {
                    crate::storewin::ask(crate::storewin::UiReq::GroupWith(id));
                    crate::tray::show_main();
                }
            });
            let strip = row.with_max_x(tools.left() - 4.0);
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(strip), |ui| {
                egui::ScrollArea::horizontal().id_salt("chat_tabs_scroll").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let roster = net.roster.reading();
                        let w = (strip.width() / self.tabs.len().max(1) as f32 - 2.0).clamp(130.0, 230.0);
                        for (tid, tname) in &self.tabs {
                            let who = roster.get(tid);
                            let (status, color) = status_of(net, who);
                            let unread = net.chats.get(tid).map_or(0, |c| c.unread);
                            let on = *tid == id;
                            let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, TAB), egui::Sense::click());
                            let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.1);
                            let fill = if on { BODY } else { crate::theme::lerp_color(crate::theme::TOP(), egui::Color32::from_rgb(37, 43, 52), t) };
                            ui.painter().rect_filled(rect, egui::Rounding { nw: 3.0, ne: 3.0, sw: 0.0, se: 0.0 }, fill);
                            let a = egui::Rect::from_center_size(egui::pos2(rect.left() + 21.0, rect.center().y), egui::vec2(28.0, 28.0));
                            let url = who.and_then(|f| f.avatar_hash.as_ref()).map(|h| format!("https://avatars.fastly.steamstatic.com/{h}_medium.jpg")).unwrap_or_default();
                            crate::looks::face(ui, a, *tid, &url);
                            ui.painter().rect_stroke(a.expand(1.0), 2.0, egui::Stroke::new(1.5_f32, color));
                            crate::looks::frame(ui, a, *tid);
                            let x = egui::Rect::from_center_size(egui::pos2(rect.right() - 13.0, rect.center().y), egui::vec2(18.0, 18.0));
                            let line = |text: &str, font: egui::FontId, color: egui::Color32, y: f32| {
                                let mut j = egui::text::LayoutJob::simple_singleline(crate::richtext::fix(ui, text), font, color);
                                j.wrap = egui::text::TextWrapping::truncate_at_width(x.left() - rect.left() - 46.0);
                                let g = ui.painter().layout_job(j);
                                ui.painter().galley(egui::pos2(rect.left() + 42.0, y - g.size().y / 2.0), g, color);
                            };
                            line(tname, crate::theme::semibold(13.0), color, rect.center().y - 7.0);
                            line(&status, egui::FontId::proportional(11.0), color.gamma_multiply(0.75), rect.center().y + 8.0);
                            if resp.clicked() && !on {
                                switch = Some((*tid, tname.clone()));
                            }
                            resp.context_menu(|ui| {
                                crate::theme::menu_style(ui);
                                if crate::theme::menu_item(ui, tr!("Посмотреть профиль", "View profile")) {
                                    crate::storewin::ask(crate::storewin::UiReq::Person(*tid));
                                    crate::tray::show_main();
                                }
                                if crate::theme::menu_item(ui, tr!("Закрыть беседу", "Close conversation")) {
                                    close_tab = Some(*tid);
                                }
                            });
                            // The number of new messages gives its place to the cross under the mouse.
                            let xr = ui.interact(x, ui.id().with(("tab_x", *tid)), egui::Sense::click()).on_hover_text(tr!("Закрыть беседу", "Close conversation"));
                            if unread > 0 && !on && !resp.hovered() && !xr.hovered() {
                                ui.painter().circle_filled(x.center(), 8.0, crate::theme::ERROR);
                                ui.painter().text(x.center(), egui::Align2::CENTER_CENTER, unread.min(99), egui::FontId::proportional(10.5), egui::Color32::WHITE);
                            } else if resp.hovered() || xr.hovered() || on {
                                draw_cross(ui.painter(), x, if xr.hovered() { egui::Color32::WHITE } else { crate::theme::WEAK });
                            }
                            if xr.clicked() {
                                close_tab = Some(*tid);
                            }
                        }
                    });
                });
            });
        });
        if let Some((t, n)) = switch {
            self.switch_to(t, n);
        }
        if let Some(t) = close_tab {
            self.tabs.retain(|(x, _)| *x != t);
            self.drafts.remove(&t);
            if t == self.id {
                if self.tabs.is_empty() {
                    // The last conversation: the window goes too (the friends window looks at the tabs itself).
                    if crate::notify::chat_window_open() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    } else {
                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                    }
                } else if let Some((n, name)) = self.tabs.first().cloned() {
                    // The current one was closed - go to the first remaining (the closed draft is not kept).
                    self.input.clear();
                    self.switch_to(n, name);
                    // switch_to kept the (empty) text of the closed tab as its draft - not needed.
                    self.drafts.remove(&t);
                }
            }
        }
        // Search: closed by the magnifier or Esc, so no separate close button.
        if self.search_open {
            egui::TopBottomPanel::top("chat_search").frame(egui::Frame::none().fill(BODY).inner_margin(egui::Margin { left: 10.0, right: 10.0, top: 8.0, bottom: 4.0 })).show_separator_line(false).show_inside(ui, |ui| {
                let w = ui.available_width();
                let edit = crate::theme::search_field(ui, &mut self.search, tr!("Поиск в переписке", "Search the conversation"), w);
                if std::mem::take(&mut self.focus_search) {
                    edit.request_focus();
                }
            });
        }
        let query = self.search.trim().to_lowercase();
        // Conversation: messages grouped by sender (avatar, name, time), a separator between days.
        egui::CentralPanel::default().frame(egui::Frame::none().fill(BODY).inner_margin(egui::Margin::symmetric(10.0, 4.0))).show_inside(ui, |ui| {
            let out = egui::ScrollArea::vertical()
                .id_salt(("chat_lines", id))
                .stick_to_bottom(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if !conv.history_loaded && conv.error.is_none() {
                        ui.horizontal(|ui| {
                            crate::spin::spinner(ui);
                            ui.weak(tr!("Загружаю переписку...", "Loading the conversation..."));
                        });
                    }
                    if conv.history_loaded && conv.lines.is_empty() {
                        ui.add_space(20.0);
                        ui.vertical_centered(|ui| ui.weak(tr!("Переписки пока нет. Напишите первым.", "No messages yet. Write first.")));
                    }
                    // Older messages come by themselves at the top; the button is for a request that failed.
                    if conv.loading_older {
                        ui.vertical_centered(crate::spin::spinner);
                    } else if conv.more_history && self.older_from.is_some_and(|(n, _)| n == conv.lines.len()) {
                        ui.vertical_centered(|ui| {
                            if ui.button(tr!("Показать более ранние сообщения", "Show earlier messages")).clicked() {
                                let _ = tx.send(Cmd::OlderChat(id));
                            }
                        });
                    }
                    if !query.is_empty() {
                        let n = conv.lines.iter().filter(|l| l.text.to_lowercase().contains(&query)).count();
                        ui.weak(trf!("Найдено: {n} (среди загруженных {} сообщений)", "Found: {n} (among {} loaded messages)", conv.lines.len()));
                    }
                    let mut last_day = String::new();
                    let mut last: Option<(bool, u64)> = None;
                    for l in &conv.lines {
                        if !query.is_empty() && !l.text.to_lowercase().contains(&query) {
                            continue;
                        }
                        if l.text.trim().is_empty() {
                            continue; // empty ones (for example an effect the sender does not have) - not shown, as in Steam
                        }
                        let day = crate::fmt_day_long(l.time);
                        if day != last_day {
                            last_day = day.clone();
                            last = None;
                            day_line(ui, &day);
                        }
                        let who = if l.from_self { tr!("Вы", "You") } else { self.name.as_str() };
                        // New group: another sender or a break longer than 5 minutes.
                        let new_group = last.is_none_or(|(s, t)| s != l.from_self || l.time.saturating_sub(t) > 300);
                        last = Some((l.from_self, l.time));
                        let avatar = if l.from_self { my_avatar.as_ref() } else { friend_avatar.as_ref() };
                        // Names as in the Steam chat: own one light blue, the friend in the color of their status.
                        let color = if l.from_self { crate::theme::ONLINE } else { status_color };
                        // Message right-click menu: register the area from the previous frame BEFORE
                        // the contents so that links and spoilers inside are still clickable.
                        let msg_key = egui::Id::new(("chat_msg", id, l.time, l.ordinal, l.text.len()));
                        if let Some(rect) = ui.data(|d| d.get_temp::<egui::Rect>(msg_key)) {
                            let r = ui.interact(rect, msg_key, egui::Sense::click());
                            // The row under the mouse is lit and shows its time, as in Steam.
                            if r.contains_pointer() || r.context_menu_opened() {
                                ui.painter().rect_filled(rect.expand2(egui::vec2(6.0, 1.0)), 2.0, egui::Color32::from_white_alpha(7));
                                if !new_group {
                                    ui.painter().text(rect.left_top() + egui::vec2(16.0, 9.0), egui::Align2::CENTER_CENTER, crate::fmt_time(l.time), egui::FontId::proportional(10.0), crate::theme::DIM);
                                }
                            }
                            r.context_menu(|ui| {
                                crate::theme::menu_style(ui);
                                if ui.button(tr!("Ответить", "Reply")).clicked() {
                                    let author = if l.from_self && !my_name.is_empty() { my_name.as_str() } else { who };
                                    self.reply = Some((author.to_string(), chatfmt::preview(&l.text).0));
                                    self.focus_input = true;
                                    ui.close_menu();
                                }
                                if ui.button(tr!("Копировать текст", "Copy text")).clicked() {
                                    ui.ctx().copy_text(chatfmt::copy_text(&l.text));
                                    ui.close_menu();
                                }
                                // Reactions: own Steam emoticons (needs the message number - history messages have it).
                                let mine = net.emoticons.as_ref().map(|e| e.0.clone()).unwrap_or_default();
                                if l.ordinal > 0 || l.time > 0 {
                                    ui.menu_button(tr!("Реакция", "Reaction"), |ui| {
                                        crate::theme::menu_style(ui);
                                        if mine.is_empty() {
                                            ui.weak(tr!("Нет своих смайликов Steam", "You have no Steam emoticons"));
                                            if net.emoticons.is_none() && !self.emoticons_requested {
                                                self.emoticons_requested = true;
                                                let _ = tx.send(Cmd::LoadEmoticons);
                                            }
                                        }
                                        ui.horizontal_wrapped(|ui| {
                                            ui.set_max_width(260.0);
                                            for e in mine.iter().take(60) {
                                                let url = format!("https://community.fastly.steamstatic.com/economy/emoticonlarge/{e}");
                                                if ui.add(egui::ImageButton::new(egui::Image::new(url).fit_to_exact_size(egui::vec2(22.0, 22.0)))).on_hover_text(e).clicked() {
                                                    let _ = tx.send(Cmd::ChatReaction { friend: id, time: l.time as u32, ordinal: l.ordinal, kind: 1, name: e.clone(), add: true });
                                                    ui.close_menu();
                                                }
                                            }
                                        });
                                    });
                                }
                            });
                        }
                        let msg_resp = ui.horizontal_top(|ui| {
                            // Message text does not capture the right click (message menu); copy via the menu.
                            ui.style_mut().interaction.selectable_labels = false;
                            let (ar, _) = ui.allocate_exact_size(egui::vec2(32.0, if new_group { 32.0 } else { 1.0 }), egui::Sense::hover());
                            if new_group {
                                let who = if l.from_self { net.my_id.unwrap_or(0) } else { self.id };
                                crate::looks::person(ui, ar, who, avatar.map_or("", |u| u.as_str()));
                                let face = ui.interact(ar, msg_key.with("face"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                                if face.on_hover_text(tr!("Посмотреть профиль", "View profile")).clicked() {
                                    crate::storewin::ask(crate::storewin::UiReq::Person(who));
                                    crate::tray::show_main();
                                }
                            }
                            ui.vertical(|ui| {
                                if new_group {
                                    ui.horizontal(|ui| {
                                        let name = if l.from_self && !my_name.is_empty() { my_name.as_str() } else { who };
                                        ui.label(egui::RichText::new(crate::richtext::fix(ui, name)).font(crate::theme::semibold(13.0)).color(color));
                                        ui.label(egui::RichText::new(crate::fmt_time(l.time)).size(10.5).color(crate::theme::DIM));
                                    });
                                }
                                ui.horizontal_wrapped(|ui| {
                                    if self.parsed.len() > 3000 {
                                        self.parsed.clear();
                                    }
                                    let segs = self.parsed.entry(l.text.clone()).or_insert_with(|| chatfmt::parse(&l.text)).clone();
                                    let emote = chatfmt::emote_size(&segs);
                                    for seg in segs {
                                        if let chatfmt::Seg::Invite { app, lobby, connect } = &seg {
                                            invite_card(ui, net, self.id, who, l.from_self, *app, *lobby, connect);
                                            continue;
                                        }
                                        crate::draw_seg(ui, seg, &mut self.anims, who, emote);
                                    }
                                });
                                // Reactions under a message: icon and count; click - add/remove own.
                                if !l.reactions.is_empty() {
                                    let me = net.my_id.map(|m| (m & 0xFFFF_FFFF) as u32).unwrap_or(0);
                                    ui.horizontal_wrapped(|ui| {
                                        for (kind, name, who_ids) in &l.reactions {
                                            let mine = who_ids.contains(&me);
                                            let url = if *kind == 2 {
                                                format!("https://community.fastly.steamstatic.com/economy/sticker/{}", name.replace(' ', "%20"))
                                            } else {
                                                format!("https://community.fastly.steamstatic.com/economy/emoticonlarge/{name}")
                                            };
                                            let fill = if mine { egui::Color32::from_rgb(40, 70, 100) } else { crate::theme::CARD() };
                                            let r = egui::Frame::none().fill(fill).rounding(8.0).inner_margin(egui::Margin::symmetric(5.0, 1.0)).show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.add(egui::Image::new(url).fit_to_exact_size(egui::vec2(16.0, 16.0)));
                                                    ui.label(egui::RichText::new(who_ids.len().to_string()).size(11.5));
                                                });
                                            });
                                            let r = r.response.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if mine {
                                                trf!("{name}: ваша реакция, щелчок - убрать", "{name}: your reaction, click to remove")
                                            } else {
                                                trf!("{name}: щелчок - поставить такую же", "{name}: click to add the same")
                                            });
                                            if r.clicked() {
                                                let _ = tx.send(Cmd::ChatReaction {
                                                    friend: id,
                                                    time: l.time as u32,
                                                    ordinal: l.ordinal,
                                                    kind: *kind,
                                                    name: name.clone(),
                                                    add: !mine,
                                                });
                                            }
                                        }
                                    });
                                }
                            });
                        });
                        ui.data_mut(|d| d.insert_temp(msg_key, msg_resp.response.rect));
                        if new_group {
                            ui.add_space(2.0);
                        }
                    }
                });
            // At the top of the loaded part: ask for older messages; when they come, stay at the same line.
            let n = conv.lines.len();
            match self.older_from {
                Some((was, h)) if n > was && !conv.loading_older => {
                    let mut st = out.state;
                    st.offset.y += out.content_size.y - h;
                    st.store(ui.ctx(), out.id);
                    self.older_from = None;
                    ui.ctx().request_repaint();
                }
                None if conv.history_loaded && conv.more_history && !conv.loading_older && query.is_empty() && out.state.offset.y < 30.0 => {
                    self.older_from = Some((n, out.content_size.y));
                    let _ = tx.send(Cmd::OlderChat(id));
                }
                _ => {}
            }
        });

        // Ctrl+V with an image in the clipboard. egui reports a paste only for text,
        // so the V key is checked via Windows (the frame repaints on every key press).
        let v_down = crate::key_v_down();
        if v_down && !self.v_was_down && ctx.input(|i| i.modifiers.command && i.focused) {
            match crate::clipboard_image_file() {
                Ok(Some(path)) => send_image = Some(path),
                Ok(None) => {} // the clipboard has text - the input field pastes it itself
                Err(e) => {
                    if let Some(c) = std::sync::Arc::make_mut(&mut shared.locked().chats).get_mut(&id) {
                        c.error = Some(e);
                    }
                }
            }
        }
        self.v_was_down = v_down;
        // A file dragged into the chat window is sent as an image.
        if let Some(path) = ctx.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone())) {
            send_image = Some(path);
        }
        // Room effect: a fresh one (no older than 20 s) from the conversation or "show again".
        let now = crate::util::unix_now();
        if let Some(l) = conv.lines.iter().rev().take(5).find(|l| l.text.contains("[roomeffect")) {
            if l.time > self.effect_seen && now.saturating_sub(l.time) <= 20 {
                self.effect_seen = l.time;
                if let Some(chatfmt::Seg::RoomEffect(kind)) =
                    chatfmt::parse(&l.text).into_iter().find(|s| matches!(s, chatfmt::Seg::RoomEffect(_)))
                {
                    // Without animations (setting) the effect does not start by itself; "Replay effect" works.
                    if crate::imgload::animations() && ROOM_EFFECTS.load(Ordering::Relaxed) {
                        self.effect = crate::effects::Effect::new(&kind);
                    }
                }
            }
        }
        if let Some(kind) = crate::effects::take_replay() {
            self.effect = crate::effects::Effect::new(&kind);
        }
        if self.effect.as_mut().is_some_and(|e| !e.draw(ctx)) {
            self.effect = None;
        }
        if let Some(text) = send {
            let _ = tx.send(Cmd::SendChat { to: id, text });
        }
        if let Some(path) = send_image {
            let _ = tx.send(Cmd::SendImage { to: id, path });
        }
    }

    /// Emoticon and sticker panel. An emoticon is inserted into the input as :name:,
    /// a sticker is sent right away (returns the message text).
    fn picker(&mut self, ui: &mut egui::Ui, net: &NetState) -> Option<String> {
        let mut send = None;
        ui.set_width(ui.available_width());
        // Tabs as in Steam: pictures, the open one with a blue line under it.
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let icons: [(&str, crate::theme::Icon); 4] = [
                (tr!("Недавние", "Recent"), crate::theme::icon_clock),
                (tr!("Смайлики", "Emoticons"), draw_smiley),
                (tr!("Стикеры", "Stickers"), draw_sticker),
                (tr!("Эффекты", "Effects"), crate::theme::icon_star),
            ];
            for (i, (label, icon)) in icons.into_iter().enumerate() {
                let on = self.picker_tab == i as u8;
                let (r, resp) = ui.allocate_exact_size(egui::vec2(46.0, 30.0), egui::Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(label);
                let c = if on || resp.hovered() { egui::Color32::WHITE } else { crate::theme::WEAK };
                icon(ui.painter(), egui::Rect::from_center_size(r.center(), egui::vec2(16.0, 16.0)), c);
                if on {
                    ui.painter().rect_filled(r.with_min_y(r.bottom() - 2.0), 0.0, crate::theme::ACCENT());
                }
                if resp.clicked() {
                    self.picker_tab = i as u8;
                    self.picker_find.clear();
                }
            }
        });
        ui.add_space(6.0);
        let title = [tr!("Недавние", "Recent"), tr!("Смайлики", "Emoticons"), tr!("Стикеры", "Stickers"), tr!("Эффекты", "Effects")][self.picker_tab.min(3) as usize];
        crate::theme::caps_title(ui, title, None);
        ui.add_space(2.0);
        const HIGH: f32 = 176.0;
        let Some((emoticons, stickers)) = &net.emoticons else {
            ui.horizontal(|ui| {
                ui.set_min_height(HIGH);
                crate::spin::spinner(ui);
                ui.weak(tr!("Загружаю ваши смайлики и стикеры...", "Loading your emoticons and stickers..."));
            });
            return None;
        };
        let find = self.picker_find.trim().to_lowercase();
        let hit = |name: &str| find.is_empty() || name.to_lowercase().contains(&find) || chatfmt::readable_name(name).to_lowercase().contains(&find);
        let mut emoticon = None;
        let mut sticker = None;
        egui::ScrollArea::vertical().id_salt(("picker", self.picker_tab)).min_scrolled_height(HIGH).max_height(HIGH).auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                let mut emoticon_tile = |ui: &mut egui::Ui, name: &str| {
                    if picker_tile(ui, chatfmt::emoticon_url(name), 30.0, &format!(":{name}:")).clicked() {
                        emoticon = Some(name.to_string());
                    }
                };
                let mut sticker_tile = |ui: &mut egui::Ui, name: &str, size: f32| {
                    let shown = chatfmt::readable_name(name);
                    if picker_tile(ui, chatfmt::sticker_url(name), size, &trf!("{shown} - отправить", "{shown} - send")).clicked() {
                        sticker = Some(name.to_string());
                    }
                };
                match self.picker_tab {
                    0 => {
                        // Only what this account has: the list is common for all accounts.
                        let recent = RECENT.locked().clone().unwrap_or_default();
                        let mut any = false;
                        for (kind, name) in recent.iter().filter_map(|x| x.split_once(':')) {
                            if kind == "e" && emoticons.iter().any(|e| e == name) {
                                any = true;
                                emoticon_tile(ui, name);
                            }
                        }
                        for (kind, name) in recent.iter().filter_map(|x| x.split_once(':')) {
                            if kind == "s" && stickers.iter().any(|e| e == name) {
                                any = true;
                                sticker_tile(ui, name, 56.0);
                            }
                        }
                        if !any {
                            ui.weak(tr!("Здесь появятся смайлики и стикеры, которые вы отправляли.", "The emoticons and stickers you have sent will appear here."));
                        }
                    }
                    1 => {
                        if emoticons.is_empty() {
                            ui.weak(tr!("У вас нет смайликов Steam.", "You have no Steam emoticons."));
                        }
                        for name in emoticons.iter().filter(|n| hit(n)) {
                            emoticon_tile(ui, name);
                        }
                    }
                    2 => {
                        if stickers.is_empty() {
                            ui.weak(tr!("У вас нет стикеров (или инвентарь Steam недоступен).", "You have no stickers (or the Steam inventory is unavailable)."));
                        }
                        for name in stickers.iter().filter(|n| hit(n)) {
                            sticker_tile(ui, name, 72.0);
                        }
                    }
                    _ => {
                        // Only purchased effects (from the Steam inventory; reread when the tab is opened).
                        let Some(list) = net.chat_effects.clone() else {
                            crate::spin::spinner(ui);
                            ui.weak(tr!("Загружаю ваши эффекты...", "Loading your effects..."));
                            return;
                        };
                        if list.is_empty() {
                            ui.vertical(|ui| {
                                ui.weak(tr!("У вас нет эффектов комнаты. Их получают за очки в магазине очков Steam.", "You have no room effects. They are bought for points in the Steam Points Shop."));
                                if ui.link(tr!("Магазин очков", "Points Shop")).clicked() {
                                    crate::storewin::ask(crate::storewin::UiReq::Points(12));
                                    crate::tray::show_main();
                                }
                            });
                        }
                        // Icon failed to load (network error) - forget the error once so egui tries again.
                        if !self.icons_retried {
                            self.icons_retried = true;
                            for name in &list {
                                let url = crate::effects::icon_url(name);
                                if ui.ctx().try_load_texture(&url, Default::default(), Default::default()).is_err() {
                                    ui.ctx().forget_image(&url);
                                }
                            }
                        }
                        for name in &list {
                            let tip = trf!("{} - отправить", "{} - send", crate::effects::short_name(name));
                            if picker_tile(ui, crate::effects::icon_url(name), 48.0, &tip).clicked() {
                                // As in the Steam client: the /roomeffect command, the server turns it into [roomeffect].
                                send = Some(format!("/roomeffect {name}"));
                                self.picker_open = false;
                            }
                        }
                    }
                }
            });
        });
        if let Some(name) = emoticon {
            if !self.input.is_empty() && !self.input.ends_with(char::is_whitespace) {
                self.input.push(' ');
            }
            self.input.push_str(&format!(":{name}: "));
            self.focus_input = true;
            used(format!("e:{name}"));
        }
        if let Some(name) = sticker {
            // A sticker is sent with the /sticker command: the server turns it into [sticker type=...].
            // The server strips a ready-made [sticker] tag (the recipient sees an empty message).
            send = Some(format!("/sticker {name}"));
            self.picker_open = false;
            used(format!("s:{name}"));
        }
        if matches!(self.picker_tab, 1 | 2) {
            ui.add_space(6.0);
            let w = ui.available_width();
            crate::theme::search_field(ui, &mut self.picker_find, tr!("Поиск", "Search"), w);
        }
        send
    }
}

#[cfg(test)]
mod history_live {
    /// Live test (read only): loading older messages. Prints numbers only.
    #[test]
    #[ignore]
    fn older_history_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let friends = crate::net::livetests::live::friends(&c).await;
            for f in friends.iter() {
                let (first, more) = c.chat_history(f.steam_id, 50, None).await.unwrap();
                if first.len() < 50 || !more {
                    continue;
                }
                let oldest = first.iter().min_by_key(|m| (m.timestamp, m.ordinal)).unwrap();
                let (older, more2) = c.chat_history(f.steam_id, 50, Some((oldest.timestamp, oldest.ordinal))).await.unwrap();
                let newest_older = older.iter().map(|m| (m.timestamp, m.ordinal)).max();
                println!("first batch {}, more {}, next {} (all older: {}), more {}", first.len(), more, older.len(), newest_older.is_some_and(|n| n < (oldest.timestamp, oldest.ordinal)), more2);
                assert!(!older.is_empty());
                return;
            }
            println!("no conversation longer than 50 messages");
        });
    }
}

/// An invitation into a game, as the card of Steam's chat: the picture, who invites where, "Play". It works
/// while the friend is in that game; later only the words stay.
#[allow(clippy::too_many_arguments)]
fn invite_card(ui: &mut egui::Ui, net: &NetState, friend: u64, who: &str, own: bool, app: u32, lobby: u64, connect: &str) {
    use crate::util::Shared as _;
    let there = net.roster.reading().get(&friend).and_then(|f| f.game_app_id) == Some(app);
    let name = net.app_names.get(&app).cloned().or_else(|| net.owned.iter().find(|g| g.app_id == app).map(|g| g.name.clone())).unwrap_or_else(|| trf!("игра {app}", "game {app}"));
    let name = crate::richtext::fix(ui, &name);
    if own || !there {
        let t = if own { trf!("Вы приглашаете в игру «{name}»", "You invited your friend to play {name}") } else { trf!("{who}: приглашение в игру «{name}»", "{who} invited you to play {name}") };
        ui.label(egui::RichText::new(t).size(12.5).italics().color(crate::theme::WEAK));
        return;
    }
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(330.0), 66.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 4.0, crate::theme::CARD());
    ui.painter().rect_filled(r.with_max_x(r.left() + 3.0), 2.0, crate::theme::PLAY);
    let pic = egui::Rect::from_min_size(r.min + egui::vec2(11.0, 10.0), egui::vec2(99.0, 46.0));
    crate::theme::game_pic(ui, pic, &format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{app}/header.jpg"), &name);
    let button = egui::Rect::from_min_size(egui::pos2(r.right() - 78.0, r.center().y - 14.0), egui::vec2(68.0, 28.0));
    let x = pic.right() + 10.0;
    let w = button.left() - x - 8.0;
    let top = crate::theme::fit_line(ui, tr!("Зовет вас в игру", "Invites you to play"), egui::FontId::proportional(11.5), crate::theme::WEAK, w);
    let line = crate::theme::fit_line(ui, &name, crate::theme::semibold(13.5), crate::theme::PLAY_TEXT, w);
    ui.painter().galley(egui::pos2(x, r.top() + 15.0), top, crate::theme::WEAK);
    ui.painter().galley(egui::pos2(x, r.top() + 31.0), line, crate::theme::PLAY_TEXT);
    let q = ui.interact(button, ui.id().with(("invite", app, lobby, connect)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let c = if q.hovered() { crate::theme::lerp_color(crate::theme::PLAY, egui::Color32::WHITE, 0.15) } else { crate::theme::PLAY };
    ui.painter().rect_filled(button, 3.0, c);
    ui.painter().text(button.center(), egui::Align2::CENTER_CENTER, tr!("Играть", "Play"), crate::theme::semibold(13.0), egui::Color32::WHITE);
    if q.clicked() {
        crate::storewin::ask(crate::storewin::UiReq::Join(app, crate::joingame::accept_url(app, friend, lobby, connect)));
    }
}

/// Height of the message field with one line in it.
const FIELD_H: f32 = 34.0;

/// The message field with the send button inside it, as in Steam: Enter sends, Shift+Enter starts a new
/// line, the field grows with the text. Returns its response (with the place of the whole field) and
/// whether the text is to be sent.
pub fn input_field(ui: &mut egui::Ui, text: &mut String, width: f32, focus: bool) -> (egui::Response, bool) {
    let mut enter = false;
    let mut edit = None;
    let field = egui::Frame::none()
        .fill(crate::theme::CARD())
        .rounding(3.0)
        .inner_margin(egui::Margin { left: 10.0, right: 36.0, top: 0.0, bottom: 0.0 })
        .show(ui, |ui| {
            ui.set_width(width - 46.0);
            ui.set_min_height(FIELD_H);
            let pad = ((FIELD_H - ui.text_style_height(&egui::TextStyle::Body)) / 2.0).floor();
            egui::ScrollArea::vertical().id_salt("chat_edit").min_scrolled_height(FIELD_H).max_height(112.0).show(ui, |ui| {
                let e = ui.add(
                    egui::TextEdit::multiline(text)
                        .frame(false)
                        .margin(egui::Margin::symmetric(0.0, pad))
                        .hint_text(tr!("Сообщение", "Message"))
                        .desired_rows(1)
                        .return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter))
                        .desired_width(ui.available_width()),
                );
                if focus {
                    e.request_focus();
                }
                enter = e.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                edit = Some(e);
            });
        })
        .response
        .rect;
    let has_text = !text.trim().is_empty();
    let at = egui::Rect::from_min_size(egui::pos2(field.right() - 33.0, field.bottom() - FIELD_H), egui::vec2(32.0, FIELD_H));
    let button = ui.interact(at, ui.id().with("send"), egui::Sense::click()).on_hover_text(tr!("Отправить (Enter), новая строка - Shift+Enter", "Send (Enter), new line - Shift+Enter"));
    let color = match (has_text, button.hovered()) {
        (true, true) => egui::Color32::WHITE,
        (true, false) => crate::theme::ACCENT(),
        _ => crate::theme::DIM,
    };
    draw_send(ui.painter(), at, color);
    let clicked = if has_text { button.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() } else { false };
    let mut edit = edit.expect("input field drawn");
    let go = has_text && (enter || clicked);
    if go {
        edit.request_focus();
    }
    edit.rect = field;
    (edit, go)
}

/// The day of the messages below it: the date between two thin lines.
pub fn day_line(ui: &mut egui::Ui, day: &str) {
    ui.add_space(8.0);
    let r = ui.vertical_centered(|ui| ui.label(egui::RichText::new(day).size(11.0).color(crate::theme::DIM))).inner.rect;
    let full = ui.max_rect();
    let line = egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(103, 112, 123, 60));
    ui.painter().hline(full.left() + 8.0..=r.left() - 10.0, r.center().y, line);
    ui.painter().hline(r.right() + 10.0..=full.right() - 8.0, r.center().y, line);
    ui.add_space(4.0);
}

/// Background of the messages.
pub const BODY: egui::Color32 = egui::Color32::from_rgb(30, 35, 42);

/// What a friend does now, with the color of it.
fn status_of(net: &NetState, f: Option<&steam::steam_client::Friend>) -> (String, egui::Color32) {
    let Some(f) = f else { return (String::new(), crate::theme::OFFLINE) };
    if let Some(game) = net.friend_game(f) {
        return (game, crate::theme::IN_GAME);
    }
    match f.persona_state.unwrap_or(0) {
        0 => (tr!("не в сети", "Offline").into(), crate::theme::OFFLINE),
        2 => (tr!("не беспокоить", "do not disturb").into(), crate::theme::ERROR),
        3 | 4 => (tr!("отошел", "away").into(), crate::theme::ONLINE.gamma_multiply(0.8)),
        _ => (tr!("в сети", "Online").into(), crate::theme::ONLINE),
    }
}

/// A sticker: a rounded sheet with a turned corner.
fn draw_sticker(p: &egui::Painter, r: egui::Rect, color: egui::Color32) {
    let b = egui::Rect::from_center_size(r.center(), egui::vec2(14.0, 14.0));
    let s = egui::Stroke::new(1.5_f32, color);
    let fold = 5.5;
    let (x, y) = (b.right(), b.bottom());
    p.add(egui::Shape::closed_line(vec![b.left_top(), b.right_top(), egui::pos2(x, y - fold), egui::pos2(x - fold, y), b.left_bottom()], s));
    p.add(egui::Shape::line(vec![egui::pos2(x, y - fold), egui::pos2(x - fold, y - fold), egui::pos2(x - fold, y)], s));
}

/// A person with a plus.
fn draw_add_person(p: &egui::Painter, r: egui::Rect, color: egui::Color32) {
    crate::theme::icon_person(p, egui::Rect::from_center_size(r.center() + egui::vec2(-3.0, 0.0), egui::vec2(14.0, 14.0)), color);
    let c = r.center() + egui::vec2(8.0, -2.0);
    let s = egui::Stroke::new(1.5_f32, color);
    p.hline(c.x - 3.5..=c.x + 3.5, c.y, s);
    p.vline(c.x, c.y - 3.5..=c.y + 3.5, s);
}

/// Magnifier icon (drawn with lines, no font).
fn draw_magnifier(p: &egui::Painter, r: egui::Rect, color: egui::Color32) {
    let c = r.center() + egui::vec2(-2.0, -2.0);
    let s = egui::Stroke::new(1.6_f32, color);
    p.circle_stroke(c, 5.0, s);
    p.line_segment([c + egui::vec2(3.6, 3.6), c + egui::vec2(8.0, 8.0)], egui::Stroke::new(2.0_f32, color));
}

/// Flat icon button of the chat: no frame, a soft background on hover, accent background when active.
fn icon_button(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    active: bool,
    tip: &str,
    draw: impl FnOnce(&egui::Painter, egui::Rect, egui::Color32),
) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip);
    let p = ui.painter();
    if active {
        p.rect_filled(r, 4.0, egui::Color32::from_rgb(38, 72, 104));
    } else if resp.hovered() {
        p.rect_filled(r, 4.0, egui::Color32::from_rgb(52, 60, 72));
    }
    let color = if active || resp.hovered() { egui::Color32::WHITE } else { crate::theme::WEAK };
    draw(p, r, color);
    resp
}

/// Smiley icon: a circle, two eyes and a smile.
fn draw_smiley(p: &egui::Painter, r: egui::Rect, color: egui::Color32) {
    let c = r.center();
    let s = egui::Stroke::new(1.5_f32, color);
    p.circle_stroke(c, 7.5, s);
    p.circle_filled(c + egui::vec2(-2.6, -2.0), 1.1, color);
    p.circle_filled(c + egui::vec2(2.6, -2.0), 1.1, color);
    let smile: Vec<egui::Pos2> = (0..=8)
        .map(|i| {
            let a = std::f32::consts::PI * (0.15 + 0.7 * i as f32 / 8.0);
            c + egui::vec2(a.cos() * 4.2, a.sin() * 4.2)
        })
        .collect();
    p.add(egui::Shape::line(smile, s));
}

/// Picture icon: a frame with a sun and a mountain.
fn draw_picture(p: &egui::Painter, r: egui::Rect, color: egui::Color32) {
    let b = egui::Rect::from_center_size(r.center(), egui::vec2(16.0, 13.0));
    let s = egui::Stroke::new(1.5_f32, color);
    p.rect_stroke(b, 2.0, s);
    p.circle_filled(b.left_top() + egui::vec2(5.0, 4.5), 1.6, color);
    p.add(egui::Shape::line(
        vec![
            b.left_bottom() + egui::vec2(2.0, -2.0),
            b.left_bottom() + egui::vec2(6.5, -6.5),
            b.left_bottom() + egui::vec2(9.5, -3.5),
            b.left_bottom() + egui::vec2(11.5, -5.5),
            b.left_bottom() + egui::vec2(14.0, -2.0),
        ],
        s,
    ));
}

/// Send icon: a paper plane pointing right.
fn draw_send(p: &egui::Painter, r: egui::Rect, color: egui::Color32) {
    let c = r.center();
    let pts = vec![c + egui::vec2(-7.0, -6.5), c + egui::vec2(8.0, 0.0), c + egui::vec2(-7.0, 6.5), c + egui::vec2(-4.0, 0.0)];
    p.add(egui::Shape::convex_polygon(pts, color, egui::Stroke::NONE));
}

/// Cross icon (close, cancel).
fn draw_cross(p: &egui::Painter, r: egui::Rect, color: egui::Color32) {
    let c = r.center();
    let s = egui::Stroke::new(1.5_f32, color);
    let d = 3.5;
    p.line_segment([c + egui::vec2(-d, -d), c + egui::vec2(d, d)], s);
    p.line_segment([c + egui::vec2(-d, d), c + egui::vec2(d, -d)], s);
}

/// A picker tile: the picture with a soft background on hover, no button frame.
fn picker_tile(ui: &mut egui::Ui, url: String, size: f32, tip: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(size + 8.0, size + 8.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip);
    let fill = if resp.hovered() { egui::Color32::from_rgb(58, 68, 82) } else { crate::theme::CARD() };
    ui.painter().rect_filled(r, 5.0, fill);
    // The chat window redraws only on input: while the picture is still loading, look again soon.
    if matches!(ui.ctx().try_load_texture(&url, Default::default(), Default::default()), Ok(egui::load::TexturePoll::Pending { .. })) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
    }
    egui::Image::new(url).fit_to_exact_size(egui::vec2(size, size)).paint_at(ui, egui::Rect::from_center_size(r.center(), egui::vec2(size, size)));
    resp
}
