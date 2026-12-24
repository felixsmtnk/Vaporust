//! The friends list: who is on it, what they do and play, and changes to it.

use super::*;
use std::sync::{Mutex, RwLock};
use steam_vent::ReceivableMessage;
use super::rpc::{Numbered, OfGame};
use steam_vent_proto::steammessages_clientserver::{CMsgClientClanState, CMsgClientInviteToGame};
use steam_vent_proto::steammessages_clientserver_mms::CMsgClientMMSInviteToLobby;
use steam_vent_proto::steammessages_clientserver_friends::{
    CMsgClientAddFriend, CMsgClientAddFriendResponse, CMsgClientChangeStatus, CMsgClientFriendsList,
    CMsgClientPersonaState, CMsgClientPlayerNicknameList, CMsgClientRemoveFriend, CMsgClientRequestFriendData,
};
use tokio_stream::{Stream, StreamExt};

/// EFriendRelationship of an accepted friend.
const FRIEND: u32 = 3;

/// EClientPersonaStateFlag: status 1, name 2, presence 16, game 256, data of the game 512, rich presence 4096.
const WANTED: u32 = 1 | 2 | 16 | 256 | 512 | 4096;

/// Friends asked about at once. The answers come in a burst, and only 16 messages of a kind are kept
/// for a slow reader.
const ASK_AT_ONCE: usize = 8;
/// Silence after which the answers are over.
const ANSWERS_END: Duration = Duration::from_millis(500);

/// Sometimes Steam does not answer about everyone right after the login: ask about those without a
/// name again, this often and this many times.
const ASK_AGAIN: Duration = Duration::from_secs(5);
const ASK_AGAIN_TIMES: u32 = 6;

/// The status last announced, and in which session.
static ANNOUNCED: Mutex<Option<(i32, u32)>> = Mutex::new(None);

/// By SteamID64. The groups of the account are here too.
pub type Roster = HashMap<u64, Friend>;

/// What is known about a friend.
#[derive(Debug, Clone, Default)]
pub struct Friend {
    pub steam_id: u64,
    /// EFriendRelationship: 1 blocked, 2 asks to be a friend, 3 friend, 4 asked by us, 5 and 6 ignored.
    pub relationship: u32,
    pub persona_name: Option<String>,
    /// 0 offline, 1 online, 2 busy, 3 away, 4 snooze, 5 looking to trade, 6 looking to play.
    pub persona_state: Option<u32>,
    pub game_app_id: Option<u32>,
    pub game_name: Option<String>,
    pub avatar_hash: Option<String>,
    /// The name this account gave the friend.
    pub nickname: Option<String>,
    /// What the game says about the friend: the map, the score.
    pub rich_status: Option<String>,
    pub join: Option<JoinInfo>,
    /// When the friend was last online, unix time (0 - not known).
    pub last_seen: u32,
}

/// Where a friend plays, for "Join game".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct JoinInfo {
    pub server_ip: u32,
    pub server_port: u16,
    pub query_port: u16,
    pub lobby: u64,
    pub connect: String,
    /// Everything the game says about the friend.
    pub rich: Vec<(String, String)>,
}

impl Friend {
    fn new(steam_id: u64, relationship: u32) -> Self {
        Self { steam_id, relationship, ..Default::default() }
    }

    /// An accepted friend, not a group.
    pub fn is_friend(&self) -> bool {
        self.relationship == FRIEND && !is_group(self.steam_id)
    }

    /// A game started, changed or ended.
    pub fn set_game(&mut self, app: Option<u32>) {
        if self.game_app_id != app {
            self.game_app_id = app;
            self.game_name = None;
            self.rich_status = None;
            self.join = None;
        }
    }
}

/// The SteamID of a group (account type 7), not of a person.
fn is_group(steam_id: u64) -> bool {
    (steam_id >> 52) & 0xF == 7
}

fn text(s: &str) -> Option<String> {
    Some(s.trim()).filter(|s| !s.is_empty()).map(str::to_string)
}

/// The avatar as it stands in its address; None if there is none.
pub(super) fn avatar_hex(hash: &[u8]) -> Option<String> {
    hash.iter().any(|&b| b != 0).then(|| hex::encode(hash))
}

/// The whole list, or changes to it. What is known about those who stay is kept.
fn apply_list(roster: &mut Roster, msg: &CMsgClientFriendsList) {
    if !msg.bincremental() {
        let there: HashSet<u64> = msg.friends.iter().map(|f| f.ulfriendid()).collect();
        roster.retain(|id, _| there.contains(id));
    }
    for f in &msg.friends {
        let (id, relationship) = (f.ulfriendid(), f.efriendrelationship());
        if relationship == 0 {
            roster.remove(&id);
        } else {
            roster.entry(id).or_insert_with(|| Friend::new(id, 0)).relationship = relationship;
        }
    }
}

/// News about friends. Only the fields that came are changed.
fn apply_personas(roster: &mut Roster, msg: &CMsgClientPersonaState) {
    for news in &msg.friends {
        let friend = roster.entry(news.friendid()).or_insert_with(|| Friend::new(news.friendid(), 0));
        if let Some(name) = text(news.player_name()) {
            friend.persona_name = Some(name);
        }
        if news.has_persona_state() {
            friend.persona_state = Some(news.persona_state());
        }
        if let Some(hash) = avatar_hex(news.avatar_hash()) {
            friend.avatar_hash = Some(hash);
        }
        if news.has_game_played_app_id() {
            friend.set_game(Some(news.game_played_app_id()).filter(|&app| app != 0));
        }
        if friend.game_app_id.is_none() {
            continue;
        }
        if news.has_game_name() {
            friend.game_name = text(news.game_name());
        }
        let rich = &news.rich_presence;
        if rich.is_empty() && !news.has_game_server_ip() && !news.has_game_lobby_id() {
            continue;
        }
        let join = friend.join.get_or_insert_default();
        if news.has_game_server_ip() {
            join.server_ip = news.game_server_ip();
            join.server_port = news.game_server_port() as u16;
            join.query_port = news.query_port() as u16;
        }
        if news.has_game_lobby_id() {
            join.lobby = news.game_lobby_id();
        }
        if !rich.is_empty() {
            let find = |key: &str| rich.iter().find(|kv| kv.key().eq_ignore_ascii_case(key)).and_then(|kv| text(kv.value()));
            join.connect = find("connect").unwrap_or_default();
            join.rich = rich.iter().map(|kv| (kv.key().to_string(), kv.value().to_string())).collect();
            // With "#" it is a name of a text of the game, not the text.
            friend.rich_status = find("status").filter(|s| !s.starts_with('#'));
        }
    }
}

fn apply_nicknames(roster: &mut Roster, msg: &CMsgClientPlayerNicknameList) {
    for n in &msg.nicknames {
        let friend = roster.entry(n.steamid()).or_insert_with(|| Friend::new(n.steamid(), 0));
        friend.nickname = text(n.nickname()).filter(|_| !msg.removal());
    }
}

fn apply_group(roster: &mut Roster, msg: &CMsgClientClanState) {
    if let (Some(name), Some(group)) = (text(msg.name_info.clan_name()), roster.get_mut(&msg.steamid_clan())) {
        group.persona_name = Some(name);
    }
}

/// Steam sends the list once, right after the login, before anyone listens for it: take it out of
/// what the connection has put aside.
fn take_early(connection: &Connection, roster: &mut Roster) {
    let early = connection.take_unprocessed();
    // The list goes first: it decides who is in the roster.
    let (lists, other): (Vec<_>, Vec<_>) = early.into_iter().partition(|m| m.kind == CMsgClientFriendsList::KIND);
    for list in lists.into_iter().filter_map(|m| m.into_message().ok()) {
        apply_list(roster, &list);
    }
    for m in other {
        if m.kind == CMsgClientPersonaState::KIND {
            m.into_message().map(|m| apply_personas(roster, &m)).ok();
        } else if m.kind == CMsgClientPlayerNicknameList::KIND {
            m.into_message().map(|m| apply_nicknames(roster, &m)).ok();
        } else if m.kind == CMsgClientClanState::KIND {
            m.into_message().map(|m| apply_group(roster, &m)).ok();
        }
    }
}

type Shared = Arc<RwLock<Roster>>;

fn change<T>(roster: &Shared, f: impl FnOnce(&mut Roster) -> T) -> T {
    f(&mut roster.write().unwrap_or_else(|e| e.into_inner()))
}

fn ids(roster: &Shared, which: impl Fn(&Friend) -> bool) -> Vec<u64> {
    let roster = roster.read().unwrap_or_else(|e| e.into_inner());
    roster.values().filter(|f| which(f)).map(|f| f.steam_id).collect()
}

impl SteamClient {
    /// Show a status to the friends (EPersonaState: 1 online, 7 invisible). Before this Steam sends
    /// neither what the friends do nor their messages.
    pub async fn announce_persona(&self, status: u32) -> Result<()> {
        let connection = self.require_connection()?;
        let now = Some((connection.session_id(), status));
        if *ANNOUNCED.lock().unwrap_or_else(|e| e.into_inner()) == now {
            // Steam slows down those who repeat themselves.
            return Ok(());
        }
        let mut change = CMsgClientChangeStatus::new();
        change.set_persona_state(status);
        change.set_need_persona_response(true);
        connection.send(change).await.context("the status is not sent")?;
        *ANNOUNCED.lock().unwrap_or_else(|e| e.into_inner()) = now;
        Ok(())
    }

    /// The status last announced in this session.
    pub(super) fn announced_status(&self) -> Option<u32> {
        let session = self.connection.as_ref()?.session_id();
        ANNOUNCED.lock().unwrap_or_else(|e| e.into_inner()).filter(|a| a.0 == session).map(|a| a.1)
    }

    /// Ask Steam to send what these people do. False: not possible yet. Before the status is announced
    /// such an answer spoils the lists of other programs of the account.
    pub(super) async fn ask_status(&self, people: &[u64]) -> Result<bool> {
        if self.announced_status().is_none() {
            return Ok(false);
        }
        let mut question = CMsgClientRequestFriendData::new();
        question.set_persona_state_requested(WANTED);
        question.friends = people.to_vec();
        self.require_connection()?.send(question).await?;
        Ok(true)
    }

    /// Ask about these people and take in the answers.
    async fn ask_about<M>(
        &self,
        people: &[u64],
        answers: &mut (impl Stream<Item = std::result::Result<M, steam_vent::NetworkError>> + Unpin),
        mut take: impl FnMut(&M),
    ) -> Result<()> {
        for some in people.chunks(ASK_AT_ONCE) {
            if !self.ask_status(some).await? {
                break;
            }
            while let Ok(Some(answer)) = tokio::time::timeout(ANSWERS_END, answers.next()).await {
                answer.iter().for_each(&mut take);
            }
        }
        Ok(())
    }

    /// Keep `roster` current until the connection ends.
    pub async fn run_friends_watcher(&self, roster: Shared) -> Result<()> {
        let connection = self.require_connection_owned()?;
        let mut lists = connection.on::<CMsgClientFriendsList>();
        let mut personas = connection.on::<CMsgClientPersonaState>();
        let mut nicknames = connection.on::<CMsgClientPlayerNicknameList>();
        let mut groups = connection.on::<CMsgClientClanState>();
        change(&roster, |r| take_early(&connection, r));

        self.ask_about(&ids(&roster, Friend::is_friend), &mut personas, |m| change(&roster, |r| apply_personas(r, m))).await?;
        let nameless = |f: &Friend| f.persona_name.is_none();
        let new_groups = ids(&roster, |f| is_group(f.steam_id) && nameless(f));
        self.ask_about(&new_groups, &mut groups, |m| change(&roster, |r| apply_group(r, m))).await?;

        let mut again = tokio::time::interval_at(tokio::time::Instant::now() + ASK_AGAIN, ASK_AGAIN);
        let mut times = ASK_AGAIN_TIMES;
        loop {
            // An error in a stream: some messages were missed. The end of one: no connection any more.
            let ask = tokio::select! {
                _ = again.tick(), if times > 0 => {
                    let people = ids(&roster, |f| f.is_friend() && nameless(f));
                    times = if people.is_empty() { 0 } else { times - 1 };
                    people
                }
                list = lists.next() => {
                    let Some(list) = list else { return Ok(()) };
                    let Ok(list) = list else { continue };
                    let before: HashSet<u64> = ids(&roster, Friend::is_friend).into_iter().collect();
                    change(&roster, |r| apply_list(r, &list));
                    ids(&roster, |f| f.is_friend() && !before.contains(&f.steam_id))
                }
                news = personas.next() => {
                    let Some(news) = news else { return Ok(()) };
                    news.iter().for_each(|m| change(&roster, |r| apply_personas(r, m)));
                    continue;
                }
                Some(names) = nicknames.next() => {
                    names.iter().for_each(|m| change(&roster, |r| apply_nicknames(r, m)));
                    continue;
                }
                Some(group) = groups.next() => {
                    group.iter().for_each(|m| change(&roster, |r| apply_group(r, m)));
                    continue;
                }
            };
            self.ask_about(&ask, &mut personas, |m| change(&roster, |r| apply_personas(r, m))).await?;
        }
    }

    /// Ask someone to be a friend, or accept their request. Returns their name, if Steam tells it.
    pub async fn add_friend(&self, steam_id: u64) -> Result<Option<String>> {
        let mut request = CMsgClientAddFriend::new();
        request.set_steamid_to_add(steam_id);
        let answer = self.require_connection()?.job::<_, CMsgClientAddFriendResponse>(request);
        let answer = tokio::time::timeout(Duration::from_secs(15), answer).await.context("Steam does not answer")??;
        match answer.eresult() {
            1 => Ok(text(answer.persona_name_added())),
            15 => bail!("this person blocked you or does not take requests"),
            25 => bail!("the friends list is full"),
            84 => bail!("too many requests: try later"),
            other => bail!("Steam refused the request (code {other})"),
        }
    }

    /// Ask what this account itself plays now: the answer comes to the roster under its own number.
    pub async fn ask_own_game(&self) -> Result<()> {
        let me = u64::from(self.require_connection()?.steam_id());
        self.ask_status(&[me]).await.map(|_| ())
    }

    /// Invite a friend into the game this account plays: into its lobby, or by the words with which the
    /// game joins ("connect"). Steam writes the invitation into the chat of both.
    pub async fn invite_to_game(&self, friend: u64, app: u32, lobby: u64, connect: &str) -> Result<()> {
        let connection = self.require_connection()?;
        if lobby != 0 {
            let mut invite = CMsgClientMMSInviteToLobby::new();
            invite.set_steam_id_lobby(lobby);
            invite.set_steam_id_user_invited(friend);
            connection.send(OfGame(app, Numbered::<_, 6621>(invite))).await?;
        } else {
            let mut invite = CMsgClientInviteToGame::new();
            invite.set_steam_id_src(u64::from(connection.steam_id()));
            invite.set_steam_id_dest(friend);
            invite.set_connect_string(connect.to_string());
            connection.send(OfGame(app, Numbered::<_, 7005>(invite))).await?;
        }
        Ok(())
    }

    /// Remove a friend, or turn down a request. Steam does not answer this.
    pub async fn remove_friend(&self, steam_id: u64) -> Result<()> {
        let mut request = CMsgClientRemoveFriend::new();
        request.set_friendid(steam_id);
        Ok(self.require_connection()?.send(request).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use steam_vent_proto::steammessages_clientserver_friends::{
        cmsg_client_friends_list, cmsg_client_persona_state, cmsg_client_player_nickname_list,
    };

    const ME: u64 = 76_561_198_000_000_001;
    const GROUP: u64 = 103_582_791_430_000_001;

    fn list(incremental: bool, friends: &[(u64, u32)]) -> CMsgClientFriendsList {
        let mut msg = CMsgClientFriendsList::new();
        msg.set_bincremental(incremental);
        for &(id, relationship) in friends {
            let mut f = cmsg_client_friends_list::Friend::new();
            f.set_ulfriendid(id);
            f.set_efriendrelationship(relationship);
            msg.friends.push(f);
        }
        msg
    }

    fn news(change: impl FnOnce(&mut cmsg_client_persona_state::Friend)) -> CMsgClientPersonaState {
        let mut f = cmsg_client_persona_state::Friend::new();
        f.set_friendid(ME);
        change(&mut f);
        let mut msg = CMsgClientPersonaState::new();
        msg.friends.push(f);
        msg
    }

    fn says(f: &mut cmsg_client_persona_state::Friend, key: &str, value: &str) {
        let mut kv = cmsg_client_persona_state::friend::KV::new();
        kv.set_key(key.into());
        kv.set_value(value.into());
        f.rich_presence.push(kv);
    }

    #[test]
    fn a_whole_list_replaces_and_a_part_adds() {
        let mut r = Roster::new();
        apply_list(&mut r, &list(false, &[(ME, 3), (2, 2), (GROUP, 3)]));
        assert!(r[&ME].is_friend() && !r[&2].is_friend() && !r[&GROUP].is_friend());
        apply_personas(&mut r, &news(|f| f.set_player_name(" Ann ".into())));
        apply_list(&mut r, &list(true, &[(2, 0), (5, 3)]));
        assert_eq!(r.len(), 3);
        apply_list(&mut r, &list(false, &[(ME, 3)]));
        assert_eq!((r.len(), r[&ME].persona_name.as_deref()), (1, Some("Ann")));
    }

    #[test]
    fn a_game_starts_and_ends() {
        let mut r = Roster::new();
        apply_personas(&mut r, &news(|f| {
            f.set_persona_state(1);
            f.set_game_played_app_id(10);
            f.set_game_name("Game".into());
            f.set_game_lobby_id(77);
            says(f, "Status", "Map 1");
            says(f, "connect", "+connect 1.2.3.4");
        }));
        let friend = r[&ME].clone();
        let join = friend.join.unwrap();
        assert_eq!((friend.game_app_id, friend.game_name.as_deref(), friend.rich_status.as_deref()), (Some(10), Some("Game"), Some("Map 1")));
        assert_eq!((join.lobby, join.connect.as_str(), join.rich.len()), (77, "+connect 1.2.3.4", 2));
        // Nothing about the game: it goes on.
        apply_personas(&mut r, &news(|f| f.set_persona_state(3)));
        assert_eq!((r[&ME].game_app_id, r[&ME].persona_state), (Some(10), Some(3)));
        apply_personas(&mut r, &news(|f| says(f, "status", "#Menu")));
        assert_eq!(r[&ME].rich_status, None);
        apply_personas(&mut r, &news(|f| f.set_game_played_app_id(0)));
        assert!(r[&ME].game_app_id.is_none() && r[&ME].game_name.is_none() && r[&ME].join.is_none());
    }

    #[test]
    fn avatars_and_nicknames() {
        assert_eq!(avatar_hex(&[0; 20]), None);
        assert_eq!(avatar_hex(&[0, 171]), Some("00ab".into()));
        let mut r = Roster::new();
        let mut msg = CMsgClientPlayerNicknameList::new();
        let mut n = cmsg_client_player_nickname_list::PlayerNickname::new();
        n.set_steamid(ME);
        n.set_nickname("Bob".into());
        msg.nicknames.push(n);
        apply_nicknames(&mut r, &msg);
        assert_eq!(r[&ME].nickname.as_deref(), Some("Bob"));
        msg.set_removal(true);
        apply_nicknames(&mut r, &msg);
        assert_eq!(r[&ME].nickname, None);
    }

    #[test]
    fn groups_get_their_names() {
        let mut r = Roster::from([(GROUP, Friend::new(GROUP, 3))]);
        let mut msg = CMsgClientClanState::new();
        msg.set_steamid_clan(GROUP);
        msg.name_info.mut_or_insert_default().set_clan_name("Club".into());
        apply_group(&mut r, &msg);
        assert_eq!(r[&GROUP].persona_name.as_deref(), Some("Club"));
    }
}
