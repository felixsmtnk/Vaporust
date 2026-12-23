//! Community and store actions (second-tier roadmap items): your own game review, a new
//! discussion topic, points awards, wishlist order, cart, curators, family invites,
//! reactions and group chats, Workshop collections and votes.
//! Almost all of these actions are visible to other people - each one asks for confirmation in the UI.

use crate::webapi;
use steam::steam_client::SteamClient;

fn ok_json(status: u16, body: &str) -> Result<serde_json::Value, String> {
    if status >= 400 {
        return Err(trf!("Steam ответил {status}", "Steam answered {status}"));
    }
    serde_json::from_str(body).map_err(|_| tr!("Steam ответил не так, как ожидалось", "Steam answered unexpectedly").to_string())
}

fn success(v: &serde_json::Value) -> bool {
    v["success"].as_i64() == Some(1) || v["success"].as_bool() == Some(true)
}

use crate::util::num;

// ---------- Own review ----------

#[derive(Clone, Debug, Default)]
pub struct MyReview {
    pub text: String,
    pub up: bool,
    pub public: bool,
}

/// Own review of a game (None - not written yet): page /profiles/<me>/recommended/<appid>/.
pub async fn review_load(c: &SteamClient, appid: u32) -> Result<Option<MyReview>, String> {
    let me = c.steam_id().ok_or(tr!("нет входа", "not logged in"))?;
    let web = webapi::web_session(c).await?;
    let t = web
        .get_text(&format!("https://steamcommunity.com/profiles/{me}/recommended/{appid}/?l=english"))
        .await
        .map_err(|e| format!("{e:#}"))?;
    let Some(i) = t.find("id=\"ReviewText\"") else { return Ok(None) };
    let rest = &t[i..];
    let body = rest.split_once('>').map(|x| x.1).unwrap_or("");
    let end = body.find("</div>").unwrap_or(body.len());
    let text = crate::store::plain_text(&body[..end].replace("<br>", "\n")).trim().to_string();
    let up = !t.contains("icon_thumbsDown");
    Ok(Some(MyReview { text, up, public: !t.contains("ReviewVisibility_Private") }))
}

/// Write or update your review (like "Write a review" on the store page).
pub async fn review_save(c: &SteamClient, appid: u32, r: &MyReview) -> Result<(), String> {
    let web = webapi::web_session(c).await?;
    let fields = [
        ("appid", appid.to_string()),
        ("steamworksappid", appid.to_string()),
        ("comment", r.text.clone()),
        ("rated_up", r.up.to_string()),
        ("is_public", r.public.to_string()),
        ("language", crate::lang::steam().into()),
        ("received_compensation", "0".into()),
        ("disable_comments", "0".into()),
        ("sessionid", web.sessionid().to_string()),
    ];
    let page = format!("https://store.steampowered.com/app/{appid}/");
    let (st, body) = web
        .post_form_text("https://store.steampowered.com/friends/recommendgame", &fields, &page)
        .await
        .map_err(|e| format!("{e:#}"))?;
    let v = ok_json(st, &body)?;
    if success(&v) {
        Ok(())
    } else {
        Err(v["strError"].as_str().map(String::from).unwrap_or_else(|| trf!("Steam отказал (код {})", "Steam refused (code {})", v["success"])))
    }
}

// ---------- New discussion topic ----------

/// Create a topic in a forum. Returns the new topic's URL.
pub async fn create_topic(c: &SteamClient, forum: &str, title: &str, text: &str) -> Result<String, String> {
    let web = webapi::web_session(c).await?;
    let html = web.get_text(&format!("{forum}?l=english")).await.map_err(|e| format!("{e:#}"))?;
    let f = crate::forum::parse_forum(&html);
    if f.post_url.is_empty() {
        return Err(tr!("на странице обсуждений нет формы новой темы", "the discussions page has no new topic form").into());
    }
    if !f.can_post {
        return Err(tr!("Steam не разрешает создавать темы в этом обсуждении (нужна игра на аккаунте или форум закрыт).", "Steam does not allow creating topics in this discussion (you need the game on your account, or the forum is closed).").into());
    }
    let feature = f.post_url.trim_end_matches('/').rsplit('/').next().unwrap_or("0");
    let fields = [
        ("sessionid", web.sessionid().to_string()),
        ("appid", f.appid.to_string()),
        ("topic", title.to_string()),
        ("text", text.to_string()),
        ("subforum", format!("General_{feature}")),
    ];
    let (st, body) = web.post_form_text(&f.post_url, &fields, forum).await.map_err(|e| format!("{e:#}"))?;
    let v = ok_json(st, &body)?;
    v["topic_url"].as_str().map(String::from).ok_or_else(|| {
        v["error"].as_str().map(String::from).unwrap_or_else(|| trf!("Steam отказал (код {})", "Steam refused (code {})", v["success"]))
    })
}

// ---------- Points awards ----------

/// Which awards can be given: (award id, price in points).
pub async fn award_config(c: &SteamClient) -> Result<Vec<(u32, u32)>, String> {
    let v = webapi::get(c, "ILoyaltyRewardsService/GetReactionConfig/v1", &[]).await?;
    let mut out: Vec<(u32, u32)> = v["reactions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| (num(&r["reactionid"]) as u32, num(&r["points_cost"]) as u32))
        .filter(|(id, _)| *id > 0)
        .collect();
    out.sort();
    Ok(out)
}

/// Give an award: target_type 1 - review, 2 - item (screenshot, mod), 3 - profile.
pub async fn award(c: &SteamClient, target_type: u32, target: &str, reaction: u32) -> Result<(), String> {
    webapi::post(
        c,
        "ILoyaltyRewardsService/AddReaction/v1",
        &[("target_type", target_type.to_string()), ("targetid", target.to_string()), ("reactionid", reaction.to_string())],
    )
    .await
    .map(|_| ())
}

// ---------- Wishlist order ----------

/// New order: (appid, position from 1). Same as dragging on Steam's wishlist page.
pub async fn wishlist_reorder(c: &SteamClient, items: &[(u32, u32)]) -> Result<(), String> {
    let web = webapi::web_session(c).await?;
    let updates: Vec<serde_json::Value> = items.iter().map(|(a, p)| serde_json::json!({ "appid": a, "priority": p })).collect();
    let body = serde_json::json!({ "m": "Reorder", "mp": [updates] }).to_string();
    let (st, text) = web
        .post_raw(
            "https://store.steampowered.com/wishlist/action",
            "application/json; charset=utf-8",
            body.into_bytes(),
            "https://store.steampowered.com/wishlist/",
            &[("x-valve-request-type", "mutationAction")],
        )
        .await
        .map_err(|e| format!("{e:#}"))?;
    let v = ok_json(st, &text)?;
    if v["data"]["result"].as_i64() == Some(1) || v["result"].as_i64() == Some(1) {
        Ok(())
    } else {
        Err(trf!("Steam не принял новый порядок ({})", "Steam did not accept the new order ({})", text.chars().take(120).collect::<String>()))
    }
}

// ---------- Cart ----------

#[derive(Clone, Debug, Default)]
pub struct CartLine {
    pub line_id: u64,
    pub packageid: u32,
    pub bundleid: u32,
    /// The price at the moment it was put into the cart.
    pub added: String,
    /// A gift: the friend's account number (0 - not chosen yet).
    pub gift_to: u32,
    pub gift: bool,
    /// Bought for the account, hidden from friends.
    pub private: bool,
    /// Can still be bought.
    pub valid: bool,
    // From the store: what it is and what it costs today.
    pub name: String,
    pub app: u32,
    pub art: String,
    pub now: String,
    pub old: String,
    pub off: u32,
    /// Windows, macOS, Linux.
    pub os: [bool; 3],
    /// Developers with a page on Steam: (group number, name).
    pub makers: Vec<(u64, String)>,
}

impl CartLine {
    /// The price is not the one it was added with. Prices in different currencies are not compared.
    pub fn changed(&self) -> bool {
        let sign = |s: &str| -> String { s.chars().filter(|c| !c.is_ascii_digit() && !matches!(c, '.' | ',' | ' ' | '\u{a0}')).collect() };
        let sum = |s: &str| -> f64 {
            let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
            // "69" and "69,00" are the same price.
            let cents = s.trim_end_matches(|c: char| !c.is_ascii_digit()).chars().rev().take(3).last().is_some_and(|c| matches!(c, '.' | ','));
            digits.parse::<f64>().unwrap_or(0.0) / if cents { 100.0 } else { 1.0 }
        };
        !self.now.is_empty() && !self.added.is_empty() && sign(&self.now) == sign(&self.added) && (sum(&self.now) - sum(&self.added)).abs() > 0.001
    }
}

#[derive(Clone, Debug, Default)]
pub struct Cart {
    pub lines: Vec<CartLine>,
    pub total: String,
    /// The region its prices are in.
    pub country: String,
}

fn money(v: &serde_json::Value) -> String {
    v["formatted_amount"].as_str().unwrap_or("").to_string()
}

pub fn parse_cart(cart: &serde_json::Value) -> Cart {
    let lines = cart["line_items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|l| CartLine {
            line_id: num(&l["line_item_id"]),
            packageid: num(&l["packageid"]) as u32,
            bundleid: num(&l["bundleid"]) as u32,
            added: money(&l["price_when_added"]),
            gift_to: num(&l["gift_info"]["accountid_giftee"]) as u32,
            gift: l["flags"]["is_gift"].as_bool().unwrap_or(false),
            private: l["flags"]["is_private"].as_bool().unwrap_or(false),
            valid: l["is_valid"].as_bool().unwrap_or(true),
            ..Default::default()
        })
        .collect();
    Cart { lines, total: money(&cart["subtotal"]), country: String::new() }
}

/// Fills a cart line from the store's answer about its package or bundle.
fn describe(l: &mut CartLine, i: &serde_json::Value) {
    l.name = i["name"].as_str().unwrap_or("").to_string();
    l.app = i["included_appids"].as_array().and_then(|a| a.first()).map(num).or_else(|| i["appid"].as_u64()).unwrap_or(0) as u32;
    if let (Some(path), Some(file)) = (i["assets"]["asset_url_format"].as_str(), i["assets"]["header"].as_str()) {
        l.art = crate::storeextra::asset(path, file);
    }
    let o = &i["best_purchase_option"];
    l.now = o["formatted_final_price"].as_str().unwrap_or("").to_string();
    l.off = ["discount_pct", "bundle_discount_pct"].iter().filter_map(|k| o[*k].as_u64()).max().unwrap_or(0) as u32;
    if l.off > 0 {
        l.old = o["formatted_price_before_bundle_discount"].as_str().or(o["formatted_original_price"].as_str()).unwrap_or("").to_string();
    }
    let on = |k: &str| i["platforms"][k].as_bool().unwrap_or(false);
    l.os = [on("windows"), on("mac"), on("steamos_linux")];
    l.makers = i["basic_info"]["developers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| Some((d["creator_clan_account_id"].as_u64().filter(|c| *c > 0)?, d["name"].as_str()?.to_string())))
        .collect();
}

pub async fn cart_get(c: &SteamClient, country: &str) -> Result<Cart, String> {
    let v = webapi::get(c, "IAccountCartService/GetCart/v1", &[("user_country", country.to_string())]).await?;
    let mut cart = parse_cart(&v["cart"]);
    cart.country = country.to_string();
    if cart.lines.is_empty() {
        return Ok(cart);
    }
    let ids: Vec<_> = cart.lines.iter().map(|l| if l.packageid > 0 { serde_json::json!({ "packageid": l.packageid }) } else { serde_json::json!({ "bundleid": l.bundleid }) }).collect();
    let what = serde_json::json!({ "include_assets": true, "include_platforms": true, "include_basic_info": true, "include_included_items": false });
    // Without this answer the cart still shows its lines, only without pictures.
    let items = crate::storeextra::store_items(serde_json::Value::Array(ids), what, country).await.unwrap_or_default();
    for l in &mut cart.lines {
        let (kind, id) = if l.packageid > 0 { (1, l.packageid) } else { (2, l.bundleid) };
        if let Some(i) = items.iter().find(|i| i["item_type"].as_u64() == Some(kind) && i["id"].as_u64() == Some(id.into())) {
            describe(l, i);
        }
        if l.name.is_empty() {
            l.name = if l.bundleid > 0 { trf!("Набор {}", "Bundle {}", l.bundleid) } else { trf!("Пакет {}", "Package {}", l.packageid) };
        }
    }
    // Packages come without pictures: the ones of their games.
    let apps: Vec<_> = cart.lines.iter().filter(|l| l.art.is_empty() && l.app > 0).map(|l| serde_json::json!({ "appid": l.app })).collect();
    if !apps.is_empty() {
        let found = crate::storeextra::store_items(serde_json::Value::Array(apps), serde_json::json!({ "include_assets": true }), country).await.unwrap_or_default();
        for l in cart.lines.iter_mut().filter(|l| l.art.is_empty()) {
            if let Some(a) = found.iter().find(|i| i["id"].as_u64() == Some(l.app.into())).map(|i| &i["assets"]) {
                if let (Some(path), Some(file)) = (a["asset_url_format"].as_str(), a["header"].as_str()) {
                    l.art = crate::storeextra::asset(path, file);
                }
            }
        }
    }
    Ok(cart)
}

/// Put a game package into the cart; returns the number of its line.
/// `gift_to` - a friend's SteamID: the copy is a gift for them (as Steam's own cart does it:
/// gift_info.accountid_giftee + flags.is_gift).
pub async fn cart_add(c: &SteamClient, packageid: u32, country: &str, gift_to: Option<u64>, bundle: bool) -> Result<u64, String> {
    // The Web API accepts a nested item list only via input_json.
    let mut item = if bundle { serde_json::json!({ "bundleid": packageid }) } else { serde_json::json!({ "packageid": packageid }) };
    if let Some(id) = gift_to {
        item["gift_info"] = serde_json::json!({ "accountid_giftee": (id & 0xFFFF_FFFF) as u32 });
        item["flags"] = serde_json::json!({ "is_gift": true });
    }
    let input = serde_json::json!({ "user_country": country, "items": [item] }).to_string();
    let v = webapi::post(c, "IAccountCartService/AddItemsToCart/v1", &[("input_json", input)]).await?;
    if let Some(line) = v["line_item_ids"].as_array().and_then(|a| a.first()) {
        return Ok(num(line));
    }
    // Already in the cart: Steam answers with the cart and no new line.
    let key = if bundle { "bundleid" } else { "packageid" };
    v["cart"]["line_items"]
        .as_array()
        .and_then(|a| a.iter().find(|l| num(&l[key]) as u32 == packageid))
        .map(|l| num(&l["line_item_id"]))
        .ok_or_else(|| trf!("Steam не добавил товар ({})", "Steam did not add the item ({})", v.to_string().chars().take(120).collect::<String>()))
}

pub async fn cart_add_all(c: &SteamClient, packages: &[u32], country: &str) -> Result<(), String> {
    let items: Vec<_> = packages.iter().map(|p| serde_json::json!({ "packageid": p })).collect();
    let input = serde_json::json!({ "user_country": country, "items": items }).to_string();
    webapi::post(c, "IAccountCartService/AddItemsToCart/v1", &[("input_json", input)]).await.map(|_| ())
}

/// Who a line of the cart is for: the own account, the account privately, or a gift.
pub async fn cart_for(c: &SteamClient, line_id: u64, country: &str, private: bool, gift: bool) -> Result<(), String> {
    let input = serde_json::json!({
        "line_item_id": line_id.to_string(),
        "user_country": country,
        "flags": { "is_gift": gift, "is_private": private },
    });
    webapi::post(c, "IAccountCartService/ModifyLineItem/v1", &[("input_json", input.to_string())]).await.map(|_| ())
}

pub async fn cart_remove(c: &SteamClient, line_id: u64, country: &str) -> Result<(), String> {
    let input = serde_json::json!({ "line_item_id": line_id.to_string(), "user_country": country }).to_string();
    webapi::post(c, "IAccountCartService/RemoveItemFromCart/v1", &[("input_json", input)])
    .await
    .map(|_| ())
}

/// Game packages for the cart: (packageid, option name, price) from appdetails.
pub async fn app_packages(appid: u32, cc: &str) -> Result<Vec<(u32, String, String)>, String> {
    let http = steam::core::net::steam_web_client().map_err(|e| format!("{e:#}"))?;
    let url = format!("https://store.steampowered.com/api/appdetails?appids={appid}&cc={cc}&l={lang}", lang = crate::lang::steam());
    let v: serde_json::Value = http.get(url).send().await.map_err(|e| format!("{e:#}"))?.json().await.map_err(|e| format!("{e:#}"))?;
    let groups = &v[appid.to_string()]["data"]["package_groups"];
    Ok(groups
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|g| g["subs"].as_array().cloned().unwrap_or_default())
        .map(|s| {
            let name = crate::store::plain_text(s["option_text"].as_str().unwrap_or(""));
            (num(&s["packageid"]) as u32, name, String::new())
        })
        .filter(|(p, _, _)| *p > 0)
        .collect())
}

// ---------- Curators ----------

#[derive(Clone, Debug, Default)]
pub struct Curator {
    /// The curator's Steam group (clan) number: needed to follow it.
    pub clan_id: u64,
    pub name: String,
    pub link: String,
    pub avatar: String,
    pub followers: u64,
    /// 0 - recommended, 1 - not recommended, 2 - informational review.
    pub state: u8,
    pub blurb: String,
    pub review_url: String,
}

/// Curators who reviewed the game (like "Curators" on the store page).
pub async fn curators_for_app(appid: u32) -> Result<Vec<Curator>, String> {
    let http = steam::core::net::steam_web_client().map_err(|e| format!("{e:#}"))?;
    let url = format!(
        "https://store.steampowered.com/curators/ajaxgetcurators/render/?query=&start=0&count=10&filter=top_curators_reviewing&appid={appid}&l={lang}",
        lang = crate::lang::steam()
    );
    let v: serde_json::Value = http.get(url).send().await.map_err(|e| format!("{e:#}"))?.json().await.map_err(|e| format!("{e:#}"))?;
    Ok(parse_curators(v["results_html"].as_str().unwrap_or(""), appid))
}

pub fn parse_curators(html: &str, appid: u32) -> Vec<Curator> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = html[from..].find("{\"clanID\":") {
        let start = from + i;
        let mut it = serde_json::Deserializer::from_str(&html[start..]).into_iter::<serde_json::Value>();
        let Some(Ok(c)) = it.next() else {
            from = start + 10;
            continue;
        };
        from = start + it.byte_offset().max(10);
        let rec = c["m_rgAppRecommendations"].as_array().and_then(|a| a.iter().find(|r| num(&r["appid"]) as u32 == appid)).cloned();
        let Some(rec) = rec else { continue };
        let hash = c["strAvatarHash"].as_str().unwrap_or("");
        out.push(Curator {
            clan_id: num(&c["clanID"]),
            name: c["name"].as_str().unwrap_or("").to_string(),
            link: c["link"].as_str().unwrap_or("").to_string(),
            avatar: if hash.is_empty() { String::new() } else { format!("https://avatars.fastly.steamstatic.com/{hash}_medium.jpg") },
            followers: num(&c["total_followers"]),
            state: num(&rec["recommendation_state"]) as u8,
            blurb: crate::store::plain_text(rec["blurb"].as_str().unwrap_or("")),
            review_url: rec["link_url"].as_str().unwrap_or("").to_string(),
        });
    }
    out
}

// ---------- Steam Family ----------

/// Invite to the family (role 1 - adult, 2 - child). Steam sends a confirmation email.
pub async fn family_invite(c: &SteamClient, family: &str, steamid: u64, role: u32) -> Result<(), String> {
    webapi::post(
        c,
        "IFamilyGroupsService/InviteToFamilyGroup/v1",
        &[("family_groupid", family.to_string()), ("receiver_steamid", steamid.to_string()), ("receiver_role", role.to_string())],
    )
    .await
    .map(|_| ())
}

/// A new family with this account as its first member.
pub async fn family_create(c: &SteamClient, name: &str, me: u64) -> Result<(), String> {
    webapi::post(c, "IFamilyGroupsService/CreateFamilyGroup/v1", &[("name", name.to_string()), ("steamid", me.to_string())]).await.map(|_| ())
}

pub async fn family_cancel(c: &SteamClient, family: &str, steamid: u64) -> Result<(), String> {
    webapi::post(
        c,
        "IFamilyGroupsService/CancelFamilyGroupInvite/v1",
        &[("family_groupid", family.to_string()), ("steamid_to_cancel", steamid.to_string())],
    )
    .await
    .map(|_| ())
}

// ---------- Chat: reactions, group chats ----------

pub async fn chat_reaction(c: &SteamClient, friend: u64, time: u32, ordinal: u32, kind: i32, name: &str, add: bool) -> Result<(), String> {
    webapi::post(
        c,
        "IFriendMessagesService/UpdateMessageReaction/v1",
        &[
            ("steamid", friend.to_string()),
            ("server_timestamp", time.to_string()),
            ("ordinal", ordinal.to_string()),
            ("reaction_type", kind.to_string()),
            ("reaction", name.to_string()),
            ("is_add", add.to_string()),
        ],
    )
    .await
    .map(|_| ())
}

/// Create a group chat and invite friends. Returns the group id.
pub async fn create_chat_group(c: &SteamClient, name: &str, invitees: &[u64]) -> Result<u64, String> {
    let mut params: Vec<(String, String)> = vec![("name".into(), name.to_string())];
    for (i, id) in invitees.iter().enumerate() {
        params.push((format!("steamid_invitees[{i}]"), id.to_string()));
    }
    let refs: Vec<(&str, String)> = params.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    let v = webapi::post(c, "IChatRoomService/CreateChatRoomGroup/v1", &refs).await?;
    let id = num(&v["chat_group_id"]);
    if id == 0 {
        return Err(tr!("Steam не создал группу", "Steam did not create the group").into());
    }
    Ok(id)
}


// ---------- Workshop: votes, favorites ----------

/// Vote on a mod (like the thumbs up/down buttons on the mod page).
pub async fn ws_vote(c: &SteamClient, id: u64, up: bool) -> Result<(), String> {
    let web = webapi::web_session(c).await?;
    let action = if up { "voteup" } else { "votedown" };
    let fields = [("id", id.to_string()), ("sessionid", web.sessionid().to_string())];
    let page = format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}");
    let (st, body) = web
        .post_form_text(&format!("https://steamcommunity.com/sharedfiles/{action}"), &fields, &page)
        .await
        .map_err(|e| format!("{e:#}"))?;
    let v = ok_json(st, &body)?;
    if success(&v) { Ok(()) } else { Err(trf!("Steam отказал (код {})", "Steam refused (code {})", v["success"])) }
}

/// Add a mod to favorites (or remove it).
pub async fn ws_favorite(c: &SteamClient, id: u64, appid: u32, add: bool) -> Result<(), String> {
    let web = webapi::web_session(c).await?;
    let action = if add { "favorite" } else { "unfavorite" };
    let fields = [("id", id.to_string()), ("appid", appid.to_string()), ("sessionid", web.sessionid().to_string())];
    let page = format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}");
    let (st, _) = web
        .post_form_text(&format!("https://steamcommunity.com/sharedfiles/{action}"), &fields, &page)
        .await
        .map_err(|e| format!("{e:#}"))?;
    if st >= 400 { Err(trf!("Steam ответил {st}", "Steam answered {st}")) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn curators_json() {
        let html = r#"<script>x = [{"clanID":"1","name":"Кошки","link":"https://store.steampowered.com/curator/1-C/","strAvatarHash":"ab","total_followers":20,"m_rgAppRecommendations":[{"appid":70,"blurb":"Классика","recommendation_state":0,"link_url":"https://x"}]},{"clanID":"2","name":"Другой","m_rgAppRecommendations":[{"appid":10}]}];</script>"#;
        let v = super::parse_curators(html, 70);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "Кошки");
        assert_eq!(v[0].blurb, "Классика");
        assert_eq!(v[0].followers, 20);
    }

    /// Read only: curators, cart, awards.
    #[test]
    #[ignore]
    fn actions_read_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let cur = super::curators_for_app(70).await.unwrap();
            println!("curators reviewing HL: {}", cur.len());
            for c in cur.iter().take(3) {
                println!("  {} [{}] {}", c.name, c.state, c.blurb.chars().take(60).collect::<String>());
            }
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            match super::cart_get(&c, "UA").await {
                Ok(cart) => println!("cart: lines {}, total {}", cart.lines.len(), cart.total),
                Err(e) => println!("cart: error {e}"),
            }
            match super::award_config(&c).await {
                Ok(a) => println!("awards: {} (first {:?})", a.len(), a.iter().take(4).collect::<Vec<_>>()),
                Err(e) => println!("awards: error {e}"),
            }
            match super::app_packages(70, "UA").await {
                Ok(p) => println!("HL packages: {:?}", p.iter().take(3).collect::<Vec<_>>()),
                Err(e) => println!("packages: error {e}"),
            }
            match super::review_load(&c, 70).await {
                Ok(r) => println!("own HL review: {}", r.map_or("none".into(), |r| format!("{} chars, up {}", r.text.len(), r.up))),
                Err(e) => println!("review: error {e}"),
            }
        });
    }
}

#[cfg(test)]
mod cart_dump {
    /// Read only: raw cart response.
    #[test]
    #[ignore]
    fn cart_raw_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            for cc in ["UA", "US"] {
                let v = crate::webapi::get(&c, "IAccountCartService/GetCart/v1", &[("user_country", cc.into())]).await;
                println!("{cc}: {}", v.map(|v| v.to_string().chars().take(700).collect::<String>()).unwrap_or_else(|e| e));
            }
            let w = crate::webapi::get(&c, "IWishlistService/GetWishlist/v1", &[("steamid", c.steam_id().unwrap().to_string())]).await;
            let w = w.unwrap(); let items = w["items"].as_array().unwrap(); let mut ranked: Vec<(u64,u64)> = items.iter().map(|i| (i["priority"].as_u64().unwrap_or(0), i["appid"].as_u64().unwrap_or(0))).filter(|p| p.0 > 0).collect(); ranked.sort(); println!("wishlist: total {}, with priority {}, first {:?}", items.len(), ranked.len(), ranked.iter().take(5).collect::<Vec<_>>());
        });
    }
}

#[cfg(test)]
mod cart_live {
    /// Cart: add a wishlisted game package, check, remove (the cart stays as it was).
    #[test]
    #[ignore]
    fn cart_add_remove_live() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut c = steam::steam_client::SteamClient::new();
            c.restore_session().await.unwrap();
            let me = c.steam_id().unwrap();
            let wl = crate::store::wishlist_ranked(&c, me).await.unwrap();
            println!("wishlist in Steam order, first: {:?}", wl.iter().take(3).collect::<Vec<_>>());
            let mut pkg = None;
            for a in wl.iter().take(15) {
                if let Ok(p) = super::app_packages(*a, "UA").await {
                    if let Some(first) = p.first() {
                        pkg = Some(first.0);
                        break;
                    }
                }
            }
            let pkg = pkg.expect("package");
            let r = super::cart_add(&c, pkg, "UA", None, false).await;
            println!("add {pkg}: {r:?}");
            let cart = super::cart_get(&c, "UA").await.unwrap();
            println!("cart lines: {} total {}", cart.lines.len(), cart.total);
            for l in &cart.lines {
                if l.packageid == pkg {
                    println!("remove: {:?}", super::cart_remove(&c, l.line_id, "UA").await);
                }
            }
            let cart = super::cart_get(&c, "UA").await.unwrap();
            println!("after: lines {}", cart.lines.len());
        });
    }
}

/// Follow (true) or unfollow a curator, as the "Follow" button of a Steam curator page.
pub async fn follow_curator(c: &SteamClient, clan_id: u64, follow: bool) -> Result<(), String> {
    let web = crate::webapi::web_session(c).await?;
    let fields = [("sessionid", web.sessionid().to_string()), ("clanid", clan_id.to_string()), ("follow", if follow { "1" } else { "0" }.to_string())];
    match web.post_form_text("https://store.steampowered.com/curators/ajaxfollow", &fields, "https://store.steampowered.com/curators/").await {
        Ok((200, body)) if !body.contains("\"success\":2") && !body.contains("\"success\":false") => Ok(()),
        Ok((200, body)) => Err(trf!("Steam не подтвердил: {}", "Steam did not confirm: {}", body.chars().take(120).collect::<String>())),
        Ok((status, _)) => Err(trf!("Steam ответил кодом {status}", "Steam answered with code {status}")),
        Err(e) => Err(trf!("нет связи со Steam: {e:#}", "no connection to Steam: {e:#}")),
    }
}

/// Add the free package of a game to the account (the "Add to Account" button of the store).
pub async fn add_free_package(c: &SteamClient, appid: u32, country: &str) -> Result<(), String> {
    let nothing = || tr!("Steam не выдал игру: она уже есть или сейчас не бесплатна", "Steam did not give the game: it is already owned or not free now").to_string();
    let apps = c.fetch_store_apps(&[appid], crate::lang::steam(), country).await.map_err(|e| format!("{e:#}"))?;
    let app = apps.into_iter().next().ok_or_else(nothing)?;
    let pkg = app.purchase_options.iter().find(|o| o.kind != "bundle" && o.discount_pct == 100).map(|o| o.id).ok_or_else(nothing)?;
    let web = webapi::web_session(c).await?;
    let fields = [("ajax", "true".to_string()), ("sessionid", web.sessionid().to_string())];
    let (status, body) = web
        .post_form_text(&format!("https://store.steampowered.com/freelicense/addfreelicense/{pkg}"), &fields, &format!("https://store.steampowered.com/app/{appid}/"))
        .await
        .map_err(|e| format!("{e:#}"))?;
    if status == 200 && !body.contains("error") {
        Ok(())
    } else {
        Err(nothing())
    }
}
