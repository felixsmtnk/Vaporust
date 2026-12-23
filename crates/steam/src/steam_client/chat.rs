//! Chat with friends: messages as they come, the conversation so far, sending text and pictures.

use super::*;
use serde_json::Value;
use steam_vent_proto::steammessages_clientserver_friends::{CMsgClientEmoticonList, CMsgClientGetEmoticonList};
use steam_vent_proto::steammessages_friendmessages_steamclient::{
    CFriendMessages_GetRecentMessages_Request, CFriendMessages_IncomingMessage_Notification,
    CFriendMessages_SendMessage_Request,
};
use tokio_stream::{Stream, StreamExt};

/// What came from the chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawChatKind {
    Message,
    /// Our own message sent from another device.
    Echo,
    /// The friend is typing.
    Typing,
    GameInvite,
}

#[derive(Debug, Clone)]
pub struct RawChatEvent {
    pub friend: u64,
    pub kind: RawChatKind,
    /// As Steam keeps it, with its codes ([img], [emoticon]).
    pub message: String,
    /// Unix seconds of the server; 0 if it did not say.
    pub timestamp: u64,
    /// The number within that second. Two equal messages of one second differ only by it.
    pub ordinal: u32,
}

/// A message of the conversation so far.
#[derive(Debug, Clone)]
pub struct HistoryMessage {
    pub from_self: bool,
    pub message: String,
    pub timestamp: u32,
    pub ordinal: u32,
    /// Type (1 emoticon, 2 sticker), name, account numbers of those who reacted.
    pub reactions: Vec<(i32, String, Vec<u32>)>,
}

/// How the server wrote a sent message down.
#[derive(Debug, Clone)]
pub struct SentChatMessage {
    pub server_timestamp: u64,
    pub ordinal: u32,
    /// If the server changed it.
    pub modified_message: Option<String>,
}

/// What the account can send, by the names Steam uses inside ("SteamHappy", not "Steam Happy").
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChatItems {
    pub emoticons: Vec<String>,
    pub stickers: Vec<String>,
    pub effects: Vec<String>,
}

/// The most used first, each once.
fn by_use<'a>(items: impl Iterator<Item = (u32, &'a str)>) -> Vec<String> {
    let mut items: Vec<_> = items.filter(|(_, name)| !name.is_empty()).collect();
    items.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    let mut seen = HashSet::new();
    items.into_iter().filter(|(_, name)| seen.insert(*name)).map(|(_, name)| name.to_string()).collect()
}

impl SteamClient {
    /// Messages as they come. Ends with the connection.
    pub fn chat_events(&self) -> Result<impl Stream<Item = RawChatEvent> + 'static> {
        let connection = self.require_connection_owned()?;
        // The notifications borrow the connection: a task owns both and passes them on.
        let (to, from) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut news = std::pin::pin!(connection.on_notification::<CFriendMessages_IncomingMessage_Notification>());
            loop {
                let n = tokio::select! {
                    n = news.next() => n,
                    _ = to.closed() => return,
                };
                let Some(n) = n else { return };
                let Ok(n) = n else { continue };
                let kind = match (n.chat_entry_type(), n.local_echo()) {
                    (1, false) => RawChatKind::Message,
                    (1, true) => RawChatKind::Echo,
                    (2, false) => RawChatKind::Typing,
                    (3, false) => RawChatKind::GameInvite,
                    _ => continue,
                };
                let (friend, timestamp, ordinal) = (n.steamid_friend(), u64::from(n.rtime32_server_timestamp()), n.ordinal());
                let _ = to.send(RawChatEvent { friend, kind, timestamp, ordinal, message: n.message.unwrap_or_default() });
            }
        });
        Ok(tokio_stream::wrappers::UnboundedReceiverStream::new(from))
    }

    /// The conversation, newest first, and whether there is more. `before` is the time and the number
    /// of the oldest message already here.
    pub async fn chat_history(&self, friend: u64, count: u32, before: Option<(u32, u32)>) -> Result<(Vec<HistoryMessage>, bool)> {
        let connection = self.require_connection()?;
        let me = u64::from(connection.steam_id());
        let mut request = CFriendMessages_GetRecentMessages_Request::new();
        request.set_steamid1(me);
        request.set_steamid2(friend);
        request.set_count(count);
        // Without the codes there are no stickers.
        request.set_bbcode_format(true);
        if let Some((time, ordinal)) = before {
            request.set_time_last(time);
            request.set_ordinal_last(ordinal);
        }
        let answer = connection.service_method(request).await.context("Steam gave no messages")?;
        let more = answer.more_available();
        let messages = answer.messages.into_iter().map(|m| HistoryMessage {
            from_self: m.accountid() == me as u32,
            timestamp: m.timestamp(),
            ordinal: m.ordinal(),
            reactions: m.reactions.iter().map(|r| (r.reaction_type.map_or(0, |t| t.value()), r.reaction().to_string(), r.reactors.clone())).collect(),
            message: m.message.unwrap_or_default(),
        });
        // The one it is counted from comes again.
        let new = |m: &HistoryMessage| before.is_none_or(|b| (m.timestamp, m.ordinal) < b);
        Ok((messages.filter(new).collect(), more))
    }

    /// "... is typing" for the friend.
    pub async fn send_typing(&self, friend: u64) -> Result<()> {
        let mut request = CFriendMessages_SendMessage_Request::new();
        request.set_steamid(friend);
        request.set_chat_entry_type(2);
        self.require_connection()?.service_method(request).await?;
        Ok(())
    }

    pub async fn send_chat_message(&self, friend: u64, message: String) -> Result<SentChatMessage> {
        let mut request = CFriendMessages_SendMessage_Request::new();
        request.set_steamid(friend);
        request.set_message(message);
        request.set_chat_entry_type(1);
        request.set_contains_bbcode(true);
        let answer = self.require_connection()?.service_method(request).await.context("the message is not sent")?;
        Ok(SentChatMessage {
            server_timestamp: u64::from(answer.server_timestamp()),
            ordinal: answer.ordinal(),
            modified_message: answer.modified_message,
        })
    }

    /// The emoticons, stickers and room effects of the account.
    pub async fn chat_items(&self) -> Result<ChatItems> {
        let connection = self.require_connection()?;
        let mut answers = std::pin::pin!(connection.on::<CMsgClientEmoticonList>());
        connection.send(CMsgClientGetEmoticonList::new()).await?;
        let answer = tokio::time::timeout(Duration::from_secs(12), answers.next()).await;
        let all = answer.ok().flatten().context("Steam does not answer about emoticons")??;
        Ok(ChatItems {
            emoticons: by_use(all.emoticons.iter().map(|e| (e.use_count(), e.name().trim_matches(':')))),
            stickers: by_use(all.stickers.iter().map(|s| (s.use_count(), s.name()))),
            effects: by_use(all.effects.iter().map(|e| (0, e.name()))),
        })
    }

    /// Send a picture; Steam itself puts it into the chat. `kind` is png, jpeg, gif or webp.
    /// Returns its address.
    pub async fn upload_chat_image(&self, friend: u64, bytes: Vec<u8>, kind: &str, (width, height): (u32, u32)) -> Result<String> {
        use sha1::{Digest, Sha1};
        const PAGE: &str = "https://steamcommunity.com/chat/";
        let web = self.web_session().await?;
        let about = [
            ("sessionid", web.sessionid().to_string()),
            ("l", "english".into()),
            ("file_name", format!("{}_image.{}", crate::core::time::now_unix(), if kind == "jpeg" { "jpg" } else { kind })),
            ("file_sha", hex::encode(Sha1::digest(&bytes))),
            ("file_image_width", width.to_string()),
            ("file_image_height", height.to_string()),
            ("file_type", format!("image/{kind}")),
        ];
        let step = async |page: &str, more: &[(&'static str, String)]| -> Result<Value> {
            let (status, answer) = web.post_form_text(&format!("{PAGE}{page}/"), &[&about, more].concat(), PAGE).await?;
            let answer: Value = serde_json::from_str(&answer).with_context(|| format!("{page}: Steam answered with a page (HTTP {status})"))?;
            if !succeeded(&answer) {
                bail!("{page}: {}", plain(&answer["message"]).unwrap_or_else(|| format!("Steam refused the picture (HTTP {status})")));
            }
            Ok(answer)
        };

        let begun = step("beginfileupload", &[("file_size", bytes.len().to_string())]).await?;
        let place = Place::read(&begun["result"])?;
        // Another server, so without the login.
        let put = crate::core::net::http_client(Duration::from_secs(120))?.put(&place.url).body(bytes);
        let put = place.headers.iter().fold(put, |r, (name, value)| r.header(name, value)).send().await;
        put.and_then(|r| r.error_for_status()).map_err(|e| e.without_url()).context("the picture is not uploaded")?;
        let done = step("commitfileupload", &[
            ("success", "1".into()),
            ("ugcid", place.ugcid),
            ("timestamp", plain(&begun["timestamp"]).unwrap_or_default()),
            ("hmac", plain(&begun["hmac"]).unwrap_or_default()),
            ("friend_steamid", friend.to_string()),
            ("spoiler", "0".into()),
        ])
        .await?;
        plain(&done["result"]["details"]["url"]).filter(|_| succeeded(&done["result"])).context("Steam did not accept the picture")
    }
}

/// Numbers come both as they are and in quotes.
fn plain(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Null => None,
        other => Some(other.to_string()),
    }
}

fn succeeded(answer: &Value) -> bool {
    plain(&answer["success"]).is_some_and(|s| s == "1" || s == "true")
}

/// Where a picture has to be put.
#[derive(Debug, PartialEq)]
struct Place {
    url: String,
    ugcid: String,
    headers: Vec<(String, String)>,
}

impl Place {
    fn read(answer: &Value) -> Result<Self> {
        let host = answer["url_host"].as_str().context("Steam gave no place for the picture")?;
        // The host is only a host: nothing that could turn the address into another one. The picture is
        // private, so it never goes unencrypted.
        if host.is_empty() || !host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b)) || answer["use_https"] == false {
            bail!("Steam gave a strange place for the picture");
        }
        let path = answer["url_path"].as_str().unwrap_or("");
        let headers = answer["request_headers"].as_array().into_iter().flatten();
        Ok(Self {
            url: format!("https://{host}/{}", path.trim_start_matches('/')),
            ugcid: plain(&answer["ugcid"]).context("Steam gave no number for the picture")?,
            headers: headers.filter_map(|h| Some((h["name"].as_str()?.to_lowercase(), plain(&h["value"])?))).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn most_used_go_first() {
        assert_eq!(by_use([(1, "b"), (5, "a"), (1, "a2"), (0, ""), (0, "a")].into_iter()), ["a", "a2", "b"]);
    }

    #[test]
    fn a_picture_goes_only_to_a_plain_host() {
        let answer = json!({"url_host": "ugc.example.com", "url_path": "/a/b?c=1", "use_https": true, "ugcid": 5,
            "request_headers": [{"name": "Content-Type", "value": "image/png"}, {"name": "x-size", "value": 7}, {"value": 1}]});
        let headers = vec![("content-type".into(), "image/png".into()), ("x-size".into(), "7".into())];
        assert_eq!(Place::read(&answer).unwrap(), Place { url: "https://ugc.example.com/a/b?c=1".into(), ugcid: "5".into(), headers });
        for (key, value) in [("url_host", json!("me@evil.com")), ("url_host", json!("127.0.0.1:80/x")), ("url_host", json!("")), ("use_https", json!(false)), ("ugcid", json!(null))] {
            let mut bad = answer.clone();
            bad[key] = value;
            assert!(Place::read(&bad).is_err(), "{key}");
        }
    }

    #[test]
    fn success_is_a_number_or_a_text() {
        assert!(succeeded(&json!({"success": 1})) && succeeded(&json!({"success": "1"})) && succeeded(&json!({"success": true})));
        assert!(!succeeded(&json!({"success": 8})) && !succeeded(&json!({})));
    }
}
