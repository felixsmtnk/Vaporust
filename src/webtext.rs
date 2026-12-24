//! A short text of Steam's site with everything that may stand inside its lines: links with their
//! address after them, emoticons, bold words, headings. For the "about" of a profile, custom text
//! showcases and the like; long texts with pictures are in richtext.rs.

use crate::theme::{self, QuietImage};
use crate::util::{between, html_unescape};
use eframe::egui::{self, Color32};

/// A piece of a line.
#[derive(Clone, Debug, PartialEq)]
pub enum Bit {
    Text(String),
    Bold(String),
    /// Words of a link and its address.
    Link(String, String),
    /// "[www.site.com]" after a link: where it really leads.
    Host(String),
    Emote(String),
    Head(String),
}

pub type Line = Vec<Bit>;

/// Lines of the text. Empty lines at the ends are dropped, no more than one stays between others.
pub fn parse(html: &str) -> Vec<Line> {
    let html = crate::util::without_scripts(html);
    let mut lines: Vec<Line> = vec![Vec::new()];
    let (mut bold, mut head, mut host) = (false, false, false);
    let mut link: Option<(String, String)> = None;
    let mut rest = html.as_str();
    while !rest.is_empty() {
        let at = rest.find('<').unwrap_or(rest.len());
        let text = html_unescape(&rest[..at]);
        // The spaces of the markup are one space, and none at the start of a line.
        let mut t = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !t.is_empty() {
            let line = lines.last_mut().unwrap();
            if text.starts_with(char::is_whitespace) && !line.is_empty() && link.as_ref().is_none_or(|l| !l.1.is_empty()) {
                t.insert(0, ' ');
            }
            if text.ends_with(char::is_whitespace) {
                t.push(' ');
            }
            match &mut link {
                Some(l) => l.1.push_str(&t),
                None => line.push(if host { Bit::Host(t.trim().to_string()) } else if head { Bit::Head(t) } else if bold { Bit::Bold(t) } else { Bit::Text(t) }),
            }
        } else if !text.is_empty() && link.is_none() {
            // A space between two pictures or links.
            if let Some(l) = lines.last_mut().filter(|l| !l.is_empty()) {
                l.push(Bit::Text(" ".into()));
            }
        }
        let Some(tag) = rest.get(at + 1..) else { break };
        let end = tag.find('>').unwrap_or(tag.len());
        let inner = &tag[..end];
        rest = tag.get(end + 1..).unwrap_or("");
        let name = inner.split(|c: char| c.is_whitespace() || c == '/').find(|p| !p.is_empty()).unwrap_or("").to_ascii_lowercase();
        let close = inner.starts_with('/');
        match (name.as_str(), close) {
            ("br", _) | ("div" | "p" | "li" | "blockquote", true) => {
                head = false;
                lines.push(Vec::new());
            }
            ("div", false) if inner.contains("bb_h") => {
                if !lines.last().unwrap().is_empty() {
                    lines.push(Vec::new());
                }
                head = true;
            }
            ("b" | "strong", _) => bold = !close,
            ("li", false) => lines.last_mut().unwrap().push(Bit::Text("• ".into())),
            ("span", false) => host = inner.contains("bb_link_host"),
            ("span", true) => host = false,
            ("a", false) => link = Some((html_unescape(between(inner, "href=\"", "\"").unwrap_or("")), String::new())),
            ("a", true) => {
                if let Some((href, words)) = link.take() {
                    let words = words.trim();
                    if !words.is_empty() {
                        let ok = href.starts_with("https://") || href.starts_with("http://");
                        lines.last_mut().unwrap().push(if ok { Bit::Link(words.into(), href) } else { Bit::Text(words.into()) });
                    }
                }
            }
            ("img", _) if inner.contains("emoticon") => {
                if let Some(n) = between(inner, "alt=\"", "\"").map(|n| n.trim_matches([':', 'ː'])).filter(|n| !n.is_empty() && n.len() < 64) {
                    lines.last_mut().unwrap().push(Bit::Emote(n.to_string()));
                }
            }
            _ => {}
        }
    }
    let blank = |l: &Line| l.iter().all(|b| matches!(b, Bit::Text(t) if t.trim().is_empty()));
    let mut out: Vec<Line> = Vec::new();
    for l in lines {
        if !blank(&l) {
            out.push(l);
        } else if out.last().is_some_and(|p| !p.is_empty()) {
            out.push(Vec::new());
        }
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out
}

/// The text by itself (search, tests).
#[cfg(test)]
pub fn plain(lines: &[Line]) -> String {
    let word = |b: &Bit| match b {
        Bit::Text(t) | Bit::Bold(t) | Bit::Head(t) | Bit::Link(t, _) => t.clone(),
        Bit::Host(h) => format!(" {h}"),
        Bit::Emote(n) => format!(":{n}:"),
    };
    lines.iter().map(|l| l.iter().map(word).collect::<String>().trim().to_string()).collect::<Vec<_>>().join("\n")
}

/// Draws the lines; `color` - of the plain words. A link opens by its page of the program or in the browser.
pub fn show(ui: &mut egui::Ui, lines: &[Line], size: f32, color: Color32) {
    theme::readable(ui);
    ui.spacing_mut().item_spacing.y = 0.0;
    // The height of an empty row is taken before the row begins.
    ui.spacing_mut().interact_size.y = size + 5.0;
    for line in lines {
        if line.is_empty() {
            ui.add_space(size);
            continue;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for b in line {
                let text = |ui: &mut egui::Ui, t: &str, f: egui::FontId, c: Color32| {
                    ui.add(egui::Label::new(egui::RichText::new(crate::richtext::fix(ui, t)).font(f).color(c)));
                };
                match b {
                    Bit::Text(t) => text(ui, t, egui::FontId::proportional(size), color),
                    Bit::Bold(t) => text(ui, t, theme::semibold(size), color),
                    Bit::Head(t) => text(ui, t, egui::FontId::proportional(size + 5.0), theme::LINK),
                    Bit::Host(t) => text(ui, &format!(" {t}"), egui::FontId::proportional(size - 2.0), theme::DIM),
                    Bit::Emote(n) => {
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(18.0, size + 5.0), egui::Sense::hover());
                        egui::Image::new(crate::chatfmt::emoticon_url(n)).paint_quiet(ui, egui::Rect::from_center_size(r.center(), egui::vec2(18.0, 18.0)));
                        resp.on_hover_text(format!(":{n}:"));
                    }
                    Bit::Link(t, href) => {
                        let words = crate::richtext::fix(ui, t);
                        let r = ui.add(egui::Label::new(egui::RichText::new(words).size(size).color(Color32::WHITE)).selectable(false).sense(egui::Sense::click()));
                        if r.hovered() {
                            ui.painter().line_segment([r.rect.left_bottom(), r.rect.right_bottom()], egui::Stroke::new(1.0_f32, Color32::WHITE));
                        }
                        if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(href).clicked() {
                            crate::route::open(href.clone());
                        }
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_with_links_and_emoticons() {
        let html = r#" hi <img src="https://x/economy/emoticon/ironheart" alt=":ironheart:" class="emoticon"> <img alt=":bird:" class="emoticon"><br>
            <a class="bb_link" href="https://steamcommunity.com/linkfilter/?u=https%3A%2F%2Fwww.twitch.tv%2Fx&amp;b=1"> twitch </a> <span class="bb_link_host">[www.twitch.tv]</span> and <b>more</b><br><br><br> last &amp; end <br><br>"#;
        let l = parse(html);
        assert_eq!(l[0], vec![Bit::Text("hi ".into()), Bit::Emote("ironheart".into()), Bit::Text(" ".into()), Bit::Emote("bird".into())]);
        assert_eq!(l[1][0], Bit::Link("twitch".into(), "https://steamcommunity.com/linkfilter/?u=https%3A%2F%2Fwww.twitch.tv%2Fx&b=1".into()));
        assert!(l[1].contains(&Bit::Host("[www.twitch.tv]".into())) && l[1].contains(&Bit::Bold("more".into())));
        assert_eq!(l.len(), 4, "{l:?}");
        assert!(l[2].is_empty());
        assert_eq!(plain(&l[3..]), "last & end");
    }

    #[test]
    fn odd_text_is_safe() {
        for junk in ["", "<", "<a href=\"javascript:x\">bad</a>", "<img alt=\"\" class=\"emoticon", "<div class=\"bb_h1\">T</div>x", "</a></b><br"] {
            let _ = parse(junk);
        }
        assert_eq!(parse("<a href=\"javascript:x\">bad</a>"), vec![vec![Bit::Text("bad".into())]]);
        assert_eq!(parse("<div class=\"bb_h1\">T</div>x"), vec![vec![Bit::Head("T".into())], vec![Bit::Text("x".into())]]);
    }
}
