//! `achievement_progress`, `achievements`, `achievement_info`, and what makes the event
//! `achievement_unlocked`.

use super::{Map, Res, ToScript, api, app, object};
use crate::HostEvent;
use crate::host::{Host, Request, Shared};
use rhai::{Dynamic, Engine};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Default)]
pub struct Achievement {
    pub name: String,
    pub description: String,
    pub icon: String,
    pub icon_gray: String,
    pub hidden: bool,
    pub unlocked: bool,
    /// Unix seconds, 0 while locked.
    pub unlock_time: u64,
    /// Percent of the players who have it.
    pub global_percent: f32,
}

fn achievement(a: &Achievement) -> Map {
    object! {
        "name": &a.name,
        "description": &a.description,
        "icon": &a.icon,
        "icon_gray": &a.icon_gray,
        "hidden": a.hidden,
        "unlocked": a.unlocked,
        "unlock_time": a.unlock_time,
        "global_percent": a.global_percent as f64,
    }
}

/// `f` of the game's list, or nothing after asking for the list. A game without achievements, or one
/// Steam says nothing about, has an empty list.
fn with_list(h: &mut Host, app_id: i64, f: impl FnOnce(&[Achievement]) -> Dynamic) -> Res<Dynamic> {
    let id = app(app_id)?;
    if let Some(list) = h.snapshot.achievements.get(&id) {
        return Ok(f(list.as_deref().unwrap_or_default()));
    }
    h.load(Request::LoadAchievements(id));
    Ok(Dynamic::UNIT)
}

pub(crate) fn register(e: &mut Engine, host: &Shared) {
    api! { e, host;
        "achievement_progress"[AchievementsRead] = |h, app_id: i64| -> Dynamic {
            let id = app(app_id)?;
            let known = h.snapshot.achievement_progress.get(&id).copied();
            if known.is_none() {
                h.load(Request::LoadAchievementProgress(vec![id]));
            }
            Ok(known.map(|(unlocked, total)| object! {"unlocked": unlocked, "total": total, "percent": unlocked as f64 * 100.0 / total.max(1) as f64}).to_script())
        }
        "achievements"[AchievementsRead] = |h, app_id: i64| -> Dynamic {
            with_list(h, app_id, |l| l.iter().map(achievement).collect::<Vec<_>>().to_script())
        }
        "achievement_info"[AchievementsRead] = |h, app_id: i64, name: &str| -> Dynamic {
            with_list(h, app_id, |l| l.iter().find(|a| a.name == name).map(achievement).to_script())
        }
    }
}

/// Compares a game's list with the one seen before. The first list only sets the start.
#[derive(Debug, Default)]
pub struct AchievementWatch {
    unlocked: HashMap<u32, HashSet<String>>,
}

impl AchievementWatch {
    pub fn update(&mut self, app_id: u32, list: &[Achievement]) -> Vec<HostEvent> {
        let unlocked = || list.iter().filter(|a| a.unlocked);
        let Some(before) = self.unlocked.insert(app_id, unlocked().map(|a| a.name.clone()).collect()) else { return Vec::new() };
        unlocked()
            .filter(|a| !before.contains(&a.name))
            .map(|a| HostEvent::AchievementUnlocked { app_id, name: a.name.clone(), description: a.description.clone(), unlock_time: a.unlock_time })
            .collect()
    }

    /// Whether a list of this game was seen.
    pub fn knows(&self, app_id: u32) -> bool {
        self.unlocked.contains_key(&app_id)
    }
}
