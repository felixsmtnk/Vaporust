//! "Trade History" and "Inventory History" of the inventory, as the pages of the site: the day, what
//! happened, the items that came and went.

use crate::theme::{self, QuietImage};
use crate::util::between;
use crate::webapi;
use eframe::egui::{self, Color32};
use steam::steam_client::SteamClient;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub name: String,
    pub color: String,
    pub icon: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub date: String,
    pub time: String,
    pub what: String,
    /// The other side of a trade.
    pub person: u64,
    /// (came, items).
    pub groups: Vec<(bool, Vec<Item>)>,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub rows: Vec<Row>,
    /// The end of the address of the next (older) page.
    pub next: Option<String>,
}

fn clean(s: &str) -> String {
    crate::store::plain_text(s).split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn parse(html: &str) -> Vec<Row> {
    html.split("class=\"tradehistoryrow\"")
        .skip(1)
        .map(|r| {
            let date = r.split_once("tradehistory_date\">").map_or("", |d| d.1);
            let event = between(r, "tradehistory_event_description\">", "</div>").unwrap_or("");
            let person = between(event, "data-miniprofile=\"", "\"").and_then(|a| a.parse::<u64>().ok()).and_then(|a| a.checked_add(crate::social::STEAMID64_BASE)).unwrap_or(0);
            let groups = r
                .split("tradehistory_items_plusminus\">")
                .skip(1)
                .map(|g| {
                    let items = g
                        .split("class=\"history_item ")
                        .flat_map(|x| x.split("class=\"history_item\""))
                        .skip(1)
                        .map(|i| {
                            let name = i.split_once("history_item_name\"").map_or("", |n| n.1);
                            let (tag, rest) = name.split_once('>').unwrap_or(("", ""));
                            Item {
                                name: clean(rest.split("</span>").next().unwrap_or("")),
                                color: between(tag, "color: #", "\"").unwrap_or("").trim_end_matches(';').to_string(),
                                icon: between(i.split("</span>").next().unwrap_or(""), "<img", ">").and_then(|t| between(t, "src=\"", "\"")).and_then(|u| u.rsplit_once('/')).map(|u| u.0.to_string()).unwrap_or_default(),
                            }
                        })
                        .filter(|i| !i.name.is_empty())
                        .collect();
                    (g.trim_start().starts_with('+'), items)
                })
                .collect();
            Row { date: clean(date.split('<').next().unwrap_or("")), time: between(date, "tradehistory_timestamp\">", "<").map(clean).unwrap_or_default(), what: clean(event).replace('"', ""), person, groups }
        })
        .collect()
}

/// `inventory` - every change of the items, otherwise the trades.
pub async fn load(c: &SteamClient, inventory: bool, next: Option<String>) -> Result<Page, String> {
    let me = c.steam_id().ok_or(tr!("нет входа", "not signed in"))?;
    let web = webapi::web_session(c).await?;
    let lang = crate::lang::steam();
    let base = format!("https://steamcommunity.com/profiles/{me}/{}/", if inventory { "inventoryhistory" } else { "tradehistory" });
    let err = |e: anyhow::Error| format!("{e:#}");
    if let (true, Some(n)) = (inventory, &next) {
        // The site loads the rest of this page as JSON.
        let t = web.get_text(&format!("{base}?ajax=1&{n}&l={lang}")).await.map_err(err)?;
        let v: serde_json::Value = serde_json::from_str(&t).map_err(|_| tr!("Steam ответил непонятно.", "Steam gave an unclear answer.").to_string())?;
        if v["success"] != true && v["success"] != 1 {
            return Err(v["error"].as_str().unwrap_or(tr!("Steam не показал историю.", "Steam did not show the history.")).to_string());
        }
        return Ok(Page { rows: parse(v["html"].as_str().unwrap_or("")), next: cursor(&v["cursor"]) });
    }
    let html = web.get_text(&format!("{base}?{}l={lang}", next.map(|n| n + "&").unwrap_or_default())).await.map_err(err)?;
    let next = if inventory {
        between(&html, "g_historyCursor = ", ";").and_then(|j| cursor(&serde_json::from_str(j).ok()?))
    } else {
        // The link to the older ones: "?after_time=...&after_trade=...".
        html.split("class=\"pagebtn\" href=\"?").skip(1).filter_map(|a| a.split('"').next()).find(|a| a.starts_with("after_time=") && !a.contains("prev=1")).map(crate::util::html_unescape)
    };
    Ok(Page { rows: parse(&html), next })
}

fn cursor(v: &serde_json::Value) -> Option<String> {
    let part = |k: &str| v[k].as_u64().map(|n| n.to_string()).or_else(|| v[k].as_str().map(str::to_string));
    Some(format!("cursor[time]={}&cursor[time_frac]={}&cursor[s]={}", part("time")?, part("time_frac")?, crate::util::urlencode(&part("s")?)))
}

/// The rows of a loaded history. True - "Show more".
pub fn show(ui: &mut egui::Ui, page: &Page, busy: bool) -> bool {
    if page.rows.is_empty() {
        theme::empty(ui, theme::icon_clock, tr!("Записей нет", "No events"), "");
        return false;
    }
    ui.spacing_mut().item_spacing.y = 4.0;
    for r in &page.rows {
        egui::Frame::none().fill(Color32::from_black_alpha(80)).inner_margin(egui::Margin::same(12.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(100.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(egui::RichText::new(&r.date).size(13.0).color(theme::TEXT));
                    ui.label(egui::RichText::new(&r.time).size(12.0).color(theme::WEAK));
                });
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    let t = egui::RichText::new(crate::richtext::fix(ui, &r.what)).size(13.5).color(if r.person != 0 { theme::LINK } else { theme::TEXT });
                    if r.person != 0 {
                        if ui.add(egui::Label::new(t).wrap().sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            crate::storewin::ask(crate::storewin::UiReq::Person(r.person));
                        }
                    } else {
                        ui.add(egui::Label::new(t).wrap());
                    }
                    for (came, items) in &r.groups {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                            let (sign, c) = if *came { ("+", theme::GOOD) } else { ("-", theme::ERROR) };
                            ui.label(egui::RichText::new(sign).font(theme::semibold(16.0)).color(c));
                            for i in items {
                                item(ui, i);
                            }
                        });
                    }
                });
            });
        });
    }
    ui.add_space(8.0);
    let more = page.next.is_some() && ui.vertical_centered(|ui| ui.add_enabled(!busy, egui::Button::new(tr!("Показать еще", "Show more"))).clicked()).inner;
    ui.add_space(20.0);
    more
}

fn item(ui: &mut egui::Ui, i: &Item) {
    let c = color(&i.color).unwrap_or(theme::TEXT);
    let g = ui.painter().layout_no_wrap(crate::richtext::fix(ui, &i.name), egui::FontId::proportional(12.5), c);
    let pic = if i.icon.is_empty() { 0.0 } else { 40.0 };
    let (r, _) = ui.allocate_exact_size(egui::vec2(g.size().x + pic + 16.0, 32.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 2.0, Color32::from_black_alpha(90));
    if pic > 0.0 {
        egui::Image::new(format!("{}/96fx96f", i.icon)).paint_quiet(ui, egui::Rect::from_min_size(r.min + egui::vec2(6.0, 1.0), egui::vec2(30.0, 30.0)));
    }
    ui.painter().galley(egui::pos2(r.left() + 8.0 + pic, r.center().y - g.size().y / 2.0), g, c);
}

/// "b0c3d9" as a color.
pub fn color(hex: &str) -> Option<Color32> {
    let h = hex.trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6)?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows() {
        let v = parse(r##"<div class="tradehistoryrow"> <div class="tradehistory_date"> 9 Jul, 2026 <div class="tradehistory_timestamp">7:43pm</div> </div> <div class="tradehistory_content"> <div class="tradehistory_event_description"> You traded with <a href="x" data-miniprofile="7">"Bob"</a>. </div> <div class="tradehistory_items"> <div class="tradehistory_items_plusminus">&ndash;</div><div class="tradehistory_items_group"><span class="history_item" id="a"><span class="history_item_name" style="color: #b0c3d9;">A &amp; B</span></span>, <span class="history_item" id="b"><span class="history_item_name" style="color: #ffffff;">C</span></span></div></div></div></div>
        <div class="tradehistoryrow"><div class="tradehistory_date"> 1 Jul <div class="tradehistory_timestamp">1am</div></div><div class="tradehistory_event_description"> Got a drop </div><div class="tradehistory_items_plusminus">+</div><a id="q" class="history_item economy_item_hoverable" data-appid="730"><img class="i" src="https://x/economy/image/AB/120x40" alt=""><span class="history_item_name" style="color: #b0c3d9">Case</span></a></div>"##);
        assert_eq!((v.len(), v[0].date.as_str(), v[0].time.as_str(), v[0].person), (2, "9 Jul, 2026", "7:43pm", 76561197960265735));
        assert_eq!(v[0].what, "You traded with Bob.");
        assert_eq!(v[0].groups, [(false, vec![Item { name: "A & B".into(), color: "b0c3d9".into(), icon: String::new() }, Item { name: "C".into(), color: "ffffff".into(), icon: String::new() }])]);
        assert_eq!(v[1].groups, [(true, vec![Item { name: "Case".into(), color: "b0c3d9".into(), icon: "https://x/economy/image/AB".into() }])]);
        assert_eq!(cursor(&serde_json::json!({"time": 5, "time_frac": 6, "s": "7"})), Some("cursor[time]=5&cursor[time_frac]=6&cursor[s]=7".into()));
        assert!(parse("class=\"tradehistoryrow\"").len() == 1 && parse("").is_empty());
    }
}
