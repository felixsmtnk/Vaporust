//! Demo mode for screenshots (README, bug reports), after SteamInRust's `--demo`: other people's
//! names become made-up ones, avatars and the wallet are hidden, non-Steam games are left out.
//! Turned on by `--demo` on the command line or `VAPORUST_DEMO=1`; nothing is saved differently,
//! the real account is only shown differently.

use crate::util::Shared as _;
use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);

pub fn init() {
    let on = std::env::args().any(|a| a == "--demo") || std::env::var_os("VAPORUST_DEMO").is_some() || std::env::var_os("VAPORUST_TOUR_PRIVATE").is_some();
    ON.store(on, Ordering::Relaxed);
}

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

const NAMES: [&str; 24] = [
    "Aurora", "Birch", "Comet", "Dune", "Ember", "Fjord", "Glacier", "Harbor", "Iris", "Juniper", "Kestrel", "Lumen", "Meadow", "Nimbus",
    "Orchid", "Pebble", "Quartz", "Reef", "Sable", "Tundra", "Umber", "Vale", "Willow", "Zephyr",
];

/// A made-up name for an account (the same every time).
pub fn name_for(id: u64) -> String {
    let n = (id.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) as usize;
    format!("{} {}", NAMES[n % NAMES.len()], n % 90 + 10)
}

/// Demo mode: everything personal in the interface's own copy of the network state is replaced before
/// it is drawn. The shared state is not touched, except the friend list (it is one object for both).
pub fn clean(s: &mut crate::net::NetState) {
    if !on() {
        return;
    }
    use std::sync::Arc;
    {
        let mut r = s.roster.writing();
        for f in r.values_mut() {
            f.persona_name = Some(name_for(f.steam_id));
            f.nickname = None;
            f.avatar_hash = None;
        }
    }
    let me = s.my_id;
    let name = |id: u64| if Some(id) == me { "Vaporust".to_string() } else { name_for(id) };
    if s.account.is_some() {
        s.account = Some("vaporust".into());
    }
    for (id, p) in s.profiles.iter_mut() {
        if let Ok(p) = p {
            p.persona_name = Some(name(*id));
            p.avatar_url = None;
            p.profile_url = String::new();
            p.real_name = None;
            p.location = None;
            p.summary = None;
        }
    }
    for x in s.profile_extra.values_mut().flatten() {
        x.frame = None;
        x.animated_avatar = None;
        x.groups.clear();
        x.group_ids.clear();
        x.showcases.clear();
        x.page.friends.clear();
        x.page.real_name.clear();
        x.page.place.clear();
        x.page.flag.clear();
        x.page.about.clear();
    }
    // Comments, the people of groups, the authors of topics: other people by name.
    s.threads.clear();
    s.group_members = None;
    for c in Arc::make_mut(&mut s.chats).values_mut() {
        c.lines.clear();
    }
    for g in s.chat_groups.iter_mut().flatten().flatten() {
        g.name = name_for(g.group_id);
        g.tagline = String::new();
        g.avatar_url = String::new();
        g.top_members.clear();
    }
    s.group_messages.clear();
    if let Some(Ok(v)) = s.activity.as_mut() {
        v.iter_mut().for_each(|f| f.name = name(f.steamid));
    }
    for g in s.coplay.iter_mut().flatten().flatten() {
        for p in &mut g.players {
            p.name = name(p.steamid);
            p.avatar = String::new();
        }
    }
    if let Some(Ok(f)) = s.family_group.as_mut() {
        std::sync::Arc::make_mut(f).name = "Vaporust".into();
    }
    if let Some((_, _, Ok((v, _)))) = s.user_search.as_mut() {
        for u in v {
            u.name = name(u.steamid);
            u.avatar = String::new();
            u.details = String::new();
        }
    }
    // Nothing useful is left of these without the personal part.
    if s.feed.is_some() {
        s.feed = Some(Ok(Default::default()));
    }
    if s.wallet_history.is_some() {
        s.wallet_history = Some(Ok(Vec::new()));
    }
    if s.sessions.is_some() {
        s.sessions = Some(Ok(Vec::new()));
    }
    if s.support_tickets.is_some() {
        s.support_tickets = Some(Ok(Vec::new()));
    }
    s.support_messages.clear();
    if s.steam_notifs.is_some() {
        s.steam_notifs = Some(Ok(Default::default()));
    }
    if let Some(Ok(p)) = s.profile_edit.as_mut() {
        *p = crate::profileedit::ProfileEdit { persona: "Vaporust".into(), privacy: p.privacy.clone(), ..Default::default() };
    }
    if s.invite_link.is_some() {
        s.invite_link = None;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn stable_names() {
        assert_eq!(super::name_for(76561198000000000), super::name_for(76561198000000000));
        assert_ne!(super::name_for(1), super::name_for(2));
    }
}
