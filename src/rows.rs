//! The library rows: owned, family, installed and non-Steam games merged into one list, filtered and sorted.

use crate::util::Locked as _;
use crate::*;

impl LauncherApp {
    /// What the full game list depends on besides the network snapshot: installed games, last launch
    /// times, non-Steam games.
    pub(crate) fn row_map_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.snap_count.hash(&mut h);
        for g in &self.games {
            (g.appid, g.ready, g.needs_update, g.size, &g.name).hash(&mut h);
        }
        let mut lp: Vec<_> = self.last_played.iter().collect();
        lp.sort();
        lp.hash(&mut h);
        for g in &self.settings.custom_games {
            (g.id, &g.name, &g.exe, g.minutes, g.last_played).hash(&mut h);
        }
        h.finish()
    }

    /// All games (owned and installed) without filters and sorting. Built once per change
    /// (a few hundred names copied on every frame were a waste on a weak PC).
    pub(crate) fn row_map(&self, net: &NetState) -> std::sync::Arc<HashMap<u32, Row>> {
        let key = self.row_map_key();
        let mut c = self.row_cache.borrow_mut();
        if c.0 != key {
            c.0 = key;
            c.1 = std::sync::Arc::new(self.build_row_map(net));
            c.2 = u64::MAX;
        }
        c.1.clone()
    }

    pub(crate) fn build_row_map(&self, net: &NetState) -> HashMap<u32, Row> {
        let mut map: HashMap<u32, Row> = HashMap::new();
        for g in net.owned.iter() {
            map.insert(
                g.app_id,
                Row {
                    appid: g.app_id,
                    name: g.name.clone(),
                    installed: false,
                    ready: false,
                    needs_update: false,
                    playtime_min: Some(g.playtime_forever_minutes),
                    size: 0,
                    last_played: 0,
                    family: false,
                    owner: None,
                },
            );
        }
        for g in &self.games {
            map.entry(g.appid)
                .and_modify(|r| {
                    r.installed = true;
                    r.ready = g.ready;
                    r.needs_update = g.needs_update;
                    r.size = g.size;
                })
                .or_insert(Row {
                    appid: g.appid,
                    name: g.name.clone(),
                    installed: true,
                    ready: g.ready,
                    needs_update: g.needs_update,
                    playtime_min: None,
                    size: g.size,
                    last_played: 0,
                    family: false,
                    owner: None,
                });
        }
        // Family library: other members' games that are not among our own.
        let own: std::collections::HashSet<u32> = net.owned.iter().map(|g| g.app_id).collect();
        for f in net.family.iter() {
            if own.contains(&f.app_id) {
                continue;
            }
            let r = map.entry(f.app_id).or_insert_with(|| Row {
                appid: f.app_id,
                name: f.name.clone(),
                installed: false,
                ready: false,
                needs_update: false,
                playtime_min: None,
                size: 0,
                last_played: 0,
                family: false,
                owner: None,
            });
            r.family = true;
            r.owner = f.owner_steamid;
        }
        for r in map.values_mut() {
            r.last_played = self.last_played.get(&r.appid).copied().unwrap_or(0);
        }
        // Non-Steam games ("Add a game" button).
        for r in self.custom_rows() {
            map.insert(r.appid, r);
        }
        map
    }

    /// Library rows with filters (search, "installed only", collection) and sorting.
    pub(crate) fn rows(&self, net: &NetState) -> std::sync::Arc<Vec<Row>> {
        use std::hash::{Hash, Hasher};
        let map = self.row_map(net);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.row_map_key(), &self.filter, self.only_installed, &self.collection, &self.genre, self.settings.show_family).hash(&mut h);
        (self.settings.sort as u8, &self.want).hash(&mut h);
        if self.facts_used() {
            net.store.locked().facts.len().hash(&mut h);
        }
        match self.settings.sort {
            settings::Sort::Metacritic => net.metacritic.len().hash(&mut h),
            settings::Sort::Added => net.added.len().hash(&mut h),
            settings::Sort::Achievements => net.ach_progress.len().hash(&mut h),
            settings::Sort::Friends => {
                let mut n: Vec<_> = friends_in(net).into_iter().collect();
                n.sort_unstable();
                n.hash(&mut h);
            }
            _ => {}
        }
        net.collections.as_ref().map(|c| c.iter().map(|x| (x.id.clone(), x.apps.len())).collect::<Vec<_>>()).hash(&mut h);
        net.updates.as_ref().map(|u| u.len()).hash(&mut h);
        // Smart collections: their rules are part of the key; with a genre the loaded store tags too.
        format!("{:?}", self.settings.smart).hash(&mut h);
        if self.genre.is_some() || self.tags_needed(net) {
            net.store.locked().apps.len().hash(&mut h);
        }
        let key = h.finish();
        {
            let c = self.row_cache.borrow();
            if c.2 == key {
                return c.3.clone();
            }
        }
        let rows = std::sync::Arc::new(self.build_rows(&map, net));
        let mut c = self.row_cache.borrow_mut();
        c.2 = key;
        c.3 = rows.clone();
        rows
    }

    /// Whether a row belongs to a collection (None - "All games": without "Hidden", family games by
    /// the setting). The same rules for the shown list and for the library home shelves.
    pub(crate) fn coll_pred<'a>(&'a self, id: Option<&'a str>, net: &'a NetState) -> Box<dyn Fn(&Row) -> bool + 'a> {
        let colls = net.collections.as_deref().unwrap_or(&[]);
        let hidden: std::collections::HashSet<u32> = colls
            .iter()
            .find(|c| c.id == "hidden")
            .map(|c| c.apps.iter().copied().collect())
            .unwrap_or_default();
        let selected = id.and_then(|id| colls.iter().find(|c| c.id == id));
        let has_update = move |r: &Row| r.needs_update || net.updates.as_ref().is_some_and(|u| u.contains(&r.appid));
        // A smart collection: its rules, the genre by the store tags loaded so far.
        let smart_rules = id.and_then(|id| id.strip_prefix(smartcoll::PREFIX)).and_then(|i| i.parse::<usize>().ok()).and_then(|i| self.settings.smart.get(i)).cloned();
        let show_family = self.settings.show_family;
        Box::new(move |r: &Row| match (id, selected) {
            (Some(FAMILY), _) => r.family,
            (Some(UNPLAYED), _) => !r.family && r.playtime_min == Some(0) && !hidden.contains(&r.appid),
            (Some(READY), _) => r.ready && !has_update(r) && !hidden.contains(&r.appid),
            (Some(UPDATES), _) => r.ready && has_update(r),
            (Some(id), _) if id.starts_with(smartcoll::PREFIX) => {
                let Some(s) = smart_rules.as_ref().filter(|_| !hidden.contains(&r.appid)) else { return false };
                let tags = s.genre.as_ref().and_then(|_| top_tags(net, r.appid));
                s.fits(r, tags.as_deref(), has_update(r))
            }
            (_, Some(c)) => match &c.filter {
                // A Steam dynamic collection: by its filters (store tags as loaded so far).
                Some(f) => {
                    let tags: Option<Vec<u32>> = net.store.locked().apps.get(&r.appid).map(|a| a.tags.iter().map(|t| t.id).collect());
                    let facts = crate::dynfilter::Facts {
                        appid: r.appid,
                        name: &r.name,
                        installed: r.installed,
                        played: r.playtime_min.unwrap_or(0) > 0,
                        tags: tags.as_deref(),
                    };
                    f.contains(&facts, &c.added, &c.removed)
                }
                None => c.apps.contains(&r.appid),
            },
            // A collection that no longer exists: nothing.
            (Some(_), None) => false,
            (None, _) => !hidden.contains(&r.appid) && (show_family || !r.family),
        })
    }

    /// How many games a Steam collection shows. A dynamic one has no list of its own: its games are
    /// counted by the filters (once per change of the library).
    pub(crate) fn coll_len(&self, c: &colls::Coll, net: &NetState) -> usize {
        thread_local! {
            static SEEN: std::cell::RefCell<HashMap<String, (u64, usize)>> = Default::default();
        }
        if c.filter.is_none() {
            return c.apps.len();
        }
        let key = self.row_map_key();
        if let Some(n) = SEEN.with(|s| s.borrow().get(&c.id).filter(|x| x.0 == key).map(|x| x.1)) {
            return n;
        }
        let pred = self.coll_pred(Some(&c.id), net);
        let n = self.row_map(net).values().filter(|r| pred(r)).count();
        SEEN.with(|s| s.borrow_mut().insert(c.id.clone(), (key, n)));
        n
    }

    /// The shown list depends on the store data about the games (libfacts.rs).
    pub(crate) fn facts_used(&self) -> bool {
        self.want.needs_facts() || matches!(self.settings.sort, settings::Sort::Release | settings::Sort::Score)
    }

    pub(crate) fn build_rows(&self, map: &HashMap<u32, Row>, net: &NetState) -> Vec<Row> {
        let filter = self.filter.to_lowercase();
        let in_coll = self.coll_pred(self.collection.as_deref(), net);
        let mut rows: Vec<Row> = map
            .values()
            .filter(|r| !self.only_installed || r.installed)
            // README screenshots (tour, private): the user's own non-Steam games are not shown.
            .filter(|r| !(custom::is_custom(r.appid) && crate::demo::on()))
            .filter(|r| in_coll(r))
            .filter(|r| filter.is_empty() || r.name.to_lowercase().contains(&filter))
            .cloned()
            .collect();
        if let Some(g) = &self.genre {
            rows.retain(|r| top_tags(net, r.appid).is_some_and(|t| t.contains(g)));
        }
        if self.want.any() {
            let st = net.store.locked();
            rows.retain(|r| self.want.fits(r.playtime_min.unwrap_or(0) > 0 || r.last_played > 0, st.facts.get(&r.appid)));
        }
        // Names in lower case once per row (not two new strings on every comparison).
        let lower: HashMap<u32, String> = rows.iter().map(|r| (r.appid, r.name.to_lowercase())).collect();
        let by_name = |a: &Row, b: &Row| lower[&a.appid].cmp(&lower[&b.appid]);
        match self.settings.sort {
            // As in Steam: just by name (installed only - by the checkbox).
            settings::Sort::Name => rows.sort_by(by_name),
            settings::Sort::LastPlayed => {
                rows.sort_by(|a, b| b.last_played.cmp(&a.last_played).then(b.installed.cmp(&a.installed)).then(by_name(a, b)))
            }
            settings::Sort::Playtime => rows.sort_by(|a, b| {
                b.playtime_min.unwrap_or(0).cmp(&a.playtime_min.unwrap_or(0)).then(by_name(a, b))
            }),
            settings::Sort::Release | settings::Sort::Score => {
                let st = net.store.locked();
                let score = self.settings.sort == settings::Sort::Score;
                let v = |r: &Row| st.facts.get(&r.appid).map_or(0, |f| if score { f.score as u64 } else { f.released });
                rows.sort_by(|a, b| v(b).cmp(&v(a)).then(by_name(a, b)));
            }
            settings::Sort::Size => rows.sort_by(|a, b| b.size.cmp(&a.size).then(by_name(a, b))),
            settings::Sort::Metacritic => by_value(&mut rows, |r| net.metacritic.get(&r.appid).copied(), by_name),
            settings::Sort::Added => by_value(&mut rows, |r| net.added.get(&r.appid).copied(), by_name),
            settings::Sort::Achievements => by_value(&mut rows, |r| net.ach_progress.get(&r.appid).filter(|p| p.1 > 0).map(|p| (p.0 * 1000 / p.1, p.0)), by_name),
            settings::Sort::Friends => {
                let n = friends_in(net);
                by_value(&mut rows, |r| n.get(&r.appid).copied(), by_name)
            }
        }
        rows
    }
}

/// The largest value first, the games without one at the end.
fn by_value<V: Ord>(rows: &mut [Row], value: impl Fn(&Row) -> Option<V>, by_name: impl Fn(&Row, &Row) -> std::cmp::Ordering) {
    rows.sort_by(|a, b| value(b).cmp(&value(a)).then_with(|| by_name(a, b)));
}

impl LauncherApp {
    /// The title of the shown game list: the collection (smart ones too) and the genre.
    pub(crate) fn list_title(&self, net: &NetState) -> String {
        let title = match &self.collection {
            None => tr!("Все игры", "All games").to_string(),
            Some(id) if id == FAMILY => tr!("Семейная библиотека", "Family library").to_string(),
            Some(id) if id == UNPLAYED => tr!("Ни разу не запускались", "Never launched").to_string(),
            Some(id) if id == READY => tr!("Готово к игре", "Ready to play").to_string(),
            Some(id) if id == UPDATES => tr!("Есть обновление", "Update available").to_string(),
            Some(id) if id.starts_with(smartcoll::PREFIX) => id
                .strip_prefix(smartcoll::PREFIX)
                .and_then(|i| i.parse::<usize>().ok())
                .and_then(|i| self.settings.smart.get(i))
                .map(|s| s.name.clone())
                .unwrap_or_else(|| tr!("Коллекция", "Collection").into()),
            Some(id) => net
                .collections
                .as_ref()
                .and_then(|c| c.iter().find(|c| &c.id == id))
                .map(|c| c.name.clone())
                .unwrap_or_else(|| tr!("Коллекция", "Collection").into()),
        };
        match &self.genre {
            Some(g) => format!("{title} · {g}"),
            None => title,
        }
    }
}

/// A game's genres: its first 8 store tags (the most prominent ones on the Steam page), if loaded.
fn top_tags(net: &NetState, appid: u32) -> Option<Vec<String>> {
    net.store.locked().apps.get(&appid).map(|a| a.tags.iter().take(8).filter_map(|t| t.name.clone()).collect())
}

/// Library home shelves, as in Steam: the user adds, changes, removes and moves them.
/// Kinds: "recent", "next", "most", "installed", "updates", "family" and "coll:<collection id>".
pub(crate) const SHELF_KINDS: [&str; 7] = ["recent", "next", "most", "friends", "installed", "updates", "family"];

impl LauncherApp {
    /// All shelf kinds that can be chosen now, with their titles (collections included).
    pub(crate) fn shelf_kinds(&self, net: &NetState) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = SHELF_KINDS.iter().map(|k| (k.to_string(), shelf_title(k, self, net))).collect();
        for c in net.collections.as_deref().unwrap_or(&[]) {
            if c.id != "hidden" {
                out.push((format!("coll:{}", c.id), c.name.clone()));
            }
        }
        for (i, s) in self.settings.smart.iter().enumerate() {
            out.push((format!("coll:{}{i}", smartcoll::PREFIX), s.name.clone()));
        }
        out
    }

    /// The games of one shelf (at most `limit`), in the order of the shelf.
    pub(crate) fn shelf_rows(&self, kind: &str, map: &HashMap<u32, Row>, net: &NetState, limit: usize) -> Vec<Row> {
        // The family shelf does not depend on "Show family games in All games".
        let fits = self.coll_pred(if kind == "family" { Some(FAMILY) } else { kind.strip_prefix("coll:") }, net);
        let mut r: Vec<Row> = map.values().filter(|r| fits(r)).cloned().collect();
        drop(fits);
        r.retain(|r| !(custom::is_custom(r.appid) && crate::demo::on()));
        let has_update = |r: &Row| r.needs_update || net.updates.as_ref().is_some_and(|u| u.contains(&r.appid));
        let name = |r: &Row| r.name.to_lowercase();
        match kind {
            "recent" => {
                r.retain(|r| r.last_played > 0);
                r.sort_by(|a, b| b.last_played.cmp(&a.last_played));
            }
            // Owned games never launched, installed ones first (Steam's "Play Next" idea).
            "next" => {
                r.retain(|r| r.playtime_min == Some(0) && !r.family && !custom::is_custom(r.appid));
                r.sort_by_key(|r| (!r.installed, name(r)));
            }
            "most" => {
                r.retain(|r| r.playtime_min.unwrap_or(0) > 0);
                r.sort_by(|a, b| b.playtime_min.cmp(&a.playtime_min));
            }
            "installed" => {
                r.retain(|r| r.ready);
                r.sort_by(|a, b| b.last_played.cmp(&a.last_played).then_with(|| name(a).cmp(&name(b))));
            }
            "updates" => {
                r.retain(|r| r.ready && has_update(r));
                r.sort_by_key(name);
            }
            "family" => r.sort_by_key(name),
            // The games friends are in now, then those they played in the last two weeks.
            "friends" => {
                let n = friends_in(net);
                r.retain(|r| n.contains_key(&r.appid));
                r.sort_by_key(|r| (std::cmp::Reverse(n[&r.appid]), name(r)));
            }
            // A collection: recently played first, as Steam sorts a collection shelf by default.
            _ => r.sort_by(|a, b| b.last_played.cmp(&a.last_played).then_with(|| name(a).cmp(&name(b)))),
        }
        r.truncate(limit);
        r
    }
}

/// How many friends are in each game now and how many played it in the last two weeks.
pub(crate) fn friends_in(net: &NetState) -> HashMap<u32, (u32, u32)> {
    let mut n: HashMap<u32, (u32, u32)> = HashMap::new();
    for f in net.roster.reading().values().filter(|f| f.is_friend() && Some(f.steam_id) != net.my_id) {
        if let Some(app) = f.game_app_id.filter(|a| *a != 0) {
            n.entry(app).or_default().0 += 1;
        }
    }
    for g in net.activity.iter().flatten().flatten().flat_map(|f| &f.games) {
        n.entry(g.appid).or_default().1 += 1;
    }
    n
}

/// A shelf's title.
pub(crate) fn shelf_title(kind: &str, app: &LauncherApp, net: &NetState) -> String {
    match kind {
        "recent" => tr!("Недавние игры", "Recent Games").into(),
        "next" => tr!("Во что сыграть дальше", "Play Next").into(),
        "most" => tr!("Больше всего часов", "Most Played").into(),
        "friends" => tr!("Играют друзья", "Friends Playing").into(),
        "installed" => tr!("Установленные", "Installed").into(),
        "updates" => tr!("Есть обновление", "Update Available").into(),
        "family" => tr!("Семейная библиотека", "Family Library").into(),
        k => {
            let id = k.strip_prefix("coll:").unwrap_or(k);
            if let Some(i) = id.strip_prefix(smartcoll::PREFIX).and_then(|i| i.parse::<usize>().ok()) {
                return app.settings.smart.get(i).map(|s| s.name.clone()).unwrap_or_else(|| tr!("Коллекция", "Collection").into());
            }
            net.collections.as_deref().and_then(|c| c.iter().find(|c| c.id == id)).map(|c| c.name.clone()).unwrap_or_else(|| tr!("Коллекция", "Collection").into())
        }
    }
}
