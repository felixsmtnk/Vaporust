//! Demo mode for screenshots (README, bug reports), after SteamInRust's `--demo`: other people's
//! names become made-up ones, avatars and the wallet are hidden, non-Steam games are left out.
//! Turned on by `--demo` on the command line or `VAPORUST_DEMO=1`; nothing is saved differently,
//! the real account is only shown differently.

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

/// Every frame in demo mode: friends get made-up names and no avatars (Steam's own updates are
/// rewritten again on the next frame), the own profile name becomes "Vaporust".
pub fn tick(net: &crate::net::NetState) {
    if !on() {
        return;
    }
    let needs = net.roster.read().unwrap().values().any(|f| f.avatar_hash.is_some() || f.persona_name.as_ref().is_some_and(|n| *n != name_for(f.steam_id)) || f.nickname.is_some());
    if needs {
        let mut r = net.roster.write().unwrap();
        for f in r.values_mut() {
            f.persona_name = Some(name_for(f.steam_id));
            f.nickname = None;
            f.avatar_hash = None;
        }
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
