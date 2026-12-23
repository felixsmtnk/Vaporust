//! ISteamUserStats: stats and achievements of the player (read, changed, saved), of others, and of
//! everybody.

use crate::game::{self, Bytes, FAIL, NO_CONNECTION, OK, game, give, give_text, read_text};
use crate::layout::{Fp, This};
use crate::protocol::{Achievement, KIND_BLOCK, KIND_FLOAT, KIND_INT, KIND_RATE, Reply, Request, Stat, Stats};
use std::collections::HashMap;
use std::ffi::c_char;
use std::sync::{LazyLock, Mutex, MutexGuard};

pub fn find(interface: &str, name: &str) -> Option<Fp> {
    if interface != "ISteamUserStats" {
        return None;
    }
    crate::methods!(name, {
        "RequestCurrentStats" => request_mine,
        "GetStatInt32" => get_int,
        "GetStatFloat" => get_float,
        "SetStatInt32" => set_int,
        "SetStatFloat" => set_float,
        "UpdateAvgRateStat" => set_rate,
        "GetAchievement" => get_achievement,
        "GetAchievementAndUnlockTime" => get_achievement_time,
        "SetAchievement" => set_achievement,
        "ClearAchievement" => clear_achievement,
        "GetAchievementDisplayAttribute" => attribute,
        "IndicateAchievementProgress" => progress,
        "GetNumAchievements" => achievement_count,
        "GetAchievementName" => achievement_name,
        "StoreStats" => store,
        "ResetAllStats" => reset,
        "RequestUserStats" => request_user,
        "GetUserStatInt32" => user_int,
        "GetUserStatFloat" => user_float,
        "GetUserAchievement" => user_achievement,
        "GetUserAchievementAndUnlockTime" => user_achievement_time,
        "GetNumberOfCurrentPlayers" => players_now,
        "RequestGlobalAchievementPercentages" => request_shares,
        "GetAchievementAchievedPercent" => share,
        "GetMostAchievedAchievementInfo" => first_share,
        "GetNextMostAchievedAchievementInfo" => next_share,
    })
}

const STATS_RECEIVED: i32 = 1101;
const STATS_STORED: i32 = 1102;
const ACHIEVEMENT_STORED: i32 = 1103;
const PLAYERS: i32 = 1107;
const SHARES_READY: i32 = 1110;

/// The stats of the player. `def.value` is what Steam has, `value` what the game sees.
#[derive(Default)]
struct Board {
    loaded: bool,
    crc: u32,
    stats: Vec<(Stat, u32)>,
    achievements: Vec<Achievement>,
    /// Being sent; the game has asked again meanwhile; everything back to the start values.
    storing: bool,
    again: bool,
    reset: bool,
}

#[derive(Default)]
struct All {
    mine: Board,
    others: HashMap<u64, Stats>,
    /// How many percent of the players have an achievement, the most first.
    shares: Vec<(String, f32)>,
}

/// Never taken while the game's lock is held.
fn all() -> MutexGuard<'static, All> {
    static ALL: LazyLock<Mutex<All>> = LazyLock::new(Mutex::default);
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}

/// Games are not careful with the case of names; an exact match goes first.
fn position<T>(list: &[T], name: &str, of: impl Fn(&T) -> &str) -> Option<usize> {
    if name.is_empty() {
        return None;
    }
    list.iter().position(|x| of(x) == name).or_else(|| list.iter().position(|x| of(x).eq_ignore_ascii_case(name)))
}

fn mask(bit: u32) -> u32 {
    1_u32.checked_shl(bit).unwrap_or(0)
}

impl Board {
    fn load(&mut self, s: &Stats) {
        self.loaded = true;
        self.crc = s.crc;
        self.stats = s.stats.iter().map(|d| (d.clone(), d.value)).collect();
        self.achievements = s.achievements.clone();
        for a in &s.achievements {
            let at = self.stats.iter().position(|(d, _)| d.id == a.block).unwrap_or_else(|| {
                self.stats.push((Stat { id: a.block, kind: KIND_BLOCK, ..Default::default() }, 0));
                self.stats.len() - 1
            });
            if a.unlocked {
                self.stats[at].0.value |= mask(a.bit);
                self.stats[at].1 |= mask(a.bit);
            }
        }
    }

    fn stat(&mut self, name: &str) -> Option<&mut (Stat, u32)> {
        let i = position(&self.stats, name, |(d, _)| if d.kind == KIND_BLOCK { "" } else { &d.name })?;
        self.stats.get_mut(i)
    }

    fn achievement(&self, name: &str) -> Option<usize> {
        position(&self.achievements, name, |a| &a.name)
    }

    fn set_achievement(&mut self, i: usize, on: bool) {
        let a = &mut self.achievements[i];
        a.unlock_time = match (on, a.unlock_time) {
            (false, _) => 0,
            (true, 0) => game::unix_time(),
            (true, t) => t,
        };
        a.unlocked = on;
        let (block, bit) = (a.block, mask(a.bit));
        if let Some((_, v)) = self.stats.iter_mut().find(|(d, _)| d.id == block) {
            *v = if on { *v | bit } else { *v & !bit };
        }
    }

    fn changes(&self) -> Vec<(u32, u32)> {
        self.stats.iter().filter(|(d, v)| d.value != *v).map(|(d, v)| (d.id, *v)).collect()
    }

    /// Steam has taken these; the achievements that are new to it.
    fn stored(&mut self, sent: &[(u32, u32)], crc: u32) -> Vec<String> {
        self.crc = crc;
        let mut new = Vec::new();
        for (id, v) in sent {
            let Some((d, _)) = self.stats.iter_mut().find(|(d, _)| d.id == *id) else { continue };
            let before = std::mem::replace(&mut d.value, *v);
            new.extend(self.achievements.iter().filter(|a| a.block == *id && v & !before & mask(a.bit) != 0).map(|a| a.name.clone()));
        }
        new
    }
}

// ---------- Messages ----------

fn received(app: u32, user: u64, result: i32) -> Vec<u8> {
    Bytes::new(24).u64(0, app as u64).i32(8, result).u64(16, user).done()
}

fn stored(app: u32, result: i32) -> Vec<u8> {
    Bytes::new(16).u64(0, app as u64).i32(8, result).done()
}

/// Both numbers 0 - unlocked, otherwise how far it is.
fn achievement_stored(app: u32, name: &str, now: u32, of: u32) -> Vec<u8> {
    Bytes::new(152).u64(0, app as u64).text(9, 128, name).u32(140, now).u32(144, of).done()
}

/// Tells the game whether its stats are here.
fn tell_mine() {
    let result = if all().mine.loaded { OK } else { FAIL };
    let mut g = game();
    let data = received(g.app(), g.me(), result);
    g.post(STATS_RECEIVED, data);
}

/// The stats that came with the session.
pub fn first() {
    let stats = game().session.as_mut().and_then(|s| s.stats.take());
    if let Some(s) = stats {
        all().mine.load(&s);
    }
    tell_mine();
}

extern "C" fn request_mine(_: This) -> bool {
    let me = game().me();
    if me == 0 {
        return false;
    }
    if all().mine.loaded {
        tell_mine();
        return true;
    }
    // They did not come with the session: once more.
    crate::pipe::ask_later(Request::UserStats { steam_id: me }, |r| {
        if let Some(Reply::Stats(s)) = r {
            let mut a = all();
            if !a.mine.loaded {
                a.mine.load(&s);
            }
        }
        tell_mine();
    });
    true
}

// ---------- The player's stats ----------

/// Gives a value when there is one.
fn found<T>(to: *mut T, v: Option<T>) -> bool {
    let is = v.is_some();
    if let Some(v) = v {
        give(to, v);
    }
    is
}

fn as_int(kind: u8, v: u32) -> Option<i32> {
    (kind == KIND_INT).then_some(v as i32)
}

fn as_float(kind: u8, v: u32) -> Option<f32> {
    matches!(kind, KIND_FLOAT | KIND_RATE).then_some(f32::from_bits(v))
}

extern "C" fn get_int(_: This, name: *const c_char, to: *mut i32) -> bool {
    found(to, all().mine.stat(&read_text(name)).and_then(|(d, v)| as_int(d.kind, *v)))
}

extern "C" fn get_float(_: This, name: *const c_char, to: *mut f32) -> bool {
    found(to, all().mine.stat(&read_text(name)).and_then(|(d, v)| as_float(d.kind, *v)))
}

/// Within the limits the maker of the game has set.
fn allowed(d: &Stat, old: f64, new: f64) -> bool {
    new.is_finite() && d.min.is_none_or(|m| new >= m) && d.max.is_none_or(|m| new <= m) && !(d.increment_only && new < old)
}

extern "C" fn set_int(_: This, name: *const c_char, v: i32) -> bool {
    let mut a = all();
    let Some((_, now)) = a.mine.stat(&read_text(name)).filter(|(d, now)| d.kind == KIND_INT && allowed(d, *now as i32 as f64, v as f64)) else { return false };
    *now = v as u32;
    true
}

extern "C" fn set_float(_: This, name: *const c_char, v: f32) -> bool {
    let mut a = all();
    let Some((_, now)) = a.mine.stat(&read_text(name)).filter(|(d, now)| d.kind == KIND_FLOAT && allowed(d, f32::from_bits(*now) as f64, v as f64)) else { return false };
    *now = v.to_bits();
    true
}

extern "C" fn set_rate(_: This, name: *const c_char, count: f32, seconds: f64) -> bool {
    let rate = (count as f64 / seconds) as f32;
    let mut a = all();
    let Some((_, now)) = a.mine.stat(&read_text(name)).filter(|(d, _)| d.kind == KIND_RATE && seconds > 0.0 && rate.is_finite()) else { return false };
    *now = rate.to_bits();
    true
}

extern "C" fn get_achievement(this: This, name: *const c_char, on: *mut bool) -> bool {
    get_achievement_time(this, name, on, std::ptr::null_mut())
}

extern "C" fn get_achievement_time(_: This, name: *const c_char, on: *mut bool, time: *mut u32) -> bool {
    let a = all();
    let Some(x) = a.mine.achievement(&read_text(name)).map(|i| &a.mine.achievements[i]) else { return false };
    give(on, x.unlocked);
    give(time, x.unlock_time);
    true
}

extern "C" fn set_achievement(_: This, name: *const c_char) -> bool {
    switch(&read_text(name), true)
}

extern "C" fn clear_achievement(_: This, name: *const c_char) -> bool {
    switch(&read_text(name), false)
}

fn switch(name: &str, on: bool) -> bool {
    let mut a = all();
    let i = a.mine.achievement(name);
    i.map(|i| a.mine.set_achievement(i, on)).is_some()
}

extern "C" fn attribute(_: This, name: *const c_char, what: *const c_char) -> *const c_char {
    let text = {
        let a = all();
        let x = a.mine.achievement(&read_text(name)).map(|i| &a.mine.achievements[i]);
        x.map(|x| match read_text(what).as_str() {
            "name" => x.display_name.clone(),
            "desc" => x.description.clone(),
            "hidden" => (x.hidden as u8).to_string(),
            _ => String::new(),
        })
    };
    game().text(&text.unwrap_or_default())
}

extern "C" fn progress(_: This, name: *const c_char, now: u32, of: u32) -> bool {
    let name = {
        let a = all();
        a.mine.achievement(&read_text(name)).map(|i| &a.mine.achievements[i]).filter(|x| !x.unlocked && now < of).map(|x| x.name.clone())
    };
    let Some(name) = name else { return false };
    let mut g = game();
    let data = achievement_stored(g.app(), &name, now, of);
    g.post(ACHIEVEMENT_STORED, data);
    true
}

extern "C" fn achievement_count(_: This) -> u32 {
    all().mine.achievements.len() as u32
}

extern "C" fn achievement_name(_: This, i: u32) -> *const c_char {
    let n = all().mine.achievements.get(i as usize).map(|a| a.name.clone()).unwrap_or_default();
    game().text(&n)
}

// ---------- Saving ----------

extern "C" fn store(_: This) -> bool {
    let (sent, crc, reset) = {
        let mut a = all();
        let m = &mut a.mine;
        if !m.loaded {
            return false;
        }
        if m.storing {
            m.again = true;
            return true;
        }
        let sent = m.changes();
        m.storing = !sent.is_empty() || m.reset;
        (sent, m.crc, std::mem::take(&mut m.reset))
    };
    if sent.is_empty() && !reset {
        let mut g = game();
        let data = stored(g.app(), OK);
        g.post(STATS_STORED, data);
        return true;
    }
    crate::pipe::ask_later(Request::StoreStats { stats: sent.clone(), crc, reset }, move |r| {
        if after_store(&sent, reset, r) {
            store(std::ptr::null_mut());
        }
    });
    true
}

/// Notes what Steam has now and tells the game. True - the game wants to save again.
fn after_store(sent: &[(u32, u32)], reset: bool, r: Option<Reply>) -> bool {
    let (result, crc) = match r {
        Some(Reply::Stored { eresult, crc }) => (eresult, crc),
        _ => (NO_CONNECTION, 0),
    };
    let (new, again) = {
        let mut a = all();
        let m = &mut a.mine;
        m.storing = false;
        let new = if result == OK { m.stored(sent, crc) } else { Vec::new() };
        // The next try has to say it once more.
        m.reset |= reset && result != OK;
        (new, std::mem::take(&mut m.again))
    };
    crate::note!("stats: {} sent, result {result}, {} new achievements", sent.len(), new.len());
    let mut g = game();
    let app = g.app();
    g.post(STATS_STORED, stored(app, result));
    for name in new {
        g.post(ACHIEVEMENT_STORED, achievement_stored(app, &name, 0, 0));
    }
    again
}

extern "C" fn reset(_: This, achievements_too: bool) -> bool {
    let mut a = all();
    let m = &mut a.mine;
    if !m.loaded {
        return false;
    }
    m.stats.iter_mut().filter(|(d, _)| d.kind != KIND_BLOCK).for_each(|(d, v)| *v = d.default);
    if achievements_too {
        (0..m.achievements.len()).for_each(|i| m.set_achievement(i, false));
    }
    m.reset = true;
    drop(a);
    store(std::ptr::null_mut())
}

// ---------- Other players ----------

extern "C" fn request_user(_: This, user: u64) -> u64 {
    let (app, me) = {
        let g = game();
        (g.app(), g.me())
    };
    if user == me && all().mine.loaded {
        return game().answered(STATS_RECEIVED, received(app, user, OK));
    }
    game::call(STATS_RECEIVED, Request::UserStats { steam_id: user }, move |r| {
        let here = match r {
            Some(Reply::Stats(s)) => {
                all().others.insert(user, s);
                true
            }
            _ => false,
        };
        let data = received(app, user, if here { OK } else { FAIL });
        // Games listen for it as a message, too.
        game().post(STATS_RECEIVED, data.clone());
        data
    })
}

fn user_stat(user: u64, name: *const c_char) -> Option<(u8, u32)> {
    let (name, me) = (read_text(name), game().me());
    let mut a = all();
    if user == me {
        return a.mine.stat(&name).map(|(d, v)| (d.kind, *v));
    }
    let stats = &a.others.get(&user)?.stats;
    position(stats, &name, |s| if s.kind == KIND_BLOCK { "" } else { &s.name }).map(|i| (stats[i].kind, stats[i].value))
}

extern "C" fn user_int(_: This, user: u64, name: *const c_char, to: *mut i32) -> bool {
    found(to, user_stat(user, name).and_then(|(kind, v)| as_int(kind, v)))
}

extern "C" fn user_float(_: This, user: u64, name: *const c_char, to: *mut f32) -> bool {
    found(to, user_stat(user, name).and_then(|(kind, v)| as_float(kind, v)))
}

extern "C" fn user_achievement(this: This, user: u64, name: *const c_char, on: *mut bool) -> bool {
    user_achievement_time(this, user, name, on, std::ptr::null_mut())
}

extern "C" fn user_achievement_time(this: This, user: u64, name: *const c_char, on: *mut bool, time: *mut u32) -> bool {
    if user == game().me() {
        return get_achievement_time(this, name, on, time);
    }
    let a = all();
    let Some(list) = a.others.get(&user).map(|s| &s.achievements) else { return false };
    let Some(x) = position(list, &read_text(name), |x| &x.name).map(|i| &list[i]) else { return false };
    give(on, x.unlocked);
    give(time, x.unlock_time);
    true
}

// ---------- Everybody ----------

extern "C" fn players_now(_: This) -> u64 {
    game::call(PLAYERS, Request::CurrentPlayers, |r| match r {
        Some(Reply::Players { count }) => Bytes::new(8).flag(0, true).i32(4, count).done(),
        _ => vec![0; 8],
    })
}

extern "C" fn request_shares(_: This) -> u64 {
    let app = game().app();
    game::call(SHARES_READY, Request::GlobalPercentages, move |r| {
        let mut list = match r {
            Some(Reply::Percentages { list }) => list,
            _ => Vec::new(),
        };
        list.sort_by(|a, b| b.1.total_cmp(&a.1));
        let result = if list.is_empty() { FAIL } else { OK };
        all().shares = list;
        Bytes::new(16).u64(0, app as u64).i32(8, result).done()
    })
}

extern "C" fn share(_: This, name: *const c_char, to: *mut f32) -> bool {
    let a = all();
    found(to, position(&a.shares, &read_text(name), |s| &s.0).map(|i| a.shares[i].1))
}

extern "C" fn first_share(this: This, name: *mut c_char, room: u32, percent: *mut f32, mine: *mut bool) -> i32 {
    next_share(this, -1, name, room, percent, mine)
}

extern "C" fn next_share(_: This, last: i32, name: *mut c_char, room: u32, percent: *mut f32, mine: *mut bool) -> i32 {
    let a = all();
    let i = last.saturating_add(1);
    let Some((n, p)) = a.shares.get(i as usize) else { return -1 };
    give_text(name, room as usize, n);
    give(percent, *p);
    give(mine, a.mine.achievement(n).is_some_and(|i| a.mine.achievements[i].unlocked));
    i
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::tests::{alone, i32_at, mail, u64_at};
    use std::ptr::null_mut;

    fn example() -> Stats {
        let a = |name: &str, bit, unlocked| Achievement { name: name.into(), block: 21, bit, unlocked, unlock_time: unlocked as u32 * 5, ..Default::default() };
        Stats {
            crc: 7,
            stats: vec![
                Stat { id: 1, name: "NumGames".into(), kind: KIND_INT, value: 3, max: Some(10.0), increment_only: true, ..Default::default() },
                Stat { id: 2, name: "Speed".into(), kind: KIND_FLOAT, ..Default::default() },
            ],
            achievements: vec![a("ACH_WIN", 0, false), a("ACH_FAR", 2, true)],
        }
    }

    #[test]
    fn achievements_are_bits_of_a_stat() {
        let mut b = Board::default();
        b.load(&example());
        assert_eq!(b.stats.len(), 3, "the block was added");
        assert!(b.changes().is_empty());
        b.set_achievement(b.achievement("ach_win").unwrap(), true);
        assert_eq!(b.changes(), [(21, 0b101)]);
        assert_eq!(b.stored(&[(21, 0b101)], 9), ["ACH_WIN"], "only the new one");
        assert!(b.changes().is_empty() && b.crc == 9);
        assert!(b.stat("").is_none() && b.achievement("").is_none());
    }

    #[test]
    fn set_save_and_fail() {
        let _one = alone();
        mail();
        all().mine = Board::default();
        assert!(!store(null_mut()), "nothing was loaded");
        all().mine.load(&example());
        assert!(!set_int(null_mut(), c"NumGames".as_ptr(), 2) && !set_int(null_mut(), c"NumGames".as_ptr(), 11), "limits");
        assert!(!set_float(null_mut(), c"NumGames".as_ptr(), 4.0) && !set_float(null_mut(), c"Speed".as_ptr(), f32::NAN));
        assert!(set_int(null_mut(), c"numgames".as_ptr(), 4) && set_achievement(null_mut(), c"ACH_WIN".as_ptr()));
        let mut v = 0;
        assert!(get_int(null_mut(), c"NumGames".as_ptr(), &mut v) && v == 4);
        let sent = all().mine.changes();
        assert!(!after_store(&sent, true, None));
        assert_eq!(all().mine.changes(), sent, "kept for the next try");
        assert!(all().mine.reset);
        assert!(!after_store(&sent, true, Some(Reply::Stored { eresult: OK, crc: 8 })));
        let told: Vec<_> = mail().iter().map(|(c, d)| (*c, i32_at(d, 8))).collect();
        assert_eq!(told[0], (STATS_STORED, NO_CONNECTION));
        assert_eq!((told[1], told[2].0, told.len()), ((STATS_STORED, OK), ACHIEVEMENT_STORED, 3));
        all().mine = Board::default();
    }

    #[test]
    fn messages_are_laid_out_as_in_steam() {
        let a = achievement_stored(480, "ACH_WIN", 1, 5);
        assert_eq!((a.len(), &a[9..17], i32_at(&a, 140), i32_at(&a, 144)), (152, &b"ACH_WIN\0"[..], 1, 5));
        assert_eq!(u64_at(&received(480, 77, 1), 16), 77);
    }

    #[test]
    fn shares_go_from_the_most_common() {
        let _one = alone();
        all().shares = vec![("B".into(), 90.0), ("A".into(), 10.0)];
        let mut p = 0.0;
        assert!(share(null_mut(), c"a".as_ptr(), &mut p) && p == 10.0);
        let mut n = [0; 8];
        assert_eq!(first_share(null_mut(), n.as_mut_ptr(), 8, &mut p, null_mut()), 0);
        assert_eq!((read_text(n.as_ptr()).as_str(), p), ("B", 90.0));
        assert_eq!(next_share(null_mut(), 0, n.as_mut_ptr(), 8, &mut p, null_mut()), 1);
        assert_eq!(next_share(null_mut(), 1, n.as_mut_ptr(), 8, &mut p, null_mut()), -1);
        all().shares.clear();
    }
}
