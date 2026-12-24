//! "Community -> Broadcasts": watching a live broadcast inside the program, as in Steam: the video over
//! the page, the chat at its right, who and what under it. The video itself is played by trailer.rs.

use crate::net::{Cmd, NetState};
use crate::store::group_digits;
use crate::util::Locked as _;
use crate::{theme, LauncherApp, View};
use eframe::egui::{self, Color32};
use serde_json::Value;
use steam::steam_client::SteamClient;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const SITE: &str = "https://steamcommunity.com/broadcast";
/// Lines of the chat kept on the page, as on Steam's.
const LINES: usize = 150;
/// The page is gone for so long: Steam is told nothing more, the chat is not read.
const GONE: Duration = Duration::from_secs(20);

#[derive(Clone, PartialEq, Debug)]
pub enum State {
    /// Steam is asked for the broadcast; what it waits for.
    Wait(String),
    /// The address of the stream.
    Ready(String),
    Over(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub steamid: u64,
    pub name: String,
    pub text: String,
    /// The person plays the same game now.
    pub in_game: bool,
}

struct Watch {
    /// Another broadcast was opened: the task of the former one stops.
    turn: u64,
    id: u64,
    state: State,
    broadcast: String,
    title: String,
    appid: u32,
    game: String,
    viewers: u64,
    chat_id: String,
    /// Why the account cannot write here (does not own the game...).
    blocked: Option<String>,
    lines: Vec<Line>,
    seen: Option<Instant>,
    /// The task works.
    running: bool,
}

static WATCH: Mutex<Watch> = Mutex::new(Watch {
    turn: 0,
    id: 0,
    state: State::Wait(String::new()),
    broadcast: String::new(),
    title: String::new(),
    appid: 0,
    game: String::new(),
    viewers: 0,
    chat_id: String::new(),
    blocked: None,
    lines: Vec::new(),
    seen: None,
    running: false,
});

#[derive(Default)]
pub struct BroadcastUi {
    pub id: u64,
    /// The name known from the list the broadcast was opened from.
    pub name: String,
    draft: String,
    anims: crate::anim::Cache,
    hide_chat: bool,
}

pub fn page_url(id: u64) -> String {
    format!("{SITE}/watch/{id}")
}

/// Steam gives numbers now as numbers, now as text.
fn text(v: &Value, key: &str) -> String {
    match &v[key] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// What to do after an answer of "getbroadcastmpd".
#[derive(Debug, PartialEq)]
enum Answer {
    Ready { url: String, broadcast: String, viewer: String, beat: u64 },
    /// Ask again after so many seconds; the text for the page.
    Again(u64, String),
    No(String),
}

fn answer(v: &Value) -> Answer {
    let retry = v["retry"].as_u64().map_or(5, |ms| (ms / 1000).clamp(2, 60));
    match v["success"].as_str().unwrap_or("") {
        "ready" => match text(v, "hls_url") {
            url if url.starts_with("https://") => {
                Answer::Ready { url, broadcast: text(v, "broadcastid"), viewer: text(v, "viewertoken"), beat: v["heartbeat_interval"].as_u64().unwrap_or(30).clamp(10, 300) }
            }
            _ => Answer::No(tr!("Steam не дал адрес трансляции.", "Steam gave no address of the broadcast.").into()),
        },
        "waiting" => Answer::Again(retry, tr!("Ждем разрешения на просмотр...", "Waiting for permission to watch...").into()),
        "waiting_for_start" => Answer::Again(retry, tr!("Трансляция скоро начнется...", "The broadcast is about to start...").into()),
        "waiting_for_reconnect" => Answer::Again(retry, tr!("Связь с трансляцией потеряна, ждем...", "The broadcast lost its connection, waiting...").into()),
        "end" => Answer::No(tr!("Трансляция закончилась.", "The broadcast has ended.").into()),
        "unavailable" => Answer::No(tr!("Трансляция недоступна.", "The broadcast is not available.").into()),
        "too_many_broadcasts" => Answer::No(tr!("Вы уже смотрите слишком много трансляций.", "You are watching too many broadcasts already.").into()),
        "user_restricted" => Answer::No(tr!("Аккаунту нельзя смотреть эту трансляцию.", "This account cannot watch this broadcast.").into()),
        "system_not_supported" => Answer::No(tr!("Компьютер ведущего не поддерживает трансляции.", "The computer of the broadcaster does not support broadcasting.").into()),
        other => {
            crate::errlog::write("broadcast", &format!("getbroadcastmpd: {other} {}", text(v, "eresult")));
            Answer::No(tr!("Трансляция не открылась.", "The broadcast did not open.").into())
        }
    }
}

/// New messages, the number for the next request, how long to wait for the first one (ms).
fn chat_part(v: &Value) -> (Vec<Line>, Vec<u64>, u64, Option<u64>) {
    let list = |k: &str| v[k].as_array().map(Vec::as_slice).unwrap_or_default();
    let lines = list("messages")
        .iter()
        .map(|m| Line { steamid: text(m, "steamid").parse().unwrap_or(0), name: text(m, "persona_name"), text: text(m, "msg").lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n"), in_game: m["in_game"].as_bool().unwrap_or(false) })
        .filter(|l| !l.text.trim().is_empty())
        .collect();
    let gone = list("remove_msgs").iter().filter_map(|m| text(m, "steamid").parse().ok()).collect();
    (lines, gone, v["next_request"].as_u64().unwrap_or(0), v["initial_delay"].as_u64())
}

/// Writes to the page while the same broadcast is open and somebody looks at it.
fn set(turn: u64, f: impl FnOnce(&mut Watch)) -> bool {
    let mut w = WATCH.locked();
    let here = w.turn == turn && !crate::net::stale_task() && w.seen.is_some_and(|t| t.elapsed() < GONE);
    if here {
        f(&mut w);
    } else if w.turn == turn {
        w.running = false;
    }
    here
}

/// Follows one broadcast until its page is closed: the address of the stream, who watches it, the chat, and
/// the sign to Steam that it is still being watched.
pub async fn watch(client: SteamClient, ctx: egui::Context, turn: u64, id: u64) {
    let say = |state: State| {
        let here = set(turn, |w| w.state = state);
        ctx.request_repaint();
        here
    };
    let web = match crate::webapi::web_session(&client).await {
        Ok(w) => w,
        Err(e) => {
            say(State::Over(e));
            set(turn, |w| w.running = false);
            return;
        }
    };
    let json = |url: String| {
        let web = &web;
        async move { web.get_text(&url).await.map_err(|e| format!("{e:#}")).and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string())) }
    };
    let started = Instant::now();
    let (broadcast, viewer, beat) = loop {
        let got = json(format!("{SITE}/getbroadcastmpd/?steamid={id}&broadcastid=0&viewertoken=0&watchlocation=5")).await;
        match got.map(|v| answer(&v)) {
            Ok(Answer::Ready { url, broadcast, viewer, beat }) => {
                set(turn, |w| w.broadcast = broadcast.clone());
                if !say(State::Ready(url)) {
                    return;
                }
                break (broadcast, viewer, beat);
            }
            Ok(Answer::Again(secs, why)) if started.elapsed() < Duration::from_secs(90) => {
                if !say(State::Wait(why)) {
                    return;
                }
                tokio::time::sleep(Duration::from_secs(secs)).await;
            }
            Ok(Answer::No(why)) | Ok(Answer::Again(_, why)) | Err(why) => {
                say(State::Over(why));
                set(turn, |w| w.running = false);
                return;
            }
        }
    };
    let (mut info_at, mut beat_at, mut chat_at) = (Instant::now(), Instant::now() + Duration::from_secs(beat), Instant::now());
    let (mut address, mut next, mut fails) = (String::new(), 0u64, 0u64);
    loop {
        if !set(turn, |_| {}) {
            return;
        }
        let now = Instant::now();
        if info_at <= now {
            info_at = now + Duration::from_secs(60);
            if let Ok(v) = json(format!("{SITE}/getbroadcastinfo/?steamid={id}&broadcastid={broadcast}&location=5")).await {
                set(turn, |w| {
                    w.title = text(&v, "title");
                    w.game = text(&v, "app_title");
                    w.appid = text(&v, "appid").parse().unwrap_or(0);
                    w.viewers = v["viewer_count"].as_u64().unwrap_or(0);
                });
                ctx.request_repaint();
            }
        }
        if beat_at <= now {
            beat_at = now + Duration::from_secs(beat);
            let fields = [("steamid", id.to_string()), ("broadcastid", broadcast.clone()), ("viewertoken", viewer.clone())];
            let _ = web.post_form_text(&format!("{SITE}/heartbeat/"), &fields, &page_url(id)).await;
        }
        if chat_at <= now {
            if address.is_empty() {
                match json(format!("{SITE}/getchatinfo?steamid={id}&broadcastid={broadcast}&notoken=1")).await {
                    Ok(v) => {
                        address = text(&v, "view_url_template");
                        let blocked = Some(text(&v, "blocked")).filter(|b| !b.is_empty());
                        set(turn, |w| (w.chat_id, w.blocked) = (text(&v, "chat_id"), blocked));
                    }
                    Err(e) => crate::errlog::write("broadcast", &format!("getchatinfo: {e}")),
                }
            }
            let mut wait = 5000 + fails.min(6) * 5000;
            if address.starts_with("https://") {
                let url = address.replace("{0}", &next.to_string());
                let got = tokio::task::spawn_blocking(move || crate::http::get(&url, 4 << 20, &|| true)).await;
                match got.ok().and_then(Result::ok).and_then(|(b, _)| serde_json::from_slice::<Value>(&b).ok()) {
                    Some(v) => {
                        let (lines, gone, following, delay) = chat_part(&v);
                        fails = 0;
                        // The number is a time in ms: the next part appears so much later than this one.
                        wait = delay.unwrap_or_else(|| following.saturating_sub(next)).clamp(500, 15_000);
                        next = following.max(next);
                        if !lines.is_empty() || !gone.is_empty() {
                            set(turn, |w| {
                                w.lines.retain(|l| !gone.contains(&l.steamid));
                                w.lines.extend(lines);
                                let extra = w.lines.len().saturating_sub(LINES);
                                w.lines.drain(..extra);
                            });
                            ctx.request_repaint();
                        }
                    }
                    None => {
                        fails += 1;
                        // The chat moved to another server.
                        if fails % 3 == 0 {
                            (address, next) = (String::new(), 0);
                        }
                    }
                }
            }
            chat_at = Instant::now() + Duration::from_millis(wait);
        }
        let until = info_at.min(beat_at).min(chat_at).saturating_duration_since(Instant::now());
        tokio::time::sleep(until.clamp(Duration::from_millis(50), Duration::from_secs(2))).await;
    }
}

/// Writes into the chat of the broadcast. The error is the text for the page.
pub async fn say(client: &SteamClient, chat: String, message: String, instance: u32) -> Result<(), String> {
    let v = crate::webapi::post(client, "IBroadcastService/PostChatMessage/v1", &[("chat_id", chat), ("message", message), ("instance_id", instance.to_string())]).await?;
    match v["result"].as_i64() {
        None | Some(1) => Ok(()),
        Some(17) => Err(tr!("Вам запретили писать в этом чате.", "You are muted in this chat.").into()),
        Some(84) => Err(trf!("Слишком часто: подождите {} с.", "Too often: wait {} s.", v["cooldown_time_seconds"].as_i64().unwrap_or(0))),
        Some(n) => Err(trf!("Сообщение не отправлено (ответ Steam: {n}).", "The message was not sent (Steam's answer: {n}).")),
    }
}

/// A colour of the name: the same for the same person.
fn name_color(id: u64) -> Color32 {
    const C: [Color32; 6] = [
        Color32::from_rgb(103, 193, 245),
        Color32::from_rgb(87, 203, 222),
        Color32::from_rgb(130, 170, 255),
        Color32::from_rgb(94, 214, 176),
        Color32::from_rgb(150, 188, 226),
        Color32::from_rgb(116, 160, 224),
    ];
    C[(id % C.len() as u64) as usize]
}

impl LauncherApp {
    pub(crate) fn open_broadcast(&mut self, id: u64, name: &str) {
        if self.broadcast_ui.id != id {
            self.broadcast_ui = BroadcastUi { id, name: name.to_string(), hide_chat: self.broadcast_ui.hide_chat, ..Default::default() };
        }
        self.close_extras(View::Broadcast);
        self.view = View::Broadcast;
    }

    /// Start following the broadcast of the page (again).
    fn broadcast_start(&mut self, id: u64) {
        let turn = {
            let mut w = WATCH.locked();
            let same = w.id == id;
            w.turn += 1;
            (w.id, w.running, w.seen, w.state) = (id, true, Some(Instant::now()), State::Wait(String::new()));
            w.lines.clear();
            if !same {
                (w.title, w.game, w.appid, w.viewers) = (String::new(), String::new(), 0, 0);
            }
            w.turn
        };
        // The name and the picture of the broadcaster.
        if !self.net.locked().profiles.contains_key(&id) {
            let _ = self.tx.send(Cmd::Social(crate::social::SocialCmd::Profile(id)));
        }
        if self.tx.send(Cmd::BroadcastWatch(turn, id)).is_err() {
            WATCH.locked().running = false;
        }
    }

    pub(crate) fn broadcast_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let id = self.broadcast_ui.id;
        let (state, running, same) = {
            let mut w = WATCH.locked();
            let same = w.id == id;
            if same {
                w.seen = Some(Instant::now());
            }
            (w.state.clone(), w.running, same)
        };
        if net.my_id.is_none() || net.offline {
            theme::empty(ui, theme::icon_play, tr!("Нет связи со Steam", "No connection to Steam"), tr!("Трансляции смотрят, когда есть вход в аккаунт.", "Broadcasts are watched while signed in."));
            return;
        }
        if !same || (!running && !matches!(state, State::Over(_))) {
            self.broadcast_start(id);
        }
        // A pause or a lost connection must not look like a closed page.
        ui.ctx().request_repaint_after(Duration::from_secs(5));
        let (name, avatar) = crate::pagekit::who(net, id, &self.broadcast_ui.name);
        let full = ui.available_rect_before_wrap();
        ui.painter().rect_filled(full.expand(8.0).intersect(ui.clip_rect()), 0.0, Color32::from_rgb(14, 16, 20));
        let wide = full.width() >= 640.0;
        let chat_w = if self.broadcast_ui.hide_chat || !wide { 0.0 } else { (full.width() * 0.25).clamp(220.0, 330.0) };
        let left = full.with_max_x(full.right() - chat_w);
        let foot = 62.0;
        let video = left.with_max_y(left.bottom() - foot);
        self.broadcast_video(ui, video, &state, &name);
        let bar = left.with_min_y(video.bottom());
        self.broadcast_foot(ui, bar, id, &name, &avatar, wide);
        if chat_w > 0.0 {
            self.broadcast_chat(ui, full.with_min_x(left.right()));
        }
        ui.allocate_rect(full, egui::Sense::hover());
    }

    fn broadcast_video(&mut self, ui: &mut egui::Ui, r: egui::Rect, state: &State, name: &str) {
        ui.painter().rect_filled(r, 0.0, Color32::BLACK);
        let id = self.broadcast_ui.id;
        let mut over = None;
        match state {
            State::Ready(url) => {
                if crate::trailer::stream(ui, r, url, &page_url(id), name) {
                    over = Some(tr!("Трансляция остановилась.", "The broadcast has stopped.").to_string());
                }
            }
            State::Wait(why) => {
                crate::spin::at(ui, egui::Rect::from_center_size(r.center(), egui::vec2(36.0, 36.0)));
                ui.painter().text(r.center() + egui::vec2(0.0, 40.0), egui::Align2::CENTER_CENTER, why, egui::FontId::proportional(13.0), theme::TEXT2);
            }
            State::Over(why) => over = Some(why.clone()),
        }
        let Some(why) = over else { return };
        ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(200));
        let mut c = ui.new_child(egui::UiBuilder::new().id_salt("broadcast_over").max_rect(egui::Rect::from_center_size(r.center(), egui::vec2(r.width().min(420.0), 110.0))).layout(egui::Layout::top_down(egui::Align::Center)));
        c.label(egui::RichText::new(why).font(theme::semibold(16.0)).color(Color32::WHITE));
        c.add_space(8.0);
        if theme::accent_button(&mut c, tr!("Попробовать снова", "Try again")).clicked() {
            self.broadcast_start(id);
        }
        c.add_space(4.0);
        if theme::text_link(&mut c, tr!("Все трансляции", "All broadcasts")).clicked() {
            self.open_hub();
            self.hub_ui.sub = crate::hub::LIVE;
        }
    }

    /// Who broadcasts what, and for how many.
    fn broadcast_foot(&mut self, ui: &mut egui::Ui, r: egui::Rect, id: u64, name: &str, avatar: &str, wide: bool) {
        let (title, game, appid, viewers) = {
            let w = WATCH.locked();
            (w.title.clone(), w.game.clone(), w.appid, w.viewers)
        };
        theme::vgradient_rect(ui.painter(), r, Color32::from_rgb(35, 44, 58), Color32::from_rgb(25, 31, 41));
        // Painted by places: the texts share one line with the number at the right.
        let mut right = r.right() - 12.0;
        let line = |ui: &egui::Ui, t: &str, f: egui::FontId, c: Color32, w: f32| theme::fit_line(ui, t, f, c, w.max(20.0));
        let link = |ui: &mut egui::Ui, at: egui::Pos2, t: &str, w: f32, key: &str| {
            let g = line(ui, t, egui::FontId::proportional(12.5), theme::WEAK, w);
            let q = ui.interact(egui::Rect::from_min_size(at, g.size()), ui.id().with(("broadcast", key)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let end = at.x + g.size().x;
            ui.painter().galley_with_override_text_color(at, g, if q.hovered() { Color32::WHITE } else { theme::TEXT2 });
            (q.clicked(), end)
        };
        if wide {
            let t = if self.broadcast_ui.hide_chat { tr!("Показать чат", "Show chat") } else { tr!("Скрыть чат", "Hide chat") };
            let w = ui.painter().layout_no_wrap(t.to_string(), egui::FontId::proportional(12.5), theme::WEAK).size().x;
            right -= w;
            if link(ui, egui::pos2(right, r.center().y - 8.0), t, w + 1.0, "chat").0 {
                self.broadcast_ui.hide_chat = !self.broadcast_ui.hide_chat;
            }
            right -= 22.0;
        }
        if viewers > 0 {
            let n = line(ui, &group_digits(viewers), theme::semibold(15.0), Color32::WHITE, 90.0);
            let under = line(ui, tr!("смотрят", "watching"), egui::FontId::proportional(11.0), theme::WEAK, 90.0);
            let w = n.size().x.max(under.size().x);
            right -= w;
            let mid = right + w / 2.0;
            ui.painter().galley(egui::pos2(mid - n.size().x / 2.0, r.center().y - 17.0), n, Color32::WHITE);
            ui.painter().galley(egui::pos2(mid - under.size().x / 2.0, r.center().y + 3.0), under, theme::WEAK);
            right -= 22.0;
        }
        let face = egui::Rect::from_min_size(egui::pos2(r.left() + 12.0, r.center().y - 20.0), egui::vec2(40.0, 40.0));
        let mut profile = ui.interact(face, ui.id().with("broadcast_face"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        crate::looks::person(ui, face, id, avatar);
        let x = face.right() + 12.0;
        let name = crate::richtext::fix(ui, name);
        let head = if title.trim().is_empty() { name.clone() } else { crate::richtext::fix(ui, title.trim()) };
        let g = line(ui, &head, theme::semibold(15.0), Color32::WHITE, right - x);
        ui.painter().galley(egui::pos2(x, r.center().y - 19.0), g, Color32::WHITE);
        let (mut at, y) = (x, r.center().y + 3.0);
        if !title.trim().is_empty() {
            let (hit, end) = link(ui, egui::pos2(at, y), &name, (right - x) * 0.45, "name");
            profile |= hit;
            at = end + 10.0;
        }
        if !game.is_empty() && right - at > 40.0 && link(ui, egui::pos2(at, y), &game, right - at, "game").0 && appid > 0 {
            self.open_store(Some(appid), false);
        }
        if profile {
            self.open_person_link(id, None);
        }
    }

    fn broadcast_chat(&mut self, ui: &mut egui::Ui, r: egui::Rect) {
        let (lines, chat_id, blocked, turn) = {
            let w = WATCH.locked();
            (w.lines.clone(), w.chat_id.clone(), w.blocked.clone(), w.turn)
        };
        ui.painter().rect_filled(r, 0.0, Color32::from_rgb(24, 27, 34));
        ui.painter().vline(r.left(), r.y_range(), egui::Stroke::new(1.0_f32, Color32::BLACK));
        let field = 50.0;
        let inner = r.shrink2(egui::vec2(10.0, 6.0));
        let mut list = ui.new_child(egui::UiBuilder::new().id_salt(("broadcast_chat", turn)).max_rect(inner.with_max_y(inner.bottom() - field)).layout(egui::Layout::top_down(egui::Align::Min)));
        egui::ScrollArea::vertical().id_salt(("broadcast_lines", turn)).auto_shrink([false, false]).stick_to_bottom(true).show(&mut list, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.label(egui::RichText::new(tr!("Добро пожаловать в чат трансляции!", "Welcome to the chat of the broadcast!")).size(11.5).color(theme::DIM));
            for l in &lines {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let name = egui::RichText::new(format!("{}:", crate::richtext::fix(ui, &l.name))).font(theme::semibold(12.5)).color(name_color(l.steamid));
                    let q = ui.add(egui::Label::new(name).selectable(false).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
                    let q = if l.in_game { q.on_hover_text(tr!("Сейчас в этой игре", "In this game now")) } else { q };
                    if q.clicked() && l.steamid > 0 {
                        self.open_person_link(l.steamid, None);
                    }
                    for seg in crate::chatfmt::parse(&l.text) {
                        crate::draw_seg(ui, seg, &mut self.broadcast_ui.anims, &l.name, 20.0);
                    }
                });
            }
        });
        let at = inner.with_min_y(inner.bottom() - field + 6.0);
        let mut c = ui.new_child(egui::UiBuilder::new().id_salt("broadcast_field").max_rect(at).layout(egui::Layout::bottom_up(egui::Align::Min)));
        if let Some(why) = blocked {
            // "Cannot post, do not own appid:..." - the only reason Steam gives by name.
            let t = if why.contains("do not own") { tr!("Писать в чат могут те, у кого есть эта игра.", "Only those who own the game can write in this chat.").to_string() } else { why };
            c.label(egui::RichText::new(t).size(11.5).color(theme::DIM));
        } else if !chat_id.is_empty() {
            let w = c.available_width();
            if crate::chatwin::input_field(&mut c, &mut self.broadcast_ui.draft, w, false).1 {
                let message = std::mem::take(&mut self.broadcast_ui.draft).trim().to_string();
                self.net.locked().action_msg = None;
                let _ = self.tx.send(Cmd::BroadcastSay(chat_id, message));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn answers() {
        let v = json!({"success":"ready","broadcastid":"12","viewertoken":"77","hls_url":"https://c/master.m3u8?a=1","heartbeat_interval":30});
        assert_eq!(answer(&v), Answer::Ready { url: "https://c/master.m3u8?a=1".into(), broadcast: "12".into(), viewer: "77".into(), beat: 30 });
        assert!(matches!(answer(&json!({"success":"ready","hls_url":"http://c/a"})), Answer::No(_)));
        assert!(matches!(answer(&json!({"success":"waiting_for_reconnect","retry":30000})), Answer::Again(30, _)));
        assert!(matches!(answer(&json!({"success":"waiting"})), Answer::Again(5, _)));
        assert!(matches!(answer(&json!({"success":"end"})), Answer::No(_)));
        assert!(matches!(answer(&json!([1])), Answer::No(_)));
    }

    #[test]
    fn chat_parts() {
        let v = json!({"messages":[{"steamid":"76561198000000000","persona_name":"A","in_game":true,"msg":"hi"},{"steamid":"1","persona_name":"B","msg":"  "}],"remove_msgs":[{"steamid":"5"}],"next_request":591273841u64,"initial_delay":500});
        let (l, gone, next, delay) = chat_part(&v);
        assert_eq!((l.len(), l[0].name.as_str(), l[0].in_game, gone, next, delay), (1, "A", true, vec![5], 591273841, Some(500)));
        assert_eq!(chat_part(&json!({"next_request":3})), (vec![], vec![], 3, None));
    }
}
