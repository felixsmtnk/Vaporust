//! Group chats: the groups of the account, their channels and messages.

use super::*;
use steam_vent_proto::steammessages_chat_steamclient::{
    CChatRoom_GetMessageHistory_Request, CChatRoom_GetMyChatRoomGroups_Request, CChatRoom_SendChatMessage_Request,
    CChatRoom_SetSessionActiveChatRoomGroups_Request,
};

/// A channel of a group chat.
#[derive(Debug, Clone, Default)]
pub struct ChatChannel {
    pub chat_id: u64,
    pub name: String,
}

#[derive(Debug, Clone, Default)]
pub struct ChatGroup {
    pub group_id: u64,
    pub name: String,
    pub tagline: String,
    /// Empty if the group has no picture.
    pub avatar_url: String,
    pub members_online: u32,
    pub default_chat: u64,
    /// The default one first.
    pub channels: Vec<ChatChannel>,
    /// Account numbers of some members, to name a group that has no name.
    pub top_members: Vec<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct GroupMessage {
    /// The account number of the sender (SteamID64 is 76561197960265728 more).
    pub sender: u32,
    pub time: u32,
    pub ordinal: u32,
    pub text: String,
    pub deleted: bool,
    /// Written by Steam itself; there is no text then.
    pub event: Option<GroupEvent>,
}

/// EChatRoomServerMessage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupEvent {
    /// 1 renamed, 2 joined, 3 left, 4 kicked, 5 invited, 8 invite dismissed, 9 tagline, 10 avatar.
    pub kind: i32,
    pub text: String,
    /// Whom it is about, or 0.
    pub account: u32,
}

impl SteamClient {
    pub async fn my_chat_groups(&self) -> Result<Vec<ChatGroup>> {
        let request = CChatRoom_GetMyChatRoomGroups_Request::new();
        let answer = self.require_connection()?.service_method(request).await.context("Steam did not list the group chats")?;
        let group = |g: &steam_vent_proto::steammessages_chat_steamclient::CChatRoom_GetChatRoomGroupSummary_Response| {
            let mut channels: Vec<_> =
                g.chat_rooms.iter().map(|r| ChatChannel { chat_id: r.chat_id(), name: r.chat_name().to_string() }).collect();
            channels.sort_by_key(|c| c.chat_id != g.default_chat_id());
            let own_picture = Some(g.avatar_ugc_url()).filter(|u| !u.is_empty()).map(str::to_string);
            // Unlike pictures of people these exist as _32, _64 and _256.
            let picture = || friends::avatar_hex(g.chat_group_avatar_sha()).map(|h| format!("https://avatars.fastly.steamstatic.com/{h}_64.jpg"));
            ChatGroup {
                group_id: g.chat_group_id(),
                name: g.chat_group_name().to_string(),
                tagline: g.chat_group_tagline().to_string(),
                avatar_url: own_picture.or_else(picture).unwrap_or_default(),
                members_online: g.active_member_count(),
                default_chat: g.default_chat_id(),
                channels,
                top_members: g.top_members.clone(),
            }
        };
        Ok(answer.chat_room_groups.iter().filter_map(|g| g.group_summary.as_ref()).map(group).collect())
    }

    /// The last messages of a channel, the oldest first.
    pub async fn group_messages(&self, group: u64, chat: u64, max: u32) -> Result<Vec<GroupMessage>> {
        let mut request = CChatRoom_GetMessageHistory_Request::new();
        request.set_chat_group_id(group);
        request.set_chat_id(chat);
        request.set_max_count(max);
        // Those before this time: without it the list is empty.
        request.set_last_time(crate::core::time::now_unix() as u32);
        let answer = self.require_connection()?.service_method(request).await.context("Steam did not show the messages")?;
        let message = |m: &steam_vent_proto::steammessages_chat_steamclient::cchat_room_get_message_history_response::ChatMessage| GroupMessage {
            sender: m.sender(),
            time: m.server_timestamp(),
            ordinal: m.ordinal(),
            text: m.message().to_string(),
            deleted: m.deleted(),
            event: m.server_message.as_ref().map(|s| GroupEvent {
                kind: s.message() as i32,
                text: s.string_param().to_string(),
                account: s.accountid_param(),
            }),
        };
        let mut messages: Vec<_> = answer.messages.iter().map(message).collect();
        messages.sort_by_key(|m| (m.time, m.ordinal));
        Ok(messages)
    }

    pub async fn send_group_message(&self, group: u64, chat: u64, text: &str) -> Result<()> {
        let mut request = CChatRoom_SendChatMessage_Request::new();
        request.set_chat_group_id(group);
        request.set_chat_id(chat);
        request.set_message(text.to_string());
        request.set_echo_to_sender(true);
        self.require_connection()?.service_method(request).await.context("Steam did not send the message").map(|_| ())
    }

    /// These groups are open here: only for such groups Steam gives the history and new messages.
    pub async fn activate_chat_groups(&self, groups: &[u64]) -> Result<()> {
        let mut request = CChatRoom_SetSessionActiveChatRoomGroups_Request::new();
        request.chat_group_ids = groups.to_vec();
        request.chat_groups_data_requested = groups.to_vec();
        self.require_connection()?.service_method(request).await.context("Steam did not open the group chats").map(|_| ())
    }
}
