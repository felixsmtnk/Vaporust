//! Connections: ISteamNetworkingSockets, ISteamNetworkingMessages, ISteamNetworkingUtils and the older
//! ISteamNetworking.
//!
//! Only within the game itself. Many games run their "server" in the same process and connect to it
//! also when one plays alone: that has to work. Connections to other players need tickets and signals
//! from Steam and fail right away, with a reason.

use crate::game::{self, Bytes, NO_CONNECTION, OK, game, give, give_bytes, give_text, read_bytes, read_text};
use crate::layout::{Fp, This};
use std::collections::{HashMap, VecDeque};
use std::ffi::{c_char, c_void};
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

pub fn find(interface: &str, name: &str) -> Option<Fp> {
    match interface {
        "ISteamNetworkingSockets" => crate::methods!(name, {
            "CreateListenSocketIP" => listen_ip,
            "ConnectByIPAddress" => connect_ip,
            "CreateListenSocketP2P" => listen_p2p,
            "ConnectP2P" => connect_p2p,
            "AcceptConnection" => accept,
            "CloseConnection" => close,
            "CloseListenSocket" => close_listen,
            "SetConnectionUserData" => set_user_data,
            "GetConnectionUserData" => user_data,
            "SetConnectionName" => set_name,
            "GetConnectionName" => connection_name,
            "SendMessageToConnection" => send,
            "SendMessages" => send_many,
            "FlushMessagesOnConnection" | "ConfigureConnectionLanes" => known,
            "ReceiveMessagesOnConnection" => receive,
            "GetConnectionInfo" => info,
            "GetQuickConnectionStatus" | "GetConnectionRealTimeStatus" => status,
            "GetDetailedConnectionStatus" => detailed_status,
            "CreateSocketPair" => pair,
            "GetIdentity" => my_identity,
            "InitAuthentication" => init_auth,
            "GetAuthenticationStatus" => auth_status,
            "CreatePollGroup" => new_group,
            "DestroyPollGroup" => drop_group,
            "SetConnectionPollGroup" => set_group,
            "ReceiveMessagesOnPollGroup" => receive_group,
            "RunCallbacks" => run_callbacks,
        }),
        "ISteamNetworkingMessages" => crate::methods!(name, {
            "SendMessageToUser" => send_to_user,
            "ReceiveMessagesOnChannel" => receive_channel,
            "AcceptSessionWithUser" => is_me,
            "CloseSessionWithUser" => close_session,
            "CloseChannelWithUser" => close_channel,
            "GetSessionConnectionInfo" => session_info,
        }),
        "ISteamNetworkingUtils" => crate::methods!(name, {
            "AllocateMessage" => allocate,
            "GetRelayNetworkStatus" => relay_status,
            "CheckPingDataUpToDate" => check_ping,
            "GetLocalPingLocation" => ping_location,
            "EstimatePingTimeBetweenTwoLocations" | "EstimatePingTimeFromLocalHost" => usual_ping,
            "ConvertPingLocationToString" => ping_to_text,
            "ParsePingLocationString" => ping_from_text,
            "GetPingToDataCenter" | "GetDirectPingToPOP" | "GetConfigValue" => minus_one,
            "GetLocalTimestamp" => timestamp,
            "GetIPv4FakeIPType" => crate::account::one,
            "SetConfigValue" => set_config,
        }),
        "ISteamNetworking" => crate::methods!(name, {
            "SendP2PPacket" => old_send,
            "IsP2PPacketAvailable" => old_waiting,
            "ReadP2PPacket" => old_read,
            "AcceptP2PSessionWithUser" => old_is_me,
            "CloseP2PSessionWithUser" => old_close,
            "GetP2PSessionState" => old_state,
            "AllowP2PPacketRelay" => crate::account::yes,
        }),
        _ => None,
    }
}

const STATUS_CHANGED: i32 = 1221;
const AUTH_STATUS: i32 = 1222;
const SESSION_FAILED: i32 = 1252;
const RELAY_STATUS: i32 = 1281;
const OLD_FAILED: i32 = 1203;

/// ESteamNetworkingConnectionState.
const NONE: i32 = 0;
const CONNECTING: i32 = 1;
const CONNECTED: i32 = 3;
const CLOSED_BY_PEER: i32 = 4;
const PROBLEM: i32 = 5;

/// ESteamNetConnectionEnd: closed by the game; something else.
const END_APP: i32 = 1000;
const END_OTHER: i32 = 5001;

const INVALID_PARAM: i32 = 8;
const INVALID_STATE: i32 = 11;
const LIMIT_EXCEEDED: i32 = 25;

/// ESteamNetworkingAvailability: ready.
const AVAILABLE: i32 = 100;

const IDENTITY: usize = 136;
const INFO: usize = 696;
const REAL_TIME: usize = 120;
/// k_cbMaxSteamNetworkingSocketsMessageSizeSend.
const LONGEST: usize = 512 * 1024;
/// Not collected by the game: more are dropped.
const MOST_WAITING: usize = 65536;

const NOT_HERE: &str = "Vaporust connects a game only with itself";

/// Where one listens and connects to.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Door {
    Virtual(i32),
    Port(u16),
}

#[derive(Default)]
struct Conn {
    /// The other end, 0 - gone or never was.
    other: u32,
    listen: u32,
    state: i32,
    end: (i32, String),
    user_data: i64,
    name: String,
    group: u32,
    /// The game's function for news of this connection.
    callback: usize,
    waiting: VecDeque<Received>,
    sent: i64,
}

struct Received {
    conn: u32,
    data: Vec<u8>,
    number: i64,
    channel: i32,
    user_data: i64,
    /// The order over all connections.
    order: u64,
}

/// News for the game: the callback, the data, the game's function (0 - an ordinary message).
type Event = (i32, Vec<u8>, usize);

#[derive(Default)]
struct Net {
    me: u64,
    last: u32,
    order: u64,
    conns: HashMap<u32, Conn>,
    listens: HashMap<u32, (Door, usize)>,
    groups: Vec<u32>,
    /// Messages of the player to themselves, by the channel; the older interface has its own.
    channels: HashMap<i32, VecDeque<Received>>,
    old: HashMap<i32, VecDeque<Vec<u8>>>,
    /// The game's functions for everything: ESteamNetworkingConfigValue 201-205.
    callbacks: [usize; 5],
    events: Vec<Event>,
}

/// SteamNetworkingIdentity of a player.
fn identity(user: u64) -> Vec<u8> {
    let b = Bytes::new(IDENTITY);
    if user == 0 { b.done() } else { b.i32(0, 16).i32(4, 8).u64(8, user).done() }
}

/// The player in an identity, 0 - something else.
fn user_of(p: *const u8) -> u64 {
    match read_bytes(p, 16) {
        [16, 0, 0, 0, _, _, _, _, id @ ..] => u64::from_le_bytes(id.try_into().unwrap_or_default()),
        _ => 0,
    }
}

/// SteamNetworkingIPAddr: 16 bytes of IPv6 and the port.
fn address_of(p: *const u8) -> Option<SocketAddr> {
    let d = read_bytes(p, 18);
    let ip = Ipv6Addr::from(<[u8; 16]>::try_from(d.get(..16)?).ok()?);
    Some(SocketAddr::new(ip.to_ipv4_mapped().map_or(IpAddr::V6(ip), IpAddr::V4), u16::from_le_bytes([d[16], d[17]])))
}

impl Net {
    fn number(&mut self) -> u32 {
        self.last += 1;
        self.last
    }

    /// SteamNetConnectionInfo_t.
    fn info(&self, h: u32) -> Vec<u8> {
        let Some(c) = self.conns.get(&h) else { return vec![0; INFO] };
        // Neither signed nor encrypted: it does not leave the game.
        let flags = 2 | 4;
        let name = if c.name.is_empty() { format!("#{h}") } else { c.name.clone() };
        let b = Bytes::new(INFO).put(0, &identity(if c.state == PROBLEM { 0 } else { self.me })).u64(136, c.user_data as u64).u32(144, c.listen);
        b.i32(176, c.state).i32(180, c.end.0).text(184, 128, &c.end.1).text(312, 128, &name).i32(440, flags).done()
    }

    fn turn(&mut self, h: u32, state: i32, end: (i32, &str)) {
        let Some(c) = self.conns.get_mut(&h) else { return };
        let before = std::mem::replace(&mut c.state, state);
        if before == state {
            return;
        }
        if end.0 != 0 {
            c.end = (end.0, end.1.into());
        }
        let f = if c.callback != 0 { c.callback } else { self.callbacks[0] };
        let data = Bytes::new(712).u32(0, h).put(8, &self.info(h)).i32(704, before).done();
        self.events.push((STATUS_CHANGED, data, f));
    }

    fn listen(&mut self, door: Door, callback: usize) -> u32 {
        let h = self.number();
        self.listens.insert(h, (door, callback));
        h
    }

    /// `here` - to this game itself.
    fn connect(&mut self, here: bool, door: Door, callback: usize) -> u32 {
        let h = self.number();
        self.conns.insert(h, Conn { callback, ..Default::default() });
        self.turn(h, CONNECTING, (0, ""));
        let server = self.listens.iter().find(|(_, l)| l.0 == door).map(|(n, l)| (*n, l.1));
        let Some((listen, callback)) = server.filter(|_| here) else {
            self.turn(h, PROBLEM, (END_OTHER, if here { "nobody listens there" } else { NOT_HERE }));
            return h;
        };
        let other = self.number();
        self.conns.insert(other, Conn { other: h, listen, callback, ..Default::default() });
        if let Some(c) = self.conns.get_mut(&h) {
            c.other = other;
        }
        self.turn(other, CONNECTING, (0, ""));
        h
    }

    fn accept(&mut self, h: u32) -> i32 {
        let Some(c) = self.conns.get(&h) else { return INVALID_PARAM };
        if c.listen == 0 || c.state != CONNECTING {
            return INVALID_STATE;
        }
        let other = c.other;
        self.turn(h, CONNECTED, (0, ""));
        self.turn(other, CONNECTED, (0, ""));
        OK
    }

    fn close(&mut self, h: u32, reason: i32, why: &str) -> bool {
        let Some(c) = self.conns.remove(&h) else { return false };
        self.turn(c.other, CLOSED_BY_PEER, (if reason == 0 { END_APP } else { reason }, why));
        if let Some(o) = self.conns.get_mut(&c.other) {
            o.other = 0;
        }
        true
    }

    fn close_listen(&mut self, h: u32) -> bool {
        let was = self.listens.remove(&h).is_some();
        let from: Vec<u32> = self.conns.iter().filter(|(_, c)| was && c.listen == h).map(|(n, _)| *n).collect();
        for c in from {
            self.close(c, END_APP, "the server stopped");
        }
        was
    }

    fn pair(&mut self) -> (u32, u32) {
        let (a, b) = (self.number(), self.number());
        self.conns.insert(a, Conn { state: CONNECTED, other: b, ..Default::default() });
        self.conns.insert(b, Conn { state: CONNECTED, other: a, ..Default::default() });
        (a, b)
    }

    /// EResult and the number of the message.
    fn send(&mut self, h: u32, data: &[u8]) -> (i32, i64) {
        let Some(c) = self.conns.get_mut(&h).filter(|_| data.len() <= LONGEST) else { return (INVALID_PARAM, 0) };
        match c.state {
            CONNECTING | CONNECTED => {}
            CLOSED_BY_PEER | PROBLEM => return (NO_CONNECTION, 0),
            _ => return (INVALID_STATE, 0),
        }
        c.sent += 1;
        let (to, number) = (c.other, c.sent);
        self.order += 1;
        let Some(o) = self.conns.get_mut(&to) else { return (NO_CONNECTION, 0) };
        if o.waiting.len() >= MOST_WAITING {
            return (LIMIT_EXCEEDED, 0);
        }
        // Also before it is accepted: it waits there.
        o.waiting.push_back(Received { conn: to, data: data.to_vec(), number, channel: 0, user_data: o.user_data, order: self.order });
        (OK, number)
    }

    fn receive(&mut self, h: u32, most: usize) -> Option<Vec<Received>> {
        let c = self.conns.get_mut(&h)?;
        let n = if c.state == CONNECTING { 0 } else { c.waiting.len().min(most) };
        Some(c.waiting.drain(..n).collect())
    }

    fn receive_group(&mut self, group: u32, most: usize) -> Option<Vec<Received>> {
        self.groups.contains(&group).then_some(())?;
        let mut out = Vec::new();
        while out.len() < most {
            let first = |c: &Conn| c.waiting.front().filter(|_| c.group == group && c.state != CONNECTING).map(|m| m.order);
            let next = self.conns.iter().filter_map(|(h, c)| first(c).map(|o| (o, *h))).min();
            let Some(c) = next.and_then(|(_, h)| self.conns.get_mut(&h)) else { break };
            out.extend(c.waiting.pop_front());
        }
        Some(out)
    }
}

fn net() -> MutexGuard<'static, Net> {
    static NET: LazyLock<Mutex<Net>> = LazyLock::new(Mutex::default);
    let me = game().me();
    let mut n = NET.lock().unwrap_or_else(|e| e.into_inner());
    n.me = me;
    n
}

/// Something with the connections, and the news after it to the game.
fn with<R>(f: impl FnOnce(&mut Net) -> R) -> R {
    let (r, events) = {
        let mut n = net();
        let r = f(&mut n);
        (r, std::mem::take(&mut n.events))
    };
    events.into_iter().for_each(tell);
    r
}

fn tell((callback, mut data, f): Event) {
    if f == 0 {
        game().post(callback, data);
        return;
    }
    game::on_game_thread(move || {
        let f: extern "C" fn(*mut c_void) = unsafe { std::mem::transmute(f) };
        f(data.as_mut_ptr().cast());
    });
}

// ---------- SteamNetworkingMessage_t ----------

#[repr(C)]
pub struct Message {
    data: *mut u8,
    size: i32,
    conn: u32,
    peer: [u8; IDENTITY],
    conn_user_data: i64,
    time: i64,
    number: i64,
    free_data: Option<extern "C" fn(*mut Message)>,
    release: extern "C" fn(*mut Message),
    channel: i32,
    flags: i32,
    user_data: i64,
    lane: u16,
}

/// The message and its bytes: the game may change the size or the bytes for its own, ours are freed
/// with the size they were made with.
#[repr(C)]
struct Owned {
    message: Message,
    data: Box<[u8]>,
}

extern "C" fn nothing_to_free(_: *mut Message) {}

extern "C" fn release(m: *mut Message) {
    if m.is_null() {
        return;
    }
    if let Some(free) = unsafe { (*m).free_data } {
        free(m);
    }
    drop(unsafe { Box::from_raw(m.cast::<Owned>()) });
}

fn new_message(data: Vec<u8>) -> *mut Message {
    let mut data = data.into_boxed_slice();
    let message = Message {
        data: data.as_mut_ptr(),
        size: data.len() as i32,
        conn: 0,
        peer: [0; IDENTITY],
        conn_user_data: 0,
        time: 0,
        number: 0,
        free_data: Some(nothing_to_free),
        release,
        channel: 0,
        flags: 0,
        user_data: 0,
        lane: 0,
    };
    Box::into_raw(Box::new(Owned { message, data })).cast()
}

/// -1 for None: no such connection.
fn hand_out(messages: Option<Vec<Received>>, to: *mut *mut Message) -> i32 {
    let Some(messages) = messages else { return -1 };
    let (time, me) = (now(), identity(game().me()));
    let n = messages.len();
    for (i, r) in messages.into_iter().enumerate() {
        let m = new_message(r.data);
        unsafe {
            (*m).conn = r.conn;
            (*m).peer.copy_from_slice(&me);
            (*m).conn_user_data = r.user_data;
            (*m).time = time;
            (*m).number = r.number;
            (*m).channel = r.channel;
            to.add(i).write_unaligned(m);
        }
    }
    n as i32
}

/// Room for this many, none without a place to put them.
fn room(to: *mut *mut Message, most: i32) -> usize {
    if to.is_null() { 0 } else { most.max(0) as usize }
}

/// Microseconds, never 0.
fn now() -> i64 {
    game().started.elapsed().as_micros() as i64 + 1
}

// ---------- Sockets ----------

/// ESteamNetworkingConfigValue: the first of the functions, and the type "an address".
const FIRST_CALLBACK: i32 = 201;
const TYPE_ADDRESS: i32 = 5;

/// The function for news among the options (SteamNetworkingConfigValue_t: what, type, 8 bytes).
fn callback_in(n: i32, options: *const u8) -> usize {
    let all = read_bytes(options, n.max(0) as usize * 16);
    let of = |o: &[u8]| (o[..4] == FIRST_CALLBACK.to_le_bytes() && o[4..8] == TYPE_ADDRESS.to_le_bytes()).then(|| o[8..].try_into().map_or(0, usize::from_le_bytes));
    all.chunks_exact(16).find_map(of).unwrap_or(0)
}

extern "C" fn listen_ip(_: This, address: *const u8, n: i32, options: *const u8) -> u32 {
    let port = address_of(address).map_or(0, |a| a.port());
    with(|x| x.listen(Door::Port(port), callback_in(n, options)))
}

extern "C" fn connect_ip(_: This, address: *const u8, n: i32, options: *const u8) -> u32 {
    let to = address_of(address);
    let here = to.is_some_and(|a| a.ip().is_loopback());
    with(|x| x.connect(here, Door::Port(to.map_or(0, |a| a.port())), callback_in(n, options)))
}

extern "C" fn listen_p2p(_: This, port: i32, n: i32, options: *const u8) -> u32 {
    with(|x| x.listen(Door::Virtual(port), callback_in(n, options)))
}

extern "C" fn connect_p2p(_: This, who: *const u8, port: i32, n: i32, options: *const u8) -> u32 {
    let to = user_of(who);
    with(|x| x.connect(to != 0 && to == x.me, Door::Virtual(port), callback_in(n, options)))
}

extern "C" fn accept(_: This, h: u32) -> i32 {
    with(|x| x.accept(h))
}

extern "C" fn close(_: This, h: u32, reason: i32, why: *const c_char, _linger: bool) -> bool {
    let why = read_text(why);
    with(|x| x.close(h, reason, &why))
}

extern "C" fn close_listen(_: This, h: u32) -> bool {
    with(|x| x.close_listen(h))
}

extern "C" fn set_user_data(_: This, h: u32, v: i64) -> bool {
    net().conns.get_mut(&h).map(|c| c.user_data = v).is_some()
}

extern "C" fn user_data(_: This, h: u32) -> i64 {
    net().conns.get(&h).map_or(-1, |c| c.user_data)
}

extern "C" fn set_name(_: This, h: u32, name: *const c_char) {
    if let Some(c) = net().conns.get_mut(&h) {
        c.name = read_text(name);
    }
}

extern "C" fn connection_name(_: This, h: u32, to: *mut c_char, room: i32) -> bool {
    net().conns.get(&h).map(|c| give_text(to, room.max(0) as usize, &c.name)).is_some()
}

extern "C" fn send(_: This, h: u32, data: *const u8, len: u32, _flags: i32, number: *mut i64) -> i32 {
    let (result, n) = with(|x| x.send(h, read_bytes(data, len as usize)));
    give(number, n);
    result
}

/// Takes the messages over, sent or not.
extern "C" fn send_many(_: This, n: i32, messages: *const *mut Message, results: *mut i64) {
    for i in 0..if messages.is_null() { 0 } else { n.max(0) as usize } {
        let m = unsafe { messages.add(i).read_unaligned() };
        if m.is_null() {
            continue;
        }
        let (h, data) = unsafe { ((*m).conn, read_bytes((*m).data, (*m).size.max(0) as usize)) };
        let (result, number) = with(|x| x.send(h, data));
        if !results.is_null() {
            give(results.wrapping_add(i), if result == OK { number } else { -(result as i64) });
        }
        unsafe { ((*m).release)(m) };
    }
}

extern "C" fn known(_: This, h: u32) -> i32 {
    if net().conns.contains_key(&h) { OK } else { INVALID_PARAM }
}

extern "C" fn receive(_: This, h: u32, to: *mut *mut Message, most: i32) -> i32 {
    let got = net().receive(h, room(to, most));
    hand_out(got, to)
}

extern "C" fn info(_: This, h: u32, to: *mut u8) -> bool {
    let n = net();
    n.conns.contains_key(&h) && give_bytes(to, INFO, &n.info(h))
}

/// SteamNetConnectionRealTimeStatus_t: no delay, nothing lost.
fn real_time(state: i32) -> Vec<u8> {
    let all_well = 1.0_f32.to_bits();
    Bytes::new(REAL_TIME).i32(0, state).u32(8, all_well).u32(12, all_well).i32(32, 1_000_000).done()
}

/// "true" of the older method and "OK" of the newer one are both 1.
extern "C" fn status(_: This, h: u32, to: *mut u8) -> i32 {
    let Some(state) = net().conns.get(&h).map(|c| c.state) else { return 0 };
    give_bytes(to, REAL_TIME, &real_time(state));
    OK
}

/// 0 - written, more - the room it needs.
extern "C" fn detailed_status(_: This, h: u32, to: *mut c_char, room: i32) -> i32 {
    let Some(state) = net().conns.get(&h).map(|c| c.state) else { return -1 };
    let text = format!("within the game, state {state}\n");
    if to.is_null() || (room.max(0) as usize) <= text.len() {
        return text.len() as i32 + 1;
    }
    give_text(to, room as usize, &text);
    0
}

extern "C" fn pair(_: This, a: *mut u32, b: *mut u32) -> bool {
    let (x, y) = net().pair();
    give(a, x);
    give(b, y);
    true
}

extern "C" fn my_identity(_: This, to: *mut u8) -> bool {
    let me = game().me();
    me != 0 && give_bytes(to, IDENTITY, &identity(me))
}

fn auth_data() -> Vec<u8> {
    Bytes::new(260).i32(0, AVAILABLE).text(4, 256, "OK").done()
}

extern "C" fn init_auth(_: This) -> i32 {
    let f = net().callbacks[1];
    tell((AUTH_STATUS, auth_data(), f));
    AVAILABLE
}

extern "C" fn auth_status(_: This, to: *mut u8) -> i32 {
    give_bytes(to, 260, &auth_data());
    AVAILABLE
}

extern "C" fn new_group(_: This) -> u32 {
    let mut n = net();
    let h = n.number();
    n.groups.push(h);
    h
}

extern "C" fn drop_group(_: This, group: u32) -> bool {
    let mut n = net();
    n.conns.values_mut().filter(|c| c.group == group).for_each(|c| c.group = 0);
    let before = n.groups.len();
    n.groups.retain(|g| *g != group);
    n.groups.len() < before
}

extern "C" fn set_group(_: This, h: u32, group: u32) -> bool {
    let mut n = net();
    (group == 0 || n.groups.contains(&group)) && n.conns.get_mut(&h).map(|c| c.group = group).is_some()
}

extern "C" fn receive_group(_: This, group: u32, to: *mut *mut Message, most: i32) -> i32 {
    let got = net().receive_group(group, room(to, most));
    hand_out(got, to)
}

extern "C" fn run_callbacks(_: This) {
    game::run_tasks();
}

// ---------- Messages without a connection ----------

extern "C" fn send_to_user(_: This, who: *const u8, data: *const u8, len: u32, _flags: i32, channel: i32) -> i32 {
    let (to, data) = (user_of(who), read_bytes(data, len as usize));
    if to == 0 || data.len() > LONGEST {
        return INVALID_PARAM;
    }
    with(|n| {
        if to != n.me {
            let info = Bytes::new(INFO).put(0, &identity(to)).i32(176, PROBLEM).i32(180, END_OTHER).text(184, 128, NOT_HERE).done();
            let f = n.callbacks[4];
            n.events.push((SESSION_FAILED, info, f));
            return NO_CONNECTION;
        }
        n.order += 1;
        let order = n.order;
        let waiting = n.channels.entry(channel).or_default();
        if waiting.len() >= MOST_WAITING {
            return LIMIT_EXCEEDED;
        }
        waiting.push_back(Received { conn: 0, data: data.to_vec(), number: order as i64, channel, user_data: 0, order });
        OK
    })
}

extern "C" fn receive_channel(_: This, channel: i32, to: *mut *mut Message, most: i32) -> i32 {
    let got = net().channels.get_mut(&channel).map(|w| w.drain(..w.len().min(room(to, most))).collect::<Vec<_>>());
    hand_out(Some(got.unwrap_or_default()), to)
}

fn is_self(user: u64) -> bool {
    user != 0 && user == game().me()
}

extern "C" fn is_me(_: This, who: *const u8) -> bool {
    is_self(user_of(who))
}

extern "C" fn close_session(_: This, who: *const u8) -> bool {
    is_self(user_of(who)) && !std::mem::take(&mut net().channels).is_empty()
}

extern "C" fn close_channel(_: This, who: *const u8, channel: i32) -> bool {
    is_self(user_of(who)) && net().channels.remove(&channel).is_some()
}

extern "C" fn session_info(_: This, who: *const u8, to: *mut u8, status: *mut u8) -> i32 {
    let user = user_of(who);
    let state = if is_self(user) { CONNECTED } else { NONE };
    give_bytes(to, INFO, &Bytes::new(INFO).put(0, &identity(user)).i32(176, state).done());
    give_bytes(status, REAL_TIME, &real_time(state));
    state
}

// ---------- Helpers ----------

/// Without a size the game puts in bytes of its own.
extern "C" fn allocate(_: This, size: i32) -> *mut Message {
    let m = new_message(vec![0; size.max(0) as usize]);
    if size <= 0 {
        unsafe {
            (*m).data = std::ptr::null_mut();
            (*m).free_data = None;
        }
    }
    m
}

/// SteamRelayNetworkStatus_t: everything is ready.
fn relay_data() -> Vec<u8> {
    Bytes::new(272).i32(0, AVAILABLE).i32(8, AVAILABLE).i32(12, AVAILABLE).done()
}

extern "C" fn relay_status(_: This, to: *mut u8) -> i32 {
    give_bytes(to, 272, &relay_data());
    AVAILABLE
}

/// InitRelayNetworkAccess calls it: some games wait for the message.
extern "C" fn check_ping(_: This, _age: f32) -> bool {
    static TOLD: AtomicBool = AtomicBool::new(false);
    if !TOLD.swap(true, Ordering::Relaxed) {
        let f = net().callbacks[2];
        tell((RELAY_STATUS, relay_data(), f));
    }
    true
}

/// SteamNetworkPingLocation_t: only Valve knows what is in it.
const LOCATION: usize = 512;

extern "C" fn ping_location(_: This, to: *mut u8) -> f32 {
    give_bytes(to, LOCATION, &[0; LOCATION]);
    1.0
}

extern "C" fn ping_from_text(_: This, _text: *const c_char, to: *mut u8) -> bool {
    give_bytes(to, LOCATION, &[0; LOCATION])
}

extern "C" fn ping_to_text(_: This, _location: *const u8, to: *mut c_char, room: i32) {
    give_text(to, room.max(0) as usize, "vaporust");
}

extern "C" fn usual_ping(_: This) -> i32 {
    60
}

extern "C" fn minus_one(_: This) -> i32 {
    -1
}

extern "C" fn timestamp(_: This) -> i64 {
    now()
}

/// ESteamNetworkingConfigScope.
const SCOPE_LISTEN: i32 = 3;
const SCOPE_CONNECTION: i32 = 4;

/// The game's functions are kept, everything else would change nothing here.
extern "C" fn set_config(_: This, what: i32, scope: i32, object: isize, kind: i32, value: *const usize) -> bool {
    let i = what.wrapping_sub(FIRST_CALLBACK) as usize;
    if i >= 5 || kind != TYPE_ADDRESS {
        return true;
    }
    let f = if value.is_null() { 0 } else { unsafe { value.read_unaligned() } };
    let mut n = net();
    match scope {
        SCOPE_LISTEN if i == 0 => n.listens.get_mut(&(object as u32)).map(|l| l.1 = f).is_some(),
        SCOPE_CONNECTION if i == 0 => n.conns.get_mut(&(object as u32)).map(|c| c.callback = f).is_some(),
        SCOPE_LISTEN | SCOPE_CONNECTION => false,
        _ => {
            n.callbacks[i] = f;
            true
        }
    }
}

// ---------- The older interface ----------

extern "C" fn old_send(_: This, to: u64, data: *const u8, len: u32, _kind: i32, channel: i32) -> bool {
    /// k_EP2PSessionErrorTimeout.
    const TIMEOUT: u8 = 4;
    let data = read_bytes(data, len as usize);
    if to == 0 || data.len() > 1 << 20 {
        return false;
    }
    if !is_self(to) {
        game().post(OLD_FAILED, Bytes::new(16).u64(0, to).put(8, &[TIMEOUT]).done());
        return false;
    }
    let mut n = net();
    let waiting = n.old.entry(channel).or_default();
    let fits = waiting.len() < MOST_WAITING;
    if fits {
        waiting.push_back(data.to_vec());
    }
    fits
}

extern "C" fn old_waiting(_: This, size: *mut u32, channel: i32) -> bool {
    let len = net().old.get(&channel).and_then(|w| w.front()).map(Vec::len);
    give(size, len.unwrap_or(0) as u32);
    len.is_some()
}

/// A longer packet than there is room for is cut, as in Steam.
extern "C" fn old_read(_: This, to: *mut u8, room: u32, size: *mut u32, from: *mut u64, channel: i32) -> bool {
    let Some(data) = net().old.get_mut(&channel).and_then(|w| w.pop_front()) else { return false };
    let n = data.len().min(room as usize);
    give_bytes(to, n, &data[..n]);
    give(size, n as u32);
    give(from, game().me());
    true
}

extern "C" fn old_is_me(_: This, user: u64) -> bool {
    is_self(user)
}

extern "C" fn old_close(_: This, user: u64) -> bool {
    is_self(user) && !std::mem::take(&mut net().old).is_empty()
}

/// P2PSessionState_t: connected.
extern "C" fn old_state(_: This, user: u64, to: *mut u8) -> bool {
    is_self(user) && give_bytes(to, 20, &Bytes::new(20).flag(0, true).done())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::tests::i32_at;

    /// (connection, state, state before) of the news so far.
    fn news(n: &mut Net) -> Vec<(u32, i32, i32)> {
        n.events.drain(..).map(|(_, d, _)| (i32_at(&d, 0) as u32, i32_at(&d, 8 + 176), i32_at(&d, 704))).collect()
    }

    #[test]
    fn a_game_connects_to_its_own_server() {
        let mut n = Net { me: 5, ..Default::default() };
        for door in [Door::Virtual(7), Door::Port(27015)] {
            let listen = n.listen(door, 0);
            let client = n.connect(true, door, 0);
            let asked = news(&mut n);
            let server = asked[1].0;
            assert_eq!(asked, [(client, CONNECTING, NONE), (server, CONNECTING, NONE)]);
            assert_eq!(n.send(client, b"early").0, OK);
            assert!(n.receive(server, 9).unwrap().is_empty(), "not accepted yet");
            assert_eq!((n.accept(client), n.accept(server), n.accept(server)), (INVALID_STATE, OK, INVALID_STATE));
            assert_eq!(news(&mut n), [(server, CONNECTED, CONNECTING), (client, CONNECTED, CONNECTING)]);
            assert_eq!(n.send(client, b"hi"), (OK, 2));
            let got = n.receive(server, 9).unwrap();
            assert_eq!(got.iter().map(|m| &m.data[..]).collect::<Vec<_>>(), [&b"early"[..], b"hi"]);
            assert!(n.close_listen(listen) && !n.close_listen(listen));
            assert_eq!(news(&mut n), [(client, CLOSED_BY_PEER, CONNECTED)]);
            assert_eq!(n.send(client, b"x").0, NO_CONNECTION);
            assert!(n.receive(server, 1).is_none());
        }
    }

    #[test]
    fn others_cannot_be_reached() {
        let mut n = Net { me: 5, ..Default::default() };
        n.listen(Door::Virtual(0), 0);
        let h = n.connect(false, Door::Virtual(0), 0);
        assert_eq!(news(&mut n), [(h, CONNECTING, NONE), (h, PROBLEM, CONNECTING)]);
        assert_eq!(i32_at(&n.info(h), 180), END_OTHER);
        assert_eq!(n.connect(true, Door::Virtual(9), 0), h + 1);
        assert_eq!(news(&mut n).last().unwrap().1, PROBLEM);
    }

    #[test]
    fn a_group_keeps_the_order() {
        let mut n = Net::default();
        let ((a, b), (c, d)) = (n.pair(), n.pair());
        n.groups.push(77);
        for h in [b, d] {
            n.conns.get_mut(&h).unwrap().group = 77;
        }
        for (h, t) in [(a, b"1"), (c, b"2"), (a, b"3")] {
            assert_eq!(n.send(h, t).0, OK);
        }
        let got = n.receive_group(77, 9).unwrap();
        assert_eq!(got.iter().map(|m| (m.conn, m.data[0])).collect::<Vec<_>>(), [(b, b'1'), (d, b'2'), (b, b'3')]);
        assert!(n.receive_group(78, 9).is_none());
        assert_eq!(n.send(a, &vec![0; LONGEST + 1]).0, INVALID_PARAM);
    }

    #[test]
    fn a_message_is_laid_out_as_in_steam() {
        use std::mem::offset_of;
        assert_eq!([offset_of!(Message, peer), offset_of!(Message, conn_user_data), offset_of!(Message, release), offset_of!(Message, lane), size_of::<Message>()], [16, 152, 184, 208, 216]);
        // The game may shorten it or put in bytes of its own.
        let m = allocate(std::ptr::null_mut(), 100);
        unsafe {
            (*m).size = 3;
            ((*m).release)(m);
        }
        let empty = allocate(std::ptr::null_mut(), 0);
        unsafe {
            assert!((*empty).data.is_null() && (*empty).free_data.is_none());
            ((*empty).release)(empty);
        }
    }

    #[test]
    fn identities_and_addresses() {
        assert_eq!(user_of(identity(76561198000000000).as_ptr()), 76561198000000000);
        assert_eq!((user_of(identity(0).as_ptr()), user_of(std::ptr::null())), (0, 0));
        let mut a = [0_u8; 18];
        a[10..].copy_from_slice(&[0xff, 0xff, 127, 0, 0, 1, 0x87, 0x69]);
        assert_eq!(address_of(a.as_ptr()), Some("127.0.0.1:27015".parse().unwrap()));
        assert!(address_of(std::ptr::null()).is_none());
        let mut o = [0_u8; 32];
        o[16..20].copy_from_slice(&201_i32.to_le_bytes());
        o[20..24].copy_from_slice(&5_i32.to_le_bytes());
        o[24..].copy_from_slice(&0x1234_usize.to_le_bytes());
        assert_eq!((callback_in(2, o.as_ptr()), callback_in(1, o.as_ptr()), callback_in(3, std::ptr::null())), (0x1234, 0, 0));
    }
}
