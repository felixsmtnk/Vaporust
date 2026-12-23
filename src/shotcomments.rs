//! Votes and comments on screenshots in the Steam cloud (own and friends'): like on a screenshot
//! page in the Steam community (comment/PublishedFile_Public, sharedfiles/voteup).

use crate::net::{Cmd, NetState};
use crate::{webapi, LauncherApp};
use aurelia::steam_client::SteamClient;
use eframe::egui;

/// "Like" (or remove the vote).
pub async fn vote(client: &SteamClient, id: u64, up: bool) -> Result<(), String> {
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

/// Open comments window: whose screenshot, id, caption, image.
#[derive(Default)]
pub struct ShotComments {
    pub owner: u64,
    pub id: u64,
    pub title: String,
    pub preview: String,
    pub comments: crate::comments::CommentsUi,
}

impl LauncherApp {
    pub(crate) fn open_shot_comments(&mut self, owner: u64, id: u64, title: String, preview: String) {
        self.net.lock().unwrap().shot_msg = None;
        self.shot_comments = Some(ShotComments { owner, id, title, preview, comments: Default::default() });
    }

    /// "Screenshot comments" window.
    pub(crate) fn shot_comments_window(&mut self, ctx: &egui::Context, net: &NetState) {
        let Some(mut w) = self.shot_comments.take() else { return };
        let mut open = true;
        let mut send: Vec<Cmd> = Vec::new();
        let mut url: Option<String> = None;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("vaporust_shot_comments"),
            crate::socialwin::viewport(tr!("Скриншот - Vaporust", "Screenshot - Vaporust"), [520.0, 600.0], [380.0, 320.0]),
            |ctx, _| {
                crate::winframe::title_bar_auto(ctx);
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        if !w.preview.is_empty() {
                            ui.add(egui::Image::new(w.preview.as_str()).max_width(ui.available_width()).max_height(260.0));
                        }
                        if !w.title.is_empty() {
                            ui.strong(&w.title);
                        }
                        ui.horizontal(|ui| {
                            if crate::exp::button(ui, tr!("Нравится", "Like")).on_hover_text(tr!("Поставить оценку, как кнопка «палец вверх» в Steam", "Rate it, like the \"thumbs up\" button in Steam")).clicked() {
                                send.push(Cmd::ShotVote { id: w.id, up: true });
                            }
                            if ui.button(tr!("Страница в Steam", "Page on Steam")).clicked() {
                                url = Some(format!("https://steamcommunity.com/sharedfiles/filedetails/?id={}", w.id));
                            }
                        });
                        if let Some(m) = &net.shot_msg {
                            ui.weak(m);
                        }
                        ui.add_space(8.0);
                        crate::theme::caps_title(ui, tr!("Комментарии", "Comments"), None);
                        crate::comments::show(ui, crate::comments::Key::file(w.owner, w.id), true, &mut w.comments, net, &mut send);
                    });
                });
                if ctx.input(|i| i.viewport().close_requested()) {
                    open = false;
                }
            },
        );
        for c in send {
            let _ = self.tx.send(c);
        }
        if let Some(u) = url {
            crate::util::open_url(ctx, u);
        }
        if open {
            self.shot_comments = Some(w);
        }
    }
}
