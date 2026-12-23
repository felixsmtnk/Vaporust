//! `schedule_in`, `schedule_every`, `schedule_at`, `cancel_timer`, `timers`, for the hook
//! `on_timer(id)`. They need no permission and end with the plugin.

use super::{Res, api, now, object};
use crate::host::Shared;
use rhai::{Array, Engine};

const MAX_TIMERS: usize = 20;
/// The shortest wait, in seconds.
const MIN_WAIT: i64 = 5;
/// The longest: 30 days.
const MAX_WAIT: i64 = 30 * 24 * 3600;

struct Timer {
    id: u64,
    /// Unix seconds.
    due: u64,
    /// Seconds between the runs of a repeating one.
    every: Option<u64>,
}

#[derive(Default)]
pub(crate) struct Timers {
    list: Vec<Timer>,
    last: u64,
}

impl Timers {
    fn add(&mut self, wait: i64, repeat: bool) -> Res<String> {
        if wait < MIN_WAIT {
            return Err(format!("a timer needs at least {MIN_WAIT} seconds").into());
        }
        if wait > MAX_WAIT {
            return Err("a timer can be at most 30 days ahead".into());
        }
        if self.list.len() >= MAX_TIMERS {
            return Err(format!("too many timers: at most {MAX_TIMERS}").into());
        }
        self.last += 1;
        self.list.push(Timer { id: self.last, due: now() + wait as u64, every: repeat.then_some(wait as u64) });
        Ok(self.last.to_string())
    }

    /// The timers due at `now`, the oldest first. A repeating one is set again; runs missed while the
    /// computer slept are skipped.
    pub fn due(&mut self, now: u64) -> Vec<u64> {
        self.list.sort_by_key(|t| t.due);
        let fired = self.list.iter().take_while(|t| t.due <= now).map(|t| t.id).collect();
        self.list.retain_mut(|t| {
            if let (true, Some(every)) = (t.due <= now, t.every) {
                t.due += ((now - t.due) / every + 1) * every;
            }
            t.due > now
        });
        fired
    }

    pub fn next(&self) -> Option<u64> {
        self.list.iter().map(|t| t.due).min()
    }
}

pub(crate) fn register(e: &mut Engine, host: &Shared) {
    api! { e, host;
        "schedule_in" = |h, seconds: i64| -> String { h.timers.add(seconds, false) }
        "schedule_every" = |h, seconds: i64| -> String { h.timers.add(seconds, true) }
        "schedule_at" = |h, when: i64| -> String { h.timers.add(when.saturating_sub(now() as i64), false) }
        "cancel_timer" = |h, id: &str| -> bool {
            let before = h.timers.list.len();
            h.timers.list.retain(|t| t.id.to_string() != id);
            Ok(h.timers.list.len() < before)
        }
        "timers" = |h| -> Array {
            Ok(h.timers.list.iter().map(|t| object! {"id": t.id.to_string(), "due": t.due, "every": t.every}.into()).collect())
        }
    }
}
