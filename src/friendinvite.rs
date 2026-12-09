//! More ways to add a friend, as Steam's "Add a friend" page: Quick Invite links (`s.team/p/...`,
//! work once, last 30 days) and searching profiles by name. After SteamInRust (MIT).

use aurelia::steam_client::SteamClient;

const STEAMID_BASE: u64 = 76561197960265728;
/// Steam writes the account id in hex with these letters for the digits (no words, no confusion
/// with a friend code).
const CODE_LETTERS: &[u8; 16] = b"bcdfghjkmnpqrtvw";
const INVITE_DAYS: u64 = 30;

/// The short code in a Quick Invite link: "fcvd-whbd" for account 836957442.
pub fn short_code(account: u32) -> String {
    let letters: String = format!("{account:x}").bytes().map(|b| CODE_LETTERS[(b as char).to_digit(16).unwrap_or(0) as usize] as char).collect();
    let (a, b) = letters.split_at(letters.len() / 2);
    format!("{a}-{b}")
}

pub fn account_from_code(code: &str) -> Option<u32> {
    let hex: String = code
        .chars()
        .filter(|c| *c != '-')
        .map(|c| CODE_LETTERS.iter().position(|l| *l as char == c).and_then(|i| char::from_digit(i as u32, 16)))
        .collect::<Option<_>>()?;
    if hex.is_empty() || hex.len() > 8 {
        return None;
    }
    u32::from_str_radix(&hex, 16).ok()
}

/// A Quick Invite link pasted anywhere in the text: whose it is and its token.
pub fn parse_invite_link(text: &str) -> Option<(u64, String)> {
    let i = text.find("s.team/p/")? + "s.team/p/".len();
    let mut parts = text[i..].split(['/', '?', '#', ' ']).filter(|p| !p.is_empty());
    let account = account_from_code(parts.next()?)?;
    let token = parts.next()?.trim().to_string();
    (!token.is_empty() && token.chars().all(|c| c.is_ascii_alphanumeric())).then_some((STEAMID_BASE + account as u64, token))
}

/// Your Quick Invite link: the newest one still usable, or a new one (also when `new` asks).
/// Returns (link, expires unix time).
pub async fn invite_link(c: &SteamClient, me: u64, new: bool) -> Result<(String, u64), String> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let link = |token: &str| format!("https://s.team/p/{}/{}", short_code((me & 0xFFFF_FFFF) as u32), token.to_lowercase());
    let num = |v: &serde_json::Value| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0);
    if !new {
        let v = crate::webapi::get(c, "IUserAccountService/GetFriendInviteTokens/v1", &[]).await?;
        let best = v["tokens"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|t| t["valid"].as_bool().unwrap_or(true) && num(&t["invite_limit"]) == 1)
            .filter_map(|t| Some((t["invite_token"].as_str()?.to_string(), num(&t["time_created"]) + num(&t["invite_duration"]))))
            .filter(|(tok, end)| !tok.is_empty() && *end > now + 3600)
            .max_by_key(|(_, end)| *end);
        if let Some((tok, end)) = best {
            return Ok((link(&tok), end));
        }
    }
    let v = crate::webapi::post(
        c,
        "IUserAccountService/CreateFriendInviteToken/v1",
        &[("invite_limit", "1".into()), ("invite_duration", (INVITE_DAYS * 24 * 3600).to_string())],
    )
    .await?;
    let tok = v["invite_token"].as_str().unwrap_or("").to_string();
    if tok.is_empty() {
        return Err(tr!("Steam не создал ссылку", "Steam did not make a link").into());
    }
    Ok((link(&tok), num(&v["time_created"]).max(now) + num(&v["invite_duration"]).max(INVITE_DAYS * 24 * 3600)))
}

/// Use someone's Quick Invite link: you become friends right away.
pub async fn redeem(c: &SteamClient, steamid: u64, token: &str) -> Result<(), String> {
    crate::webapi::post(
        c,
        "IUserAccountService/RedeemFriendInviteToken/v1",
        &[("steamid", steamid.to_string()), ("invite_token", token.to_uppercase())],
    )
    .await
    .map(|_| ())
}

/// A profile found by name.
#[derive(Clone, Debug, PartialEq)]
pub struct FoundUser {
    pub steamid: u64,
    pub name: String,
    pub avatar: String,
    /// Real name, country, old names - as Steam shows them under the name.
    pub details: String,
}

/// Profiles whose name matches the text (Steam Community's people search, 20 a page).
pub async fn search(c: &SteamClient, text: &str, page: u32) -> Result<(Vec<FoundUser>, u32), String> {
    let web = crate::webapi::web_session(c).await?;
    let url = format!(
        "https://steamcommunity.com/search/SearchCommunityAjax?text={}&filter=users&sessionid={}&steamid_user=false&page={page}",
        crate::util::urlencode(text),
        web.sessionid()
    );
    let body = web.get_text(&url).await.map_err(|e| format!("{e:#}"))?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|_| tr!("Поиск сейчас недоступен", "Search is not available right now").to_string())?;
    let ok = v["success"].as_i64().or_else(|| v["success"].as_bool().map(i64::from)) == Some(1);
    if !ok {
        return Err(tr!("Поиск сейчас недоступен", "Search is not available right now").into());
    }
    let total = v["search_result_count"].as_u64().or_else(|| v["search_result_count"].as_str()?.parse().ok()).unwrap_or(0) as u32;
    Ok((parse_search(v["html"].as_str().unwrap_or("")), total))
}

pub fn parse_search(html: &str) -> Vec<FoundUser> {
    html.split("class=\"search_row")
        .skip(1)
        .filter_map(|row| {
            let account: u64 = attr(row, "data-miniprofile")?.parse().ok()?;
            let name_at = row.find("searchPersonaName")?;
            let name = crate::util::between(&row[name_at..], ">", "</a>")?;
            let avatar = row.find("<img").and_then(|i| attr(&row[i..], "src")).unwrap_or_default();
            let info = row.find("searchPersonaInfo").map(|i| &row[i..]).unwrap_or_default();
            let after_name = info.find("</a>").map(|i| &info[i + 4..]).unwrap_or_default();
            let details = text_of(after_name.split("search_result_friend").next().unwrap_or_default().split("search_match_info").next().unwrap_or_default());
            Some(FoundUser { steamid: STEAMID_BASE + account, name: crate::util::html_unescape(name.trim()), avatar, details })
        })
        .collect()
}

fn attr(s: &str, name: &str) -> Option<String> {
    let key = format!("{name}=\"");
    let i = s.find(&key)? + key.len();
    let j = s[i..].find('"')? + i;
    Some(crate::util::html_unescape(&s[i..j]))
}

/// Visible text of an HTML fragment, one line per block.
fn text_of(html: &str) -> String {
    let mut out = String::new();
    let (mut in_tag, mut tag) = (false, String::new());
    for c in html.chars() {
        match c {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                if tag.starts_with("br") || tag.starts_with("div") || tag.starts_with("/div") {
                    out.push('\n');
                }
            }
            _ if in_tag => tag.push(c),
            _ => out.push(c),
        }
    }
    crate::util::html_unescape(&out).lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_codes() {
        assert_eq!(short_code(836957442), "fcvd-whbd");
        assert_eq!(account_from_code("fcvd-whbd"), Some(836957442));
        assert_eq!(account_from_code("hello"), None);
        let (id, token) = parse_invite_link("join me: https://s.team/p/fcvd-whbd/kjqgknfr thanks").unwrap();
        assert_eq!((id, token.as_str()), (STEAMID_BASE + 836957442, "kjqgknfr"));
        assert!(parse_invite_link("https://s.team/p/fcvd-whbd").is_none());
    }

    #[test]
    fn search_rows() {
        let html = r##"<div class="search_row" data-panel="{}"><div class="mediumHolder_default" data-miniprofile="1234"><div class="avatarMedium"><a href="https://steamcommunity.com/id/ea"><img src="https://avatars.example/a.jpg"></a></div></div><div class="searchPersonaInfo"><a class="searchPersonaName" href="https://steamcommunity.com/id/ea">EA &amp; co</a><br />John Smith<br />Moscow, Russia&nbsp;<img src="flag.gif"></div><div class="search_result_friend"><a href="#" class="btnv6_blue_hoverfade"><span>Add as friend</span></a></div></div>"##;
        let u = parse_search(html);
        assert_eq!(u.len(), 1);
        assert_eq!((u[0].steamid, u[0].name.as_str()), (STEAMID_BASE + 1234, "EA & co"));
        assert_eq!(u[0].details, "John Smith\nMoscow, Russia");
    }
}
