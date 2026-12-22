//! Steam Support (help.steampowered.com): own support requests and their messages.
//! Steam Support has no API, the requests are read from its pages with the signed-in web session.
//! Adapted from SteamInRust (crates/client/src/support.rs, MIT, see THIRD_PARTY.md).
//! Writing a request stays on the Steam site: its wizard asks different questions for each problem.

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

pub async fn load_tickets(client: &aurelia::steam_client::SteamClient) -> Result<Vec<Ticket>, String> {
    let web = crate::webapi::web_session(client).await?;
    let body = web.get_text(&format!("https://help.steampowered.com/{}/wizard/HelpRequests", crate::lang::site())).await.map_err(|e| format!("{e:#}"))?;
    if signed_out(&body) {
        return Err(tr!("Поддержка Steam не приняла вход Vaporust. Откройте обращения в браузере.", "Steam Support did not accept the Vaporust sign-in. Open the requests in the browser.").into());
    }
    Ok(parse_tickets(&body))
}

pub async fn load_messages(client: &aurelia::steam_client::SteamClient, url: &str) -> Result<Vec<Message>, String> {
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

#[derive(Default)]
pub struct SupportUi {
    asked: bool,
    open: Option<String>,
}

/// Common problems: (title, wizard address part). A game's own help is on its page ("Support").
fn topics() -> [(&'static str, &'static str); 6] {
    [
        (tr!("Покупки и возвраты", "Purchases and refunds"), "wizard/HelpWithPurchase"),
        (tr!("Аккаунт и безопасность", "Account and security"), "wizard/HelpWithAccount"),
        (tr!("Торговля, подарки, площадка", "Trading, gifts, market"), "wizard/HelpWithTrading"),
        (tr!("Клиент Steam", "Steam client"), "wizard/HelpWithSteamClient"),
        (tr!("Проблемы с игрой", "A game problem"), "wizard/HelpWithGames"),
        (tr!("Все темы", "All topics"), ""),
    ]
}

impl LauncherApp {
    pub(crate) fn support_contents(&mut self, ui: &mut egui::Ui, net: &NetState) {
        let lang = crate::lang::site();
        if !self.support.asked && net.account.is_some() {
            self.support.asked = true;
            let _ = self.tx.send(Cmd::SupportTickets);
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            crate::theme::page_head(ui, None, tr!("Поддержка Steam", "Steam Support"), |_| {});
            crate::theme::caps_title(ui, tr!("Нужна помощь?", "Need help?"), None);
            ui.horizontal_wrapped(|ui| {
                for (title, path) in topics() {
                    if ui.button(title).clicked() {
                        crate::util::open_url(ui.ctx(), format!("https://help.steampowered.com/{lang}/{path}"));
                    }
                }
            });
            crate::settingsui::small_note(
                ui,
                tr!(
                    "Обращение пишется на сайте поддержки Steam (откроется в браузере): там свои вопросы для каждой проблемы. Помощь по игре - кнопка «Поддержка» на странице игры.",
                    "A request is written on the Steam Support site (opens in the browser): it asks its own questions for each problem. Help with a game - the \"Support\" button on the game page."
                ),
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                crate::theme::caps_title(ui, tr!("Мои обращения", "My requests"), None);
                if crate::theme::text_link(ui, tr!("Обновить", "Refresh")).clicked() {
                    self.net.lock().unwrap().support_messages.clear();
                    let _ = self.tx.send(Cmd::SupportTickets);
                    if let Some(u) = &self.support.open {
                        let _ = self.tx.send(Cmd::SupportMessages(u.clone()));
                    }
                }
                if crate::theme::text_link(ui, tr!("В браузере", "In the browser")).clicked() {
                    crate::util::open_url(ui.ctx(), format!("https://help.steampowered.com/{lang}/wizard/HelpRequests"));
                }
            });
            match &net.support_tickets {
                None if net.account.is_none() => {
                    ui.weak(tr!("Войдите в аккаунт, чтобы увидеть обращения.", "Sign in to see your requests."));
                }
                None => {
                    crate::spin::spinner(ui);
                }
                Some(Err(e)) => {
                    ui.weak(e);
                }
                Some(Ok(list)) if list.is_empty() => {
                    ui.weak(tr!("Обращений нет.", "No requests."));
                }
                Some(Ok(list)) => {
                    for t in list {
                        let open = self.support.open.as_deref() == Some(t.url.as_str());
                        egui::Frame::none().fill(crate::theme::CARD()).rounding(4.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let r = ui.horizontal(|ui| {
                                ui.strong(if t.title.is_empty() { &t.id } else { &t.title });
                                if !t.area.is_empty() {
                                    ui.weak(&t.area);
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.weak(&t.updated);
                                    let col = if t.open { crate::theme::ONLINE } else { crate::theme::WEAK };
                                    ui.colored_label(col, &t.status);
                                });
                            });
                            if r.response.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                if open {
                                    self.support.open = None;
                                } else {
                                    self.support.open = Some(t.url.clone());
                                    if !net.support_messages.contains_key(&t.url) {
                                        let _ = self.tx.send(Cmd::SupportMessages(t.url.clone()));
                                    }
                                }
                            }
                            if open {
                                ui.separator();
                                match net.support_messages.get(&t.url) {
                                    None => {
                                        crate::spin::spinner(ui);
                                    }
                                    Some(Err(e)) => {
                                        ui.weak(e);
                                    }
                                    Some(Ok(msgs)) => {
                                        for m in msgs {
                                            let who = if m.from_steam { crate::theme::ACCENT() } else { crate::theme::TEXT2 };
                                            ui.label(egui::RichText::new(&m.header).color(who).size(12.0));
                                            ui.label(&m.text);
                                            ui.add_space(6.0);
                                        }
                                        if ui.button(tr!("Ответить на сайте Steam", "Reply on the Steam website")).clicked() {
                                            crate::util::open_url(ui.ctx(), t.url.clone());
                                        }
                                    }
                                }
                            }
                        });
                        ui.add_space(4.0);
                    }
                }
            }
        });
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

    /// Live: whether the Vaporust web session is accepted by Steam Support (read only).
    #[test]
    #[ignore]
    fn support_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = aurelia::steam_client::SteamClient::new().unwrap();
            c.restore_session().await.unwrap();
            match super::load_tickets(&c).await {
                Ok(t) => println!("requests: {}", t.len()),
                Err(e) => println!("error: {e}"),
            }
        });
    }
}

