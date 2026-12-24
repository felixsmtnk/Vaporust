//! Showcases of the own profile, as "Showcase Manager" of the Steam profile editor: which one stands
//! in each slot, their order and what can be set here (the text box, the favourite game, the style).
//! The page keeps its settings in one form; it is sent back whole, with only our changes in it.

use crate::profile_extra::strip_tags;
use crate::util::{between, html_unescape};
use steam::steam_client::SteamClient;

/// One showcase to choose.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kind {
    pub id: u32,
    /// Bought in the Points Shop: the number of the purchase, "0" for the usual one.
    pub purchase: String,
    pub name: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Form {
    pub kinds: Vec<Kind>,
    /// What stands in each slot: (showcase, purchase); 0 - nothing.
    pub slots: Vec<(u32, String)>,
    /// All other fields of the form, as they are: (name, value).
    pub fields: Vec<(String, String)>,
    /// Styles: field name -> (value, caption).
    pub styles: Vec<(String, Vec<(String, String)>)>,
}

impl Form {
    pub fn field(&self, name: &str) -> &str {
        self.fields.iter().find(|f| f.0 == name).map_or("", |f| f.1.as_str())
    }

    pub fn set(&mut self, name: &str, value: String) {
        match self.fields.iter_mut().find(|f| f.0 == name) {
            Some(f) => f.1 = value,
            None => self.fields.push((name.to_string(), value)),
        }
    }

    pub fn kind(&self, slot: &(u32, String)) -> Option<&Kind> {
        self.kinds.iter().find(|k| k.id == slot.0 && k.purchase == slot.1)
    }
}

/// Value of an attribute inside a tag.
fn attr(tag: &str, name: &str) -> Option<String> {
    between(tag, &format!(" {name}=\""), "\"").map(html_unescape)
}

fn options(select: &str) -> Vec<(String, String, bool, bool, String)> {
    select
        .split("<option")
        .skip(1)
        .filter_map(|o| {
            let (tag, rest) = o.split_once('>')?;
            let text = strip_tags(rest.split("</option").next().unwrap_or(""));
            let has = |w: &str| tag.split_ascii_whitespace().any(|t| t == w || t.starts_with(&format!("{w}=")));
            Some((attr(tag, "value").unwrap_or_default(), text, has("selected"), has("disabled"), attr(tag, "data-purchaseid").unwrap_or_else(|| "0".into())))
        })
        .collect()
}

/// The form of /edit/showcases.
pub fn parse(html: &str) -> Option<Form> {
    let area = html.split("id=\"showcases\"").nth(1)?;
    let mut f = Form::default();
    let mut rest = area;
    // Tags in their order: the same names stand several times (one per slot).
    while let Some(i) = rest.find(['<']) {
        rest = &rest[i + 1..];
        let end = rest.find('>').unwrap_or(rest.len());
        let tag = &rest[..end];
        if tag.starts_with("select ") {
            let body = rest[end..].split("</select").next().unwrap_or("");
            let name = attr(tag, "name").unwrap_or_default();
            let list = options(body);
            let on = list.iter().find(|o| o.2).or(list.first());
            if name == "profile_showcase[]" {
                if f.kinds.is_empty() {
                    f.kinds = list
                        .iter()
                        .filter_map(|o| Some(Kind { id: o.0.parse().ok().filter(|n| *n != 0)?, purchase: o.4.clone(), name: o.1.clone(), enabled: !o.3 }))
                        .collect();
                }
                f.slots.push(on.map_or((0, "0".into()), |o| (o.0.parse().unwrap_or(0), o.4.clone())));
            } else if !name.is_empty() {
                f.fields.push((name.clone(), on.map(|o| o.0.clone()).unwrap_or_default()));
                if name.starts_with("profile_showcase_style") {
                    f.styles.push((name, list.into_iter().map(|o| (o.0, o.1)).collect()));
                }
            }
            rest = &rest[end + body.len().min(rest.len() - end)..];
        } else if tag.starts_with("textarea ") {
            if let Some(name) = attr(tag, "name").filter(|n| !n.is_empty()) {
                let text = rest.get(end + 1..).and_then(|r| r.split("</textarea").next()).unwrap_or("");
                f.fields.push((name, html_unescape(text)));
            }
        } else if tag.starts_with("input ") {
            let kind = attr(tag, "type").unwrap_or_default();
            let on = !matches!(kind.as_str(), "checkbox" | "radio") || tag.contains("checked");
            if let Some(name) = attr(tag, "name").filter(|n| !n.is_empty() && on) {
                let ours = name == "profile_showcase_purchaseid[]" || matches!(kind.as_str(), "submit" | "button" | "file") || matches!(name.as_str(), "type" | "sessionID" | "sessionid" | "json");
                if !ours {
                    f.fields.push((name, attr(tag, "value").unwrap_or_default()));
                }
            }
        }
    }
    (!f.kinds.is_empty()).then_some(f)
}

/// What Steam gets: the slots first, then the settings.
pub fn body(f: &Form, session: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (id, purchase) in &f.slots {
        out.push(("profile_showcase[]".into(), id.to_string()));
        out.push(("profile_showcase_purchaseid[]".into(), purchase.clone()));
    }
    out.extend(f.fields.iter().cloned());
    out.push(("type".into(), "showcases".into()));
    out.push(("sessionID".into(), session.to_string()));
    out.push(("json".into(), "1".into()));
    out
}

pub async fn load(c: &SteamClient) -> Result<Form, String> {
    let me = c.steam_id().ok_or(tr!("нет входа", "not logged in"))?;
    let web = crate::webapi::web_session(c).await?;
    let t = web.get_text(&format!("https://steamcommunity.com/profiles/{me}/edit/showcases?l={}", crate::lang::steam())).await.map_err(|e| format!("{e:#}"))?;
    parse(&t).ok_or_else(|| tr!("Витрины появляются с 10 уровня Steam.", "Showcases open at Steam level 10.").to_string())
}

pub async fn save(c: &SteamClient, f: &Form) -> Result<(), String> {
    let me = c.steam_id().ok_or(tr!("нет входа", "not logged in"))?;
    let web = crate::webapi::web_session(c).await?;
    let page = format!("https://steamcommunity.com/profiles/{me}/edit/showcases");
    let list = body(f, web.sessionid());
    let fields: Vec<(&str, String)> = list.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    let (st, text) = web.post_form_text(&format!("https://steamcommunity.com/profiles/{me}/edit/"), &fields, &page).await.map_err(|e| format!("{e:#}"))?;
    crate::profileedit::check(st, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<div class="customization_edit_area" id="showcases" style="display: none;">
      <select name="profile_showcase[]" id="showcase_0_select" data-slot="0"><option value="0">&lt;None selected&gt;</option>
      <option value="6" data-purchaseid="0" selected title="x">Favorite Game</option><option value="8" data-purchaseid="77" title="x">Custom Info Box</option>
      <option value="13" data-purchaseid="0" disabled title="x">Artwork</option></select><input type="hidden" name="profile_showcase_purchaseid[]" id="p">
      <select name="profile_showcase[]" id="showcase_1_select" data-slot="1"><option value="0">none</option></select>
      <select name="profile_showcase_style_5_0" id="s"><option value="0">Rarest</option><option value="3" selected>Recent</option></select>
      <input type="hidden" name="rgShowcaseConfig[6_0][0][appid]" value="730">
      <input placeholder="t" type="text" name="rgShowcaseConfig[8_0][0][title]" value="a &amp; b">
      <textarea placeholder="t" name="rgShowcaseConfig[8_0][0][notes]" id="n">line 1
line &lt;2&gt;</textarea></div>"#;

    #[test]
    fn form_goes_back_whole() {
        let mut f = parse(PAGE).unwrap();
        assert_eq!(f.kinds.iter().map(|k| (k.id, k.purchase.as_str(), k.enabled)).collect::<Vec<_>>(), [(6, "0", true), (8, "77", true), (13, "0", false)]);
        assert_eq!(f.slots, [(6, "0".to_string()), (0, "0".to_string())]);
        assert_eq!(f.field("rgShowcaseConfig[8_0][0][notes]"), "line 1\nline <2>");
        assert_eq!(f.field("rgShowcaseConfig[8_0][0][title]"), "a & b");
        assert_eq!((f.field("profile_showcase_style_5_0"), f.styles[0].1.len()), ("3", 2));
        f.slots.swap(0, 1);
        f.set("rgShowcaseConfig[6_0][0][appid]", "70".into());
        let b = body(&f, "s");
        let slots: Vec<&str> = b.iter().filter(|x| x.0 == "profile_showcase[]").map(|x| x.1.as_str()).collect();
        assert_eq!(slots, ["0", "6"]);
        assert!(b.contains(&("rgShowcaseConfig[6_0][0][appid]".into(), "70".into())) && b.contains(&("type".into(), "showcases".into())));
        assert!(parse("<html></html>").is_none());
    }
}
