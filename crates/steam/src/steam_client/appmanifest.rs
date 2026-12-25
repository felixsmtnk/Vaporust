//! Changing `appmanifest_<appid>.acf`, in which Steam keeps what is installed. Only the fields a
//! finished download changes are touched: everything else Steam wrote there stays as it was.

use crate::core::vdf_text::{Tok, escape, unescape, vdf_tokens};
use std::collections::{HashMap, HashSet};

/// Steam's "fully installed" and "needs an update" bits of `StateFlags`.
const INSTALLED: u32 = 4;
const UPDATE: u32 = 2;

/// One entry that lies directly in a block. The places are of the text the block was read from.
struct Entry<'a> {
    key: &'a str,
    start: usize,
    end: usize,
    /// Still escaped, with the place of its first quote; None - the entry is a block itself.
    value: Option<(usize, &'a str)>,
}

/// The entries of the first block of `raw`, and where its closing brace is.
fn block(raw: &str) -> (Vec<Entry<'_>>, Option<usize>) {
    let mut entries: Vec<Entry> = Vec::new();
    let mut key: Option<(usize, &str)> = None;
    let mut depth = 0;
    for token in vdf_tokens(raw) {
        match token {
            Tok::Open(_) => {
                if depth == 1
                    && let Some((start, name)) = key
                {
                    entries.push(Entry { key: name, start, end: start, value: None });
                }
                key = None;
                depth += 1;
            }
            Tok::Close(at) => {
                key = None;
                depth -= 1;
                match depth {
                    1 => {
                        if let Some(last) = entries.last_mut() {
                            last.end = at + 1;
                        }
                    }
                    i32::MIN..=0 => return (entries, (depth == 0).then_some(at)),
                    _ => {}
                }
            }
            Tok::Str(at, text) if depth == 1 => match key.take() {
                Some((start, name)) => {
                    entries.push(Entry { key: name, start, end: at + text.len() + 2, value: Some((at, text)) });
                }
                None => key = Some((at, text)),
            },
            Tok::Str(at, text) => key = Some((at, text)),
        }
    }
    (entries, None)
}

fn find<'a>(raw: &'a str, key: &str) -> Option<Entry<'a>> {
    block(raw).0.into_iter().find(|e| e.key.eq_ignore_ascii_case(key))
}

/// The text of a direct entry of the first block.
fn get(raw: &str, key: &str) -> Option<String> {
    Some(unescape(find(raw, key)?.value?.1))
}

/// A direct block of the first block, with its name.
fn sub<'a>(raw: &'a str, name: &str) -> Option<&'a str> {
    let e = find(raw, name).filter(|e| e.value.is_none())?;
    raw.get(e.start..e.end)
}

/// Add `entry` as the last one of the first block, on a line of its own.
fn push(raw: &mut String, entry: impl FnOnce(&str) -> String) {
    let Some(close) = block(raw).1 else { return };
    let line = raw[..close].rfind('\n').map_or(0, |n| n + 1);
    let lead = &raw[line..close];
    if lead.trim().is_empty() {
        let indent = format!("{lead}\t");
        let text = format!("{indent}{}\n", entry(&indent));
        raw.insert_str(line, &text);
    } else {
        let text = format!("\n\t{}\n", entry("\t"));
        raw.insert_str(close, &text);
    }
}

/// Set the text of a direct entry, adding it if there is none.
fn set(raw: &mut String, key: &str, value: &str) {
    let quoted = format!("\"{}\"", escape(value));
    match find(raw, key).and_then(|e| e.value) {
        Some((at, old)) => raw.replace_range(at..at + old.len() + 2, &quoted),
        None => push(raw, |_| format!("\"{key}\"\t\t{quoted}")),
    }
}

/// Take an entry out, with its line if nothing else is on it.
fn cut(raw: &mut String, start: usize, end: usize) {
    let line = raw[..start].rfind('\n').map_or(0, |n| n + 1);
    let next = raw[end..].find('\n').map_or(raw.len(), |n| end + n + 1);
    if raw[line..start].trim().is_empty() && raw[end..next].trim().is_empty() {
        raw.replace_range(line..next, "");
    } else {
        raw.replace_range(start..end, "");
    }
}

/// Change a direct block, adding an empty one first if there is none.
fn edit_sub(raw: &mut String, name: &str, edit: impl FnOnce(&mut String)) {
    if sub(raw, name).is_none() {
        push(raw, |indent| format!("\"{name}\"\n{indent}{{\n{indent}}}"));
    }
    if let Some(e) = find(raw, name)
        && let Some(text) = raw.get(e.start..e.end)
    {
        let mut text = text.to_string();
        let range = e.start..e.end;
        edit(&mut text);
        raw.replace_range(range, &text);
    }
}

/// A finished download.
#[derive(Default)]
pub(super) struct Record<'a> {
    pub appid: u32,
    pub name: &'a str,
    pub installdir: &'a str,
    /// Depot, manifest, size.
    pub depots: &'a [(u32, u64, u64)],
    /// Which of the depots belong to a DLC.
    pub dlc: HashMap<u32, u32>,
    pub buildid: Option<&'a str>,
    /// Steam is asked not to update the game by itself.
    pub pin: bool,
    /// Written only where no language is chosen yet.
    pub language: Option<&'a str>,
    /// Written only where no owner is known.
    pub owner: Option<u64>,
    /// Only a part of the depots was downloaded: the others stay installed.
    pub partial: bool,
}

/// `old` with a finished download written down. Without `old` - a new appmanifest.
pub(super) fn record(old: Option<&str>, r: &Record) -> String {
    let old = old.filter(|raw| block(raw).1.is_some());
    let mut out = old.map_or_else(
        || {
            let mut new = String::from("\"AppState\"\n{\n}\n");
            for (key, value) in [("appid", r.appid.to_string().as_str()), ("Universe", "1"), ("name", r.name), ("AutoUpdateBehavior", "0")] {
                set(&mut new, key, value);
            }
            new
        },
        str::to_string,
    );
    set(&mut out, "StateFlags", &INSTALLED.to_string());
    set(&mut out, "installdir", r.installdir);
    if r.buildid.is_some() || get(&out, "buildid").is_none() {
        set(&mut out, "buildid", r.buildid.unwrap_or("0"));
    }
    if let Some(owner) = r.owner
        && get(&out, "LastOwner").is_none_or(|o| o.trim() == "0")
    {
        set(&mut out, "LastOwner", &owner.to_string());
    }
    if r.pin {
        set(&mut out, "AutoUpdateBehavior", "1");
    }
    // Nothing of an update Steam had planned or begun is left to do.
    for key in ["TargetBuildID", "UpdateResult", "ScheduledAutoUpdate", "StagingSize"] {
        if get(&out, key).is_some() {
            set(&mut out, key, "0");
        }
    }
    for (all, done) in [("BytesToDownload", "BytesDownloaded"), ("BytesToStage", "BytesStaged")] {
        if let Some(all) = get(&out, all) {
            set(&mut out, done, &all);
        }
    }
    put_depots(&mut out, r.depots, &r.dlc, r.partial);
    if let Some(language) = r.language
        && sub(&out, "UserConfig").and_then(|b| get(b, "language")).is_none_or(|l| l.trim().is_empty())
    {
        for name in ["UserConfig", "MountedConfig"] {
            edit_sub(&mut out, name, |b| set(b, "language", language));
        }
    }
    if old != Some(out.as_str()) {
        set(&mut out, "LastUpdated", &crate::core::time::now_unix().to_string());
    }
    out
}

/// Write `depots` into `InstalledDepots`. Others stay if they are of a DLC, or if `keep` says so.
fn put_depots(raw: &mut String, depots: &[(u32, u64, u64)], dlc: &HashMap<u32, u32>, keep: bool) {
    let mut size = 0u64;
    edit_sub(raw, "InstalledDepots", |list| {
        let new: HashSet<String> = depots.iter().map(|d| d.0.to_string()).collect();
        let gone: Vec<(usize, usize)> = block(list)
            .0
            .iter()
            .filter(|e| !keep && !new.contains(e.key) && get(&list[e.start..e.end], "dlcappid").is_none())
            .map(|e| (e.start, e.end))
            .collect();
        for (start, end) in gone.into_iter().rev() {
            cut(list, start, end);
        }
        for (depot, manifest, size) in depots {
            edit_sub(list, &depot.to_string(), |d| {
                set(d, "manifest", &manifest.to_string());
                set(d, "size", &size.to_string());
                if let Some(app) = dlc.get(depot) {
                    set(d, "dlcappid", &app.to_string());
                }
            });
        }
        let sizes = block(list).0.into_iter().filter_map(|e| get(&list[e.start..e.end], "size")?.trim().parse::<u64>().ok());
        size = sizes.sum();
    });
    set(raw, "SizeOnDisk", &size.to_string());
}

/// The base game's appmanifest with the depots of a DLC installed and the DLC turned on.
pub(super) fn with_dlc(raw: &str, dlc: u32, depots: &[(u32, u64, u64)]) -> String {
    let mut out = raw.to_string();
    if !depots.is_empty() {
        put_depots(&mut out, depots, &depots.iter().map(|d| (d.0, dlc)).collect(), true);
    }
    with_dlc_enabled(&out, dlc, true)
}

/// Turn a DLC on or off: Steam keeps the list of those that are off.
pub(super) fn with_dlc_enabled(raw: &str, dlc: u32, enabled: bool) -> String {
    let mut out = raw.to_string();
    for name in ["UserConfig", "MountedConfig"] {
        let old = sub(&out, name).and_then(|b| get(b, "DisabledDLC"));
        // To turn something on, there is nothing to add.
        if old.is_none() && enabled {
            continue;
        }
        let mut list: Vec<u32> = ids(old.as_deref().unwrap_or(""));
        list.retain(|&id| id != dlc);
        if !enabled {
            list.push(dlc);
        }
        let list: Vec<String> = list.iter().map(u32::to_string).collect();
        edit_sub(&mut out, name, |b| set(b, "DisabledDLC", &list.join(",")));
    }
    out
}

/// "10, 20" as numbers.
pub(super) fn ids(list: &str) -> Vec<u32> {
    list.split(',').filter_map(|id| id.trim().parse().ok()).collect()
}

/// The DLCs that are turned off.
pub(super) fn disabled_dlc(raw: &str) -> HashSet<u32> {
    let of = |name| sub(raw, name).and_then(|b| get(b, "DisabledDLC"));
    ["UserConfig", "MountedConfig"].into_iter().filter_map(of).flat_map(|list| ids(&list)).collect()
}

/// Installed depots that belong to a DLC, with that DLC.
pub(super) fn dlc_depots(raw: &str) -> HashMap<u32, u32> {
    let Some(list) = sub(raw, "InstalledDepots") else { return HashMap::new() };
    let dlc = |e: &Entry| get(&list[e.start..e.end], "dlcappid")?.trim().parse().ok();
    block(list).0.iter().filter_map(|e| Some((e.key.parse().ok()?, dlc(e)?))).collect()
}

/// Mark or unmark the game as needing an update.
pub(super) fn with_update_mark(raw: &str, marked: bool) -> String {
    let mut out = raw.to_string();
    let flags = get(raw, "StateFlags").and_then(|f| f.trim().parse().ok()).unwrap_or(INSTALLED);
    set(&mut out, "StateFlags", &(if marked { flags | UPDATE } else { flags & !UPDATE }).to_string());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::acf::{installed_depots, parse_app_manifest};

    /// As Steam writes it.
    const STEAM: &str = "\"AppState\"\n{\n\t\"appid\"\t\t\"70\"\n\t\"Universe\"\t\t\"1\"\n\t\"name\"\t\t\"Game \\\"1\\\"\"\n\t\"StateFlags\"\t\t\"6\"\n\
        \t\"installdir\"\t\t\"Game\"\n\t\"LastUpdated\"\t\t\"5\"\n\t\"LastPlayed\"\t\t\"1781732299\"\n\t\"SizeOnDisk\"\t\t\"160\"\n\t\"buildid\"\t\t\"7\"\n\
        \t\"LastOwner\"\t\t\"76561198000000001\"\n\t\"BytesToDownload\"\t\t\"50\"\n\t\"BytesDownloaded\"\t\t\"10\"\n\t\"AutoUpdateBehavior\"\t\t\"2\"\n\
        \t\"TargetBuildID\"\t\t\"8\"\n\t\"InstalledDepots\"\n\t{\n\
        \t\t\"71\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"1\"\n\t\t\t\"size\"\t\t\"10\"\n\t\t}\n\
        \t\t\"72\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"2\"\n\t\t\t\"size\"\t\t\"70\"\n\t\t\t\"dlcappid\"\t\t\"700\"\n\t\t}\n\
        \t\t\"73\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"3\"\n\t\t\t\"size\"\t\t\"80\"\n\t\t}\n\t}\n\
        \t\"SharedDepots\"\n\t{\n\t\t\"228988\"\t\t\"228980\"\n\t}\n\
        \t\"UserConfig\"\n\t{\n\t\t\"language\"\t\t\"german\"\n\t\t\"BetaKey\"\t\t\"beta\"\n\t}\n\
        \t\"MountedConfig\"\n\t{\n\t\t\"language\"\t\t\"german\"\n\t}\n}\n";

    #[test]
    fn an_update_changes_only_its_own_fields() {
        let r = Record {
            appid: 70,
            name: "Other name",
            installdir: "Game",
            depots: &[(71, 11, 20), (74, 44, 5)],
            buildid: Some("8"),
            language: Some("english"),
            owner: Some(1),
            ..Default::default()
        };
        let new = record(Some(STEAM), &r);
        let expected = STEAM
            .replace("\"StateFlags\"\t\t\"6\"", "\"StateFlags\"\t\t\"4\"")
            .replace("\"BytesDownloaded\"\t\t\"10\"", "\"BytesDownloaded\"\t\t\"50\"")
            .replace("\"TargetBuildID\"\t\t\"8\"", "\"TargetBuildID\"\t\t\"0\"")
            .replace("\"buildid\"\t\t\"7\"", "\"buildid\"\t\t\"8\"")
            .replace("\"SizeOnDisk\"\t\t\"160\"", "\"SizeOnDisk\"\t\t\"95\"")
            .replace("\"manifest\"\t\t\"1\"\n\t\t\t\"size\"\t\t\"10\"", "\"manifest\"\t\t\"11\"\n\t\t\t\"size\"\t\t\"20\"")
            .replace(
                "\t\t\"73\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"3\"\n\t\t\t\"size\"\t\t\"80\"\n",
                "\t\t\"74\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"44\"\n\t\t\t\"size\"\t\t\"5\"\n",
            );
        let stamp = get(&new, "LastUpdated").unwrap();
        assert_eq!(new, expected.replace("\"LastUpdated\"\t\t\"5\"", &format!("\"LastUpdated\"\t\t\"{stamp}\"")));
        assert_ne!(stamp, "5");
        // The same once more: not a byte changes, not even the time.
        assert_eq!(record(Some(&new), &r), new);
        // A pin is a change.
        assert_ne!(record(Some(&new), &Record { pin: true, depots: r.depots, ..r }), new);
    }

    #[test]
    fn a_partial_download_keeps_the_other_depots() {
        let r = Record { appid: 70, installdir: "Game", depots: &[(74, 4, 1)], partial: true, ..Default::default() };
        let new = record(Some(STEAM), &r);
        assert_eq!(installed_depots(&new), HashMap::from([(71, 1), (72, 2), (73, 3), (74, 4)]));
        assert_eq!(get(&new, "buildid").as_deref(), Some("7"));
    }

    #[test]
    fn a_new_record() {
        let r = Record {
            appid: 1,
            name: "A \"B\" {C}\\",
            installdir: "Folder",
            depots: &[(2, 3, 4), (5, 6, 7)],
            dlc: HashMap::from([(5, 50)]),
            buildid: Some("9"),
            language: Some("german"),
            owner: Some(76561198000000001),
            ..Default::default()
        };
        // A damaged file is as good as none.
        for old in [None, Some(""), Some("\"AppState\" {")] {
            let raw = record(old, &r);
            let m = parse_app_manifest(&raw);
            assert_eq!(m.display_name().as_deref(), Some(r.name));
            assert_eq!((m.app_id, m.install_dir.as_deref(), m.language.as_deref()), (Some(1), Some("Folder"), Some("german")));
            assert_eq!((m.last_owner, m.build_id, m.size_on_disk), (r.owner, 9, 11));
            assert!(m.state_flags == Some(4) && !m.update_pending() && m.last_updated > 0);
            assert_eq!(installed_depots(&raw), HashMap::from([(2, 3), (5, 6)]));
            assert_eq!(dlc_depots(&raw), HashMap::from([(5, 50)]));
            assert!(steam_vdf_parser::parse_text(&raw).is_ok());
        }
    }

    #[test]
    fn turning_a_dlc_off_and_on() {
        let off = with_dlc_enabled(&with_dlc_enabled(STEAM, 700, false), 701, false);
        assert_eq!(disabled_dlc(&off), HashSet::from([700, 701]));
        let on = with_dlc_enabled(&off, 700, true);
        assert_eq!(disabled_dlc(&on), HashSet::from([701]));
        assert_eq!(on.matches("DisabledDLC").count(), 2);
        // Nothing to turn on: nothing changes.
        assert_eq!(with_dlc_enabled(STEAM, 700, true), STEAM);
        // Also in a file with no settings yet.
        let bare = "\"AppState\"\n{\n\t\"appid\"\t\t\"1\"\n}\n";
        assert_eq!(disabled_dlc(&with_dlc_enabled(bare, 5, false)), HashSet::from([5]));
    }

    #[test]
    fn an_installed_dlc_is_written_into_its_game() {
        // The build number of the game is the number of a depot too.
        let raw = STEAM.replace("\"buildid\"\t\t\"7\"", "\"buildid\"\t\t\"75\"");
        let new = with_dlc(&with_dlc_enabled(&raw, 750, false), 750, &[(75, 9, 100), (72, 8, 1)]);
        assert_eq!(installed_depots(&new), HashMap::from([(71, 1), (72, 8), (73, 3), (75, 9)]));
        assert_eq!(dlc_depots(&new), HashMap::from([(72, 750), (75, 750)]));
        assert_eq!(get(&new, "buildid").as_deref(), Some("75"));
        assert_eq!(get(&new, "SizeOnDisk").as_deref(), Some("191"));
        assert!(disabled_dlc(&new).is_empty());
    }

    #[test]
    fn the_update_mark() {
        let raw = "\"AppState\"\n{\n\t\"appid\"\t\t\"10\"\n\t\"StateFlags\"\t\t\"4\"\n}\n";
        let marked = with_update_mark(raw, true);
        assert_eq!(marked, raw.replace("\"4\"", "\"6\""));
        assert_eq!(with_update_mark(&marked, true), marked);
        assert_eq!(with_update_mark(&marked, false), raw);
    }

    #[test]
    fn everything_on_one_line() {
        let raw = "\"AppState\" { \"appid\" \"1\" \"InstalledDepots\" { \"2\" { \"manifest\" \"3\" } \"4\" { \"manifest\" \"5\" } } }";
        let new = record(Some(raw), &Record { appid: 1, installdir: "x", depots: &[(4, 6, 1)], ..Default::default() });
        assert_eq!(installed_depots(&new), HashMap::from([(4, 6)]));
        assert!(steam_vdf_parser::parse_text(&new).is_ok(), "{new}");
        for broken in ["", "}", "{{{", "\"a\" { \"b\"", "\"a\" \"b\" }"] {
            with_update_mark(broken, true);
            with_dlc(broken, 1, &[(1, 1, 1)]);
        }
    }
}
