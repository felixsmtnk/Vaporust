//! One review as on its Steam page: who wrote it, the verdict, the hours, the whole text, the votes and
//! the comments. Opens over the page it was found on.

use crate::util::Locked as _;
use crate::net::{Cmd, NetState};
use crate::store::{strip_html, StoreCmd};
use crate::storewin::{ask, UiReq};
use crate::theme::{self, QuietImage};
use crate::util::{between, html_unescape, num};
use crate::{webapi, LauncherApp};
use steam::steam_client::SteamClient;
use eframe::egui::{self, Color32, RichText};
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    /// Number of the review: votes and awards go to it.
    pub id: u64,
    pub owner: u64,
    pub app: u32,
    pub author: String,
    pub avatar: String,
    pub positive: bool,
    pub verdict: String,
    pub hours: String,
    pub posted: String,
    pub text: String,
    /// "14 people found this review helpful".
    pub note: String,
    /// The author lets others comment.
    pub comments: bool,
}

/// Address of the open review and what came for it (None - on its way).
pub type Open = Option<(String, Option<Result<Arc<Page>, String>>)>;

/// "https://.../recommended/620/?x" -> (address without the tail, the game). None - not a review.
pub fn address(url: &str) -> Option<(String, u32)> {
    let base = url.split(['?', '#']).next()?.trim_end_matches('/');
    let app = base.rsplit_once("/recommended/")?.1.parse().ok()?;
    base.starts_with("https://steamcommunity.com/").then(|| (base.to_string(), app))
}

pub fn parse(html: &str, app: u32) -> Option<Page> {
    let text = |s: &str| strip_html(s).split_whitespace().collect::<Vec<_>>().join(" ");
    let summary = html.split_once("id=\"ReviewTitle\"")?.1;
    let person = html.split_once("profile_small_header_avatar").map_or("", |x| x.1);
    // The settings of the comment thread name the author; without a thread the comments are closed.
    let thread = html.split_once("\"Recommendation_").map(|t| t.1);
    let owner = thread
        .and_then(|t| t.split('_').next()?.parse().ok())
        .or_else(|| between(html, "\"steamid\":\"", "\"").and_then(|s| s.parse().ok()))
        .unwrap_or(0);
    Some(Page {
        id: between(html, "RecommendationVoteUpBtn", "\"").and_then(|n| n.parse().ok()).unwrap_or(0),
        owner,
        app,
        author: person.split_once("persona_name_text_content").and_then(|t| between(t.1, ">", "</a>")).map(text).unwrap_or_default(),
        avatar: between(person, "<img srcset=\"", "\"").or_else(|| between(person, "<img src=\"", "\"")).map(html_unescape).unwrap_or_default(),
        positive: summary.split("ratingSummary\"").next()?.contains("icon_thumbsUp"),
        verdict: between(summary, "class=\"ratingSummary\">", "</div>").map(text)?,
        hours: between(summary, "class=\"playTime\">", "</div>").map(text).unwrap_or_default(),
        posted: between(summary, "class=\"recommendation_date\">", "</div>").map(text).unwrap_or_default(),
        text: between(html, "id=\"ReviewText\">", "</div>").map(strip_html).unwrap_or_default(),
        note: html.split_once("class=\"ratingBar\"").and_then(|x| between(x.1, ">", "<div")).map(|n| n.replace("<br>", " · ")).map(|n| text(&n)).unwrap_or_default(),
        comments: thread.is_some(),
    })
}

pub async fn load(client: &SteamClient, url: &str) -> Result<Page, String> {
    let (base, app) = address(url).ok_or("not a review")?;
    let web = webapi::web_session(client).await?;
    let html = web.get_text(&format!("{base}/?l={}", crate::lang::steam())).await.map_err(|e| format!("{e:#}"))?;
    let mut p = parse(&html, app).ok_or_else(|| tr!("Обзор удален или скрыт.", "The review was removed or is hidden.").to_string())?;
    if p.owner == 0 {
        // Closed comments: the number of the author stands in the address or not at all.
        p.owner = num(&serde_json::Value::String(between(&format!("{base}/"), "/profiles/", "/").unwrap_or("").to_string()));
    }
    Ok(p)
}

/// Open a review over the current page.
pub fn open(url: &str) {
    ask(UiReq::Net(Cmd::ReviewPage(url.to_string())));
}

impl LauncherApp {
    pub(crate) fn review_window(&mut self, ctx: &egui::Context, net: &NetState) {
        let Some((url, page)) = &net.review_page else { return };
        let mut close = theme::esc(ctx);
        let mut cmds = Vec::new();
        let mine = net.store.locked().review_mine.get(url).copied();
        theme::dialog(ctx, "review_page", tr!("Обзор", "Review"), 760.0, |ui| {
            let room = (ui.ctx().screen_rect().height() - 220.0).max(200.0);
            match page {
                None => {
                    crate::spin::spinner(ui);
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e).color(theme::WEAK));
                }
                Some(Ok(p)) => {
                    egui::ScrollArea::vertical().id_salt(("review_page", p.id)).max_height(room).auto_shrink([false, true]).show(ui, |ui| {
                        ui.set_width(ui.available_width() - 12.0);
                        close |= review(ui, p, url, mine, &mut cmds);
                        ui.add_space(14.0);
                        if p.comments && p.owner != 0 {
                            theme::caps_title(ui, tr!("Комментарии", "Comments"), None);
                            ui.add_space(4.0);
                            crate::comments::show(ui, crate::comments::Key::review(p.owner, p.app), true, &mut self.review_comments, net, &mut cmds);
                        } else {
                            ui.label(RichText::new(tr!("Комментарии к этому обзору закрыты.", "Comments are disabled for this review.")).size(12.5).color(theme::WEAK));
                        }
                    });
                }
            }
            theme::dialog_buttons(ui, |ui| {
                if ui.button(tr!("Закрыть", "Close")).clicked() {
                    close = true;
                }
            });
        });
        for c in cmds {
            let _ = self.tx.send(c);
        }
        if close {
            self.net.locked().review_page = None;
        }
    }
}

/// The review itself. True - a link of it was pressed: the window has to close.
fn review(ui: &mut egui::Ui, p: &Page, url: &str, mine: Option<u8>, cmds: &mut Vec<Cmd>) -> bool {
    let mut left = false;
    ui.horizontal(|ui| {
        let (a, r) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::click());
        ui.painter().rect_filled(a, 2.0, theme::CARD());
        if !p.avatar.is_empty() {
            egui::Image::new(p.avatar.as_str()).rounding(2.0).paint_quiet(ui, a);
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let n = ui.add(egui::Label::new(RichText::new(crate::richtext::fix(ui, &p.author)).font(theme::semibold(15.0)).color(theme::LINK)).selectable(false).sense(egui::Sense::click()));
            if (n.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() || r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()) && p.owner != 0 {
                ask(UiReq::PersonPage(p.owner, None));
                left = true;
            }
            ui.label(RichText::new(&p.posted).size(11.5).color(theme::WEAK));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let pic = theme::game_tile(ui, egui::vec2(107.0, 40.0), &format!("https://cdn.akamai.steamstatic.com/steam/apps/{}/capsule_184x69.jpg", p.app), "");
            if pic.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Страница в магазине", "Store page")).clicked() {
                ask(UiReq::Store(p.app));
                left = true;
            }
        });
    });
    ui.add_space(6.0);
    let color = if p.positive { theme::LINK } else { theme::ERROR };
    let (h, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.0), egui::Sense::hover());
    ui.painter().rect_filled(h, 2.0, Color32::from_black_alpha(70));
    let t = egui::Rect::from_min_size(h.min, egui::vec2(42.0, 42.0));
    ui.painter().rect_filled(t, 2.0, color.gamma_multiply(0.25));
    crate::hub::icon_thumb(ui.painter(), t.shrink(11.0), color, p.positive);
    ui.painter().text(egui::pos2(t.right() + 10.0, h.top() + 4.0), egui::Align2::LEFT_TOP, &p.verdict, theme::semibold(15.0), Color32::WHITE);
    ui.painter().text(egui::pos2(t.right() + 10.0, h.bottom() - 4.0), egui::Align2::LEFT_BOTTOM, &p.hours, egui::FontId::proportional(11.5), theme::WEAK);
    ui.add_space(8.0);
    ui.add(egui::Label::new(RichText::new(crate::richtext::fix(ui, &p.text)).size(13.0).color(theme::TEXT)).wrap());
    ui.add_space(8.0);
    if !p.note.is_empty() {
        ui.label(RichText::new(&p.note).size(11.5).color(theme::DIM));
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tr!("Был ли обзор полезен?", "Was this review helpful?")).size(12.0).color(theme::WEAK));
        for (kind, t) in [(0u8, tr!("Да", "Yes")), (1, tr!("Нет", "No")), (2, tr!("Забавный", "Funny"))] {
            if mine == Some(kind) {
                theme::plate(ui, t);
            } else if crate::exp::small_button(ui, t).clicked() {
                cmds.push(Cmd::Store(StoreCmd::ReviewVote { url: url.to_string(), kind }));
            }
        }
        if p.id != 0 && crate::exp::small_button(ui, tr!("Наградить...", "Award...")).clicked() {
            ask(UiReq::Award(1, p.id.to_string(), trf!("обзор игрока {}", "the review by {}", p.author)));
            left = true;
        }
    });
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(address("https://steamcommunity.com/id/some/recommended/620/?l=x"), Some(("https://steamcommunity.com/id/some/recommended/620".into(), 620)));
        assert_eq!(address("https://steamcommunity.com/id/some/recommended/"), None);
        assert_eq!(address("https://example.com/recommended/620/"), None);
    }

    #[test]
    fn page() {
        let html = r#"<div class="profile_small_header_avatar"><img srcset="https://a/x.jpg" ></div><a class="whiteLink persona_name_text_content" href="u"> A &amp; B </a>
            <div class="ratingBar">14 people found this helpful<br>2 funny<div class="review_award_ctn">1</div></div><div class="ratingSummaryBlock" id="ReviewTitle"><img src="icon_thumbsUp.png"><div class="ratingSummary">Recommended</div>
            <div class="playTime"> 6.5 hrs </div><div class="recommendation_date"> Posted: 1 May </div><div id="ReviewText"> Good<br>game </div>
            <span id="RecommendationVoteUpBtn77"></span><script>InitializeCommentThread( "Recommendation", "Recommendation_76561198000000000_620", {})</script>"#;
        let p = parse(html, 620).unwrap();
        assert_eq!((p.id, p.owner, p.positive, p.author.as_str(), p.comments), (77, 76561198000000000, true, "A & B", true));
        assert_eq!(p.note, "14 people found this helpful · 2 funny");
        assert_eq!((p.verdict.as_str(), p.hours.as_str(), p.text.trim(), p.avatar.as_str()), ("Recommended", "6.5 hrs", "Good\ngame", "https://a/x.jpg"));
        assert!(parse("<html>", 1).is_none());
    }
}
