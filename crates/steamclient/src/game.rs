//! What the DLL keeps for the game: the signed-in player, answers waiting to be collected, texts.

use crate::protocol::{Reply, Request, Session};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{CStr, CString, c_char};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const OK: i32 = 1;
pub const FAIL: i32 = 2;
pub const NO_CONNECTION: i32 = 3;
pub const NOT_FOUND: i32 = 9;

/// The player; a server inside the game has a user and a pipe of its own.
pub const PLAYER: i32 = 1;
pub const SERVER: i32 = 2;

const CALL_COMPLETED: i32 = 703;
/// Answers nobody has collected: a game that forgets about them must not fill the memory.
const MOST_ANSWERS: usize = 4096;
const MOST_CALLBACKS: usize = 16384;
/// Vaporust did not answer: the next try not earlier.
const ASK_AGAIN: Duration = Duration::from_secs(5);

/// The answer to a call that takes time.
pub struct Answer {
    pub callback: i32,
    pub data: Vec<u8>,
}

/// Messages for the player's or the server's side of the game.
#[derive(Default)]
struct Mail {
    waiting: VecDeque<(i32, Vec<u8>)>,
    /// The game reads this one right now.
    open: Vec<u8>,
}

impl Mail {
    fn put(&mut self, callback: i32, data: Vec<u8>) {
        if self.waiting.len() >= MOST_CALLBACKS {
            self.waiting.pop_front();
        }
        self.waiting.push_back((callback, data));
    }
}

pub struct Game {
    pub session: Option<Session>,
    asked: Option<Instant>,
    pub started: Instant,
    mail: Mail,
    server_mail: Mail,
    server_pipe: Option<i32>,
    /// The game has a player, not only a server.
    pub has_player: bool,
    pipes: i32,
    answers: HashMap<u64, Answer>,
    calls: u64,
    texts: HashSet<Box<CStr>>,
}

static GAME: LazyLock<Mutex<Game>> = LazyLock::new(|| {
    Mutex::new(Game {
        session: None,
        asked: None,
        started: Instant::now(),
        mail: Mail::default(),
        server_mail: Mail::default(),
        server_pipe: None,
        has_player: false,
        pipes: 0,
        answers: HashMap::new(),
        calls: 0,
        texts: HashSet::new(),
    })
});

/// Short looks only: never held while Vaporust is asked.
pub fn game() -> MutexGuard<'static, Game> {
    GAME.lock().unwrap_or_else(|e| e.into_inner())
}

/// Something about the session, the empty value without one.
pub fn session<R: Default>(f: impl FnOnce(&Session) -> R) -> R {
    game().session.as_ref().map(f).unwrap_or_default()
}

pub fn unix_time() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32)
}

impl Game {
    pub fn app(&self) -> u32 {
        self.session.as_ref().map(|s| s.app_id).unwrap_or_else(|| std::env::var("SteamAppId").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0))
    }

    pub fn me(&self) -> u64 {
        self.session.as_ref().map_or(0, |s| s.steam_id)
    }

    /// Text that stays where it is: the game may keep the address.
    pub fn text(&mut self, s: &str) -> *const c_char {
        let c = CString::new(s.split('\0').next().unwrap_or_default()).unwrap_or_default();
        if let Some(old) = self.texts.get(c.as_c_str()) {
            return old.as_ptr();
        }
        let c = c.into_boxed_c_str();
        let at = c.as_ptr();
        self.texts.insert(c);
        at
    }

    /// A message for the game (a callback).
    pub fn post(&mut self, callback: i32, data: Vec<u8>) {
        self.mail.put(callback, data);
    }

    pub fn post_server(&mut self, callback: i32, data: Vec<u8>) {
        self.server_mail.put(callback, data);
    }

    pub fn new_pipe(&mut self) -> i32 {
        self.pipes += 1;
        self.pipes
    }

    /// The pipe of the server inside the game: `given`, or a new one.
    pub fn server_pipe(&mut self, given: i32) -> i32 {
        let pipe = if given != 0 { given } else { self.new_pipe() };
        self.server_pipe = Some(pipe);
        pipe
    }

    /// The next message for a pipe: user, callback, the data and its size. A program that is only a
    /// server has nobody else to read the common messages.
    pub fn next(&mut self, pipe: i32) -> Option<(i32, i32, *mut u8, i32)> {
        let server = self.server_pipe == Some(pipe);
        let from_common = || (!server || !self.has_player).then(|| self.mail.waiting.pop_front()).flatten();
        let (callback, data) = if server { self.server_mail.waiting.pop_front().or_else(from_common)? } else { self.mail.waiting.pop_front()? };
        let (user, side) = if server { (SERVER, &mut self.server_mail) } else { (PLAYER, &mut self.mail) };
        side.open = data;
        Some((user, callback, side.open.as_mut_ptr(), side.open.len() as i32))
    }

    pub fn read(&mut self, pipe: i32) {
        if self.server_pipe == Some(pipe) { self.server_mail.open.clear() } else { self.mail.open.clear() }
    }

    pub fn new_call(&mut self) -> u64 {
        self.calls += 1;
        self.calls
    }

    /// The answer to a call is here. steam_api hears of it by a message and collects it.
    pub fn answer(&mut self, call: u64, callback: i32, data: Vec<u8>) {
        let done = Bytes::new(16).u64(0, call).i32(8, callback).u32(12, data.len() as u32).done();
        self.answers.insert(call, Answer { callback, data });
        if self.answers.len() > MOST_ANSWERS {
            let oldest = self.answers.keys().min().copied();
            oldest.map(|c| self.answers.remove(&c));
        }
        self.post(CALL_COMPLETED, done);
    }

    /// The same for the server's side.
    pub fn answered_server(&mut self, callback: i32, data: Vec<u8>) -> u64 {
        let call = self.answered(callback, data);
        self.server_mail.waiting.extend(self.mail.waiting.pop_back());
        call
    }

    /// A call answered at once.
    pub fn answered(&mut self, callback: i32, data: Vec<u8>) -> u64 {
        let call = self.new_call();
        self.answer(call, callback, data);
        call
    }

    pub fn has_answer(&self, call: u64) -> bool {
        self.answers.contains_key(&call)
    }

    /// The answer, if it is the kind the game waits for.
    pub fn collect(&mut self, call: u64, callback: i32) -> Option<Vec<u8>> {
        (self.answers.get(&call)?.callback == callback).then(|| self.answers.remove(&call)).flatten().map(|a| a.data)
    }
}

/// A call that needs Vaporust: the number for the game now, the answer when it comes.
pub fn call(callback: i32, req: Request, answer: impl FnOnce(Option<Reply>) -> Vec<u8> + Send + 'static) -> u64 {
    let call = game().new_call();
    crate::pipe::ask_later(req, move |r| {
        let data = answer(r);
        game().answer(call, callback, data);
    });
    call
}

/// The session, asked for once; other threads wait for that answer.
pub fn connect() -> bool {
    static ASKING: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
    let ready = || {
        let g = game();
        (g.session.is_some(), g.asked.is_some_and(|t| t.elapsed() < ASK_AGAIN))
    };
    let mut asking = ASKING.0.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        match ready() {
            (true, _) => return true,
            (_, true) => return false,
            _ if !*asking => break,
            _ => asking = ASKING.1.wait(asking).unwrap_or_else(|e| e.into_inner()),
        }
    }
    *asking = true;
    drop(asking);
    let reply = crate::pipe::ask(Request::Hello);
    let here = matches!(reply, Some(Reply::Hello(_)));
    {
        let mut g = game();
        g.asked = Some(Instant::now());
        if let Some(Reply::Hello(s)) = reply {
            crate::note!("session: app {}, {} friends, {} DLC, stats: {}", s.app_id, s.friends.len(), s.dlc.len(), s.stats.is_some());
            g.session = Some(*s);
        }
    }
    if here {
        crate::stats::first();
        crate::friends::watch();
    }
    *ASKING.0.lock().unwrap_or_else(|e| e.into_inner()) = false;
    ASKING.1.notify_all();
    here
}

type Task = Box<dyn FnOnce() + Send>;
static TASKS: Mutex<Vec<Task>> = Mutex::new(Vec::new());

/// Do this on the game's own thread, while it collects its messages: some answers are calls of the
/// game's functions.
pub fn on_game_thread(f: impl FnOnce() + Send + 'static) {
    TASKS.lock().unwrap_or_else(|e| e.into_inner()).push(Box::new(f));
}

pub fn run_tasks() {
    thread_local!(static INSIDE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    // A function of the game may collect messages itself.
    if INSIDE.replace(true) {
        return;
    }
    let tasks = std::mem::take(&mut *TASKS.lock().unwrap_or_else(|e| e.into_inner()));
    tasks.into_iter().for_each(|t| t());
    INSIDE.set(false);
}

/// A C structure by the places of its fields (Valve packs them by 8 on Windows).
pub struct Bytes(Vec<u8>);

impl Bytes {
    pub fn new(size: usize) -> Self {
        Self(vec![0; size])
    }

    pub fn put(mut self, at: usize, b: &[u8]) -> Self {
        self.0[at..at + b.len()].copy_from_slice(b);
        self
    }

    pub fn u64(self, at: usize, v: u64) -> Self {
        self.put(at, &v.to_le_bytes())
    }

    pub fn u32(self, at: usize, v: u32) -> Self {
        self.put(at, &v.to_le_bytes())
    }

    pub fn i32(self, at: usize, v: i32) -> Self {
        self.put(at, &v.to_le_bytes())
    }

    pub fn flag(self, at: usize, v: bool) -> Self {
        self.put(at, &[v as u8])
    }

    /// Text in a field of `size` bytes, the zero at the end included.
    pub fn text(self, at: usize, size: usize, s: &str) -> Self {
        let fits = fitting(s, size);
        self.put(at, fits.as_bytes())
    }

    pub fn done(self) -> Vec<u8> {
        self.0
    }
}

/// The part of a text that fits into `size` bytes with a zero after it, cut between letters.
fn fitting(s: &str, size: usize) -> &str {
    &s[..s.floor_char_boundary(size.saturating_sub(1))]
}

// ---------- The game's memory ----------

/// The game's text; nothing for a null address.
pub fn read_text(p: *const c_char) -> String {
    if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
}

pub fn read_bytes<'a>(p: *const u8, len: usize) -> &'a [u8] {
    if p.is_null() || len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(p, len) } }
}

/// A value to where the game wants it, if it does.
pub fn give<T>(p: *mut T, v: T) {
    if !p.is_null() {
        unsafe { p.write_unaligned(v) };
    }
}

/// Bytes into the game's buffer, all or nothing.
pub fn give_bytes(p: *mut u8, room: usize, data: &[u8]) -> bool {
    let fits = !p.is_null() && data.len() <= room;
    if fits {
        unsafe { p.copy_from_nonoverlapping(data.as_ptr(), data.len()) };
    }
    fits
}

/// Text into the game's buffer, cut to fit. The bytes written, with the zero.
pub fn give_text(p: *mut c_char, room: usize, s: &str) -> usize {
    if p.is_null() || room == 0 {
        return 0;
    }
    let s = fitting(s, room);
    unsafe {
        p.cast::<u8>().copy_from_nonoverlapping(s.as_ptr(), s.len());
        *p.add(s.len()) = 0;
    }
    s.len() + 1
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The tests share the one game: those that change it go one after another.
    pub fn alone() -> MutexGuard<'static, ()> {
        static ONE: Mutex<()> = Mutex::new(());
        ONE.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn u64_at(d: &[u8], at: usize) -> u64 {
        u64::from_le_bytes(d[at..at + 8].try_into().unwrap())
    }

    pub fn i32_at(d: &[u8], at: usize) -> i32 {
        i32::from_le_bytes(d[at..at + 4].try_into().unwrap())
    }

    /// Everything the player's side would read now.
    pub fn mail() -> Vec<(i32, Vec<u8>)> {
        let mut g = game();
        g.server_mail.waiting.clear();
        g.mail.waiting.drain(..).collect()
    }

    #[test]
    fn the_server_has_its_own_mail() {
        let _one = alone();
        mail();
        let mut g = game();
        let (player, server) = (g.new_pipe(), g.new_pipe());
        assert_eq!(g.server_pipe(server), server);
        g.has_player = true;
        g.post(1, vec![1]);
        g.post_server(101, vec![2]);
        g.post(2, vec![3]);
        assert_eq!(g.next(player).map(|m| (m.0, m.1)), Some((PLAYER, 1)));
        assert_eq!(g.next(server).map(|m| (m.0, m.1)), Some((SERVER, 101)));
        assert!(g.next(server).is_none(), "the rest is the player's");
        // Without a player the server reads everything.
        g.has_player = false;
        assert_eq!(g.next(server).map(|m| (m.0, m.1, m.3)), Some((SERVER, 2, 1)));
        assert!(g.next(player).is_none());
        g.server_pipe = None;
    }

    #[test]
    fn an_answer_is_collected_once() {
        let _one = alone();
        mail();
        let call = game().answered(1107, vec![7; 8]);
        let told = mail();
        assert_eq!((told[0].0, u64_at(&told[0].1, 0), i32_at(&told[0].1, 8), i32_at(&told[0].1, 12)), (CALL_COMPLETED, call, 1107, 8));
        assert_eq!(game().collect(call, 5), None, "another kind stays");
        assert_eq!(game().collect(call, 1107), Some(vec![7; 8]));
        assert_eq!(game().collect(call, 1107), None);
    }

    #[test]
    fn forgotten_answers_do_not_pile_up() {
        let _one = alone();
        let first = game().answered(1, Vec::new());
        for _ in 0..MOST_ANSWERS {
            game().answered(1, Vec::new());
        }
        assert!(!game().has_answer(first) && game().answers.len() == MOST_ANSWERS);
        game().answers.clear();
        mail();
    }

    #[test]
    fn text_is_cut_between_letters() {
        let mut buf = [1 as c_char; 6];
        assert_eq!(give_text(buf.as_mut_ptr(), 6, "привет"), 5);
        assert_eq!(read_text(buf.as_ptr()), "пр");
        assert_eq!(give_text(buf.as_mut_ptr(), 0, "a"), 0);
        assert_eq!(Bytes::new(4).text(0, 4, "abcdef").done(), b"abc\0");
        let mut g = game();
        assert_eq!(g.text("same"), g.text("same"));
    }
}
