//! Steam's dynamic collections (library collections made from filters): their games are worked
//! out here from the stored filters (`filterSpec`, format 2), so they show their games in Vaporust
//! too. After SteamInRust (MIT), which reads the same format.
//!
//! Steam keeps nine filter groups; a game must pass every group, and a group passes when it is
//! empty or when any (union) / all of its options match. Where Vaporust has no data for an option
//! (store categories, Steam Deck status, languages, friends' games), the option counts as passing:
//! such a collection may show a few more games than in Steam, never fewer.

use serde_json::Value;

pub const GROUP_COUNT: usize = 9;
const PLAY_STATE: usize = 1;
const TAGS: usize = 4;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilterGroup {
    pub options: Vec<u64>,
    /// A game needs any of the options (`bAcceptUnion`), or else all of them.
    pub any: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DynamicFilter {
    pub search: String,
    pub groups: [FilterGroup; GROUP_COUNT],
}

/// What the filters look at for one game.
pub struct Facts<'a> {
    pub appid: u32,
    pub name: &'a str,
    pub installed: bool,
    pub played: bool,
    /// Store tags, None - not loaded yet (counts as passing).
    pub tags: Option<&'a [u32]>,
}

impl DynamicFilter {
    /// Steam's stored filters (only format 2 is understood, as in Steam).
    pub fn parse(spec: &Value) -> Option<Self> {
        let v = if let Some(s) = spec.as_str() { serde_json::from_str(s).ok()? } else { spec.clone() };
        if v.get("nFormatVersion")?.as_u64()? != 2 {
            return None;
        }
        let saved = v.get("filterGroups")?.as_array()?;
        let mut f = Self { search: v.get("strSearchText").and_then(Value::as_str).unwrap_or_default().to_string(), ..Self::default() };
        f.groups[0].any = true;
        for (group, s) in f.groups.iter_mut().zip(saved) {
            if let Some(o) = s.get("rgOptions").and_then(Value::as_array) {
                group.options = o.iter().filter_map(Value::as_u64).collect();
            }
            if let Some(any) = s.get("bAcceptUnion").and_then(Value::as_bool) {
                group.any = any;
            }
        }
        Some(f)
    }

    fn is_empty(&self) -> bool {
        self.search.is_empty() && self.groups.iter().all(|g| g.options.is_empty())
    }

    /// Whether the game belongs, counting the games added and removed by hand (in Steam's order).
    pub fn contains(&self, g: &Facts, added: &[u32], removed: &[u32]) -> bool {
        ((!self.is_empty() && self.matches(g)) || added.contains(&g.appid)) && !removed.contains(&g.appid)
    }

    pub fn matches(&self, g: &Facts) -> bool {
        let group = |i: usize, test: &dyn Fn(u64) -> bool| {
            let f = &self.groups[i];
            f.options.is_empty() || if f.any { f.options.iter().any(|&o| test(o)) } else { f.options.iter().all(|&o| test(o)) }
        };
        let ok = group(PLAY_STATE, &|o| match o {
            1 | 2 => g.installed,
            3 => g.played,
            4 => !g.played,
            // Runs on this system, private games: not known here.
            _ => true,
        }) && group(TAGS, &|o| g.tags.is_none_or(|t| t.contains(&(o as u32))));
        if !ok {
            return false;
        }
        self.search.is_empty() || g.appid.to_string() == self.search || g.name.to_lowercase().contains(&self.search.to_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_filters() {
        let spec: Value = serde_json::from_str(
            r#"{"nFormatVersion":2,"strSearchText":"","filterGroups":[{"rgOptions":[],"bAcceptUnion":true},{"rgOptions":[1],"bAcceptUnion":false},{"rgOptions":[],"bAcceptUnion":false},{"rgOptions":[],"bAcceptUnion":false},{"rgOptions":[19,492],"bAcceptUnion":true},{"rgOptions":[],"bAcceptUnion":false},{"rgOptions":[],"bAcceptUnion":false},{"rgOptions":[],"bAcceptUnion":false},{"rgOptions":[],"bAcceptUnion":false}],"setSuggestions":{}}"#,
        )
        .unwrap();
        let f = DynamicFilter::parse(&spec).unwrap();
        let tags = [19u32, 7];
        let game = |installed, tags| Facts { appid: 70, name: "Half-Life", installed, played: true, tags };
        assert!(f.contains(&game(true, Some(&tags)), &[], &[]));
        assert!(!f.contains(&game(false, Some(&tags)), &[], &[]));
        assert!(!f.contains(&game(true, Some(&[1])), &[], &[]));
        // Tags not loaded: counts as passing.
        assert!(f.contains(&game(true, None), &[], &[]));
        // Removed by hand wins; added by hand counts even without a match.
        assert!(!f.contains(&game(true, Some(&tags)), &[], &[70]));
        assert!(f.contains(&game(false, None), &[70], &[]));
        // Another format is not read.
        let v3: Value = serde_json::from_str(r#"{"nFormatVersion":3,"filterGroups":[]}"#).unwrap();
        assert!(DynamicFilter::parse(&v3).is_none());
    }
}
