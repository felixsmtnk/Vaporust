//! Game launch options: the LaunchOptions field in the Steam user's localconfig.vdf.
//!
//! Path in the file: UserLocalConfigStore / Software / Valve / Steam / apps / <appid> / LaunchOptions.
//! Steam rewrites this file on exit, so it can be saved only while Steam is closed.
//! The file is edited line by line: everything except the one needed line stays byte for byte.

use std::{
    fs,
    path::{Path, PathBuf},
};

const APPS_PATH: [&str; 5] = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"];

/// SteamID of the account signed in to Vaporust (0 - none): its Steam folder is used first.
pub static ACCOUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Called on login and logout.
pub fn set_account(steam_id: u64) {
    ACCOUNT.store(steam_id, std::sync::atomic::Ordering::Relaxed);
}

/// The current user's localconfig.vdf. With several Steam accounts on the PC - the folder of the
/// account signed in to Vaporust (userdata/<account number>); otherwise (no login, no such folder)
/// the most recently modified one (Steam rewrites it every time the logged-in account exits).
pub fn find_localconfig(steam_dir: &Path) -> Option<PathBuf> {
    let id = ACCOUNT.load(std::sync::atomic::Ordering::Relaxed);
    if id > 76561197960265728 {
        let p = steam_dir.join("userdata").join((id - 76561197960265728).to_string()).join("config").join("localconfig.vdf");
        if p.is_file() {
            return Some(p);
        }
    }
    fs::read_dir(steam_dir.join("userdata"))
        .ok()?
        .flatten()
        .map(|e| e.path().join("config").join("localconfig.vdf"))
        .filter_map(|p| {
            let t = fs::metadata(&p).ok()?.modified().ok()?;
            Some((t, p))
        })
        .max_by_key(|(t, _)| *t)
        .map(|(_, p)| p)
}

/// Quoted strings from a VDF line (handling \" and \\).
fn tokens(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '/' && line.trim_start().starts_with("//") {
            break;
        }
        if c != '"' {
            continue;
        }
        let mut s = String::new();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some('n') => s.push('\n'),
                    Some('t') => s.push('\t'),
                    Some(o) => s.push(o),
                    None => {}
                },
                '"' => break,
                _ => s.push(c),
            }
        }
        out.push(s);
    }
    out
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Where the game block and its LaunchOptions line are in the file.
#[derive(Default)]
struct Found {
    /// Line with the closing brace of the apps block.
    apps_close: Option<usize>,
    /// Line with the closing brace of the game block.
    app_close: Option<usize>,
    /// The "LaunchOptions" line inside the game block and its value.
    launch: Option<(usize, String)>,
}

fn locate(lines: &[&str], appid: u32) -> Found {
    let appid = appid.to_string();
    let mut stack: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    let mut found = Found::default();

    let is_apps = |st: &[String]| {
        st.len() == APPS_PATH.len()
            && st.iter().zip(APPS_PATH).all(|(a, b)| a.eq_ignore_ascii_case(b))
    };
    let is_app = |st: &[String]| st.len() == APPS_PATH.len() + 1 && is_apps(&st[..APPS_PATH.len()]) && st[APPS_PATH.len()] == appid;

    for (i, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t == "{" {
            stack.push(pending.take().unwrap_or_default());
            continue;
        }
        if t == "}" {
            if is_app(&stack) {
                found.app_close = Some(i);
            } else if is_apps(&stack) {
                found.apps_close = Some(i);
            }
            stack.pop();
            continue;
        }
        let tk = tokens(t);
        match tk.len() {
            1 => pending = Some(tk[0].clone()),
            2.. => {
                if is_app(&stack) && tk[0].eq_ignore_ascii_case("LaunchOptions") {
                    found.launch = Some((i, tk[1].clone()));
                }
            }
            _ => {}
        }
    }
    found
}

/// When games were last launched (unix time) - the LastPlayed field in the same apps section.
pub fn read_last_played(localconfig: &Path) -> std::collections::HashMap<u32, u64> {
    let mut out = std::collections::HashMap::new();
    let Ok(text) = fs::read_to_string(localconfig) else {
        return out;
    };
    let mut stack: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    let in_app = |st: &[String]| {
        st.len() == APPS_PATH.len() + 1
            && st.iter().zip(APPS_PATH).all(|(a, b)| a.eq_ignore_ascii_case(b))
    };
    for line in text.lines() {
        let t = line.trim();
        if t == "{" {
            stack.push(pending.take().unwrap_or_default());
            continue;
        }
        if t == "}" {
            stack.pop();
            continue;
        }
        let tk = tokens(t);
        match tk.len() {
            1 => pending = Some(tk[0].clone()),
            2.. if in_app(&stack) && tk[0].eq_ignore_ascii_case("LastPlayed") => {
                if let (Ok(app), Ok(time)) = (stack[APPS_PATH.len()].parse::<u32>(), tk[1].parse::<u64>()) {
                    out.insert(app, time);
                }
            }
            _ => {}
        }
    }
    out
}

/// Current launch options of a game ("" if not set).
pub fn read(localconfig: &Path, appid: u32) -> Result<String, String> {
    let text = fs::read_to_string(localconfig)
        .map_err(|e| trf!("Не удалось прочитать настройки Steam: {e}", "Could not read Steam settings: {e}"))?;
    let lines: Vec<&str> = text.split('\n').collect();
    Ok(locate(&lines, appid).launch.map(|(_, v)| v).unwrap_or_default())
}

/// Write launch options. Steam must be closed.
pub fn write(localconfig: &Path, appid: u32, value: &str) -> Result<(), String> {
    let text = fs::read_to_string(localconfig)
        .map_err(|e| trf!("Не удалось прочитать настройки Steam: {e}", "Could not read Steam settings: {e}"))?;
    let lines: Vec<&str> = text.split('\n').collect();
    let found = locate(&lines, appid);
    let mut out: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
    let tabs = |n: usize| "\t".repeat(n);
    let depth = APPS_PATH.len() + 1; // depth of the game block contents
    let value = value.trim().replace(['\r', '\n'], " ");
    let kv = format!("{}\"LaunchOptions\"\t\t\"{}\"", tabs(depth), escape(&value));

    if let Some((i, _)) = found.launch {
        // Keep the indentation as it was in the file.
        let indent: String = lines[i].chars().take_while(|c| c.is_whitespace()).collect();
        out[i] = format!("{indent}\"LaunchOptions\"\t\t\"{}\"", escape(&value));
    } else if value.is_empty() {
        return Ok(()); // nothing to remove
    } else if let Some(i) = found.app_close {
        out.insert(i, kv);
    } else if let Some(i) = found.apps_close {
        let block = [
            format!("{}\"{appid}\"", tabs(depth - 1)),
            format!("{}{{", tabs(depth - 1)),
            kv,
            format!("{}}}", tabs(depth - 1)),
        ];
        for (k, l) in block.into_iter().enumerate() {
            out.insert(i + k, l);
        }
    } else {
        return Err(tr!("В настройках Steam не найден раздел apps. Запустите Steam один раз обычным способом.", "The apps section was not found in Steam settings. Start Steam once the usual way.").into());
    }

    // Backup before our first edit, then write via a temporary file.
    let backup = localconfig.with_extension("vdf.vaporust.bak");
    if !backup.exists() {
        fs::copy(localconfig, &backup).map_err(|e| trf!("Не удалось сделать резервную копию: {e}", "Could not make a backup: {e}"))?;
    }
    let tmp = localconfig.with_extension("vdf.vaporust.tmp");
    fs::write(&tmp, out.join("\n")).map_err(|e| trf!("Не удалось записать настройки: {e}", "Could not write the settings: {e}"))?;
    fs::rename(&tmp, localconfig).map_err(|e| trf!("Не удалось записать настройки: {e}", "Could not write the settings: {e}"))?;

    // Check: read it back.
    let back = read(localconfig, appid)?;
    if back != value {
        return Err(trf!("После записи прочиталось «{back}» вместо «{value}».", "After writing, \"{back}\" was read instead of \"{value}\"."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\"UserLocalConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"apps\"\n\t\t\t\t{\n\t\t\t\t\t\"70\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"Playtime\"\t\t\"979\"\n\t\t\t\t\t\t\"LaunchOptions\"\t\t\"-gl\"\n\t\t\t\t\t}\n\t\t\t\t\t\"80\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"Playtime\"\t\t\"50\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n\t\"apps\"\n\t{\n\t\t\"70\"\n\t\t{\n\t\t\t\"LaunchOptions\"\t\t\"wrong\"\n\t\t}\n\t}\n}\n";

    fn tmp_file(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("vaporust_test_{name}_{}.vdf", std::process::id()));
        fs::write(&p, SAMPLE).unwrap();
        p
    }

    #[test]
    fn read_existing_and_missing() {
        let p = tmp_file("read");
        assert_eq!(read(&p, 70).unwrap(), "-gl");
        assert_eq!(read(&p, 80).unwrap(), "");
        assert_eq!(read(&p, 90).unwrap(), "");
    }

    #[test]
    fn write_replace_insert_new() {
        let p = tmp_file("write");
        write(&p, 70, "-novid \"a b\" C:\\x").unwrap();
        assert_eq!(read(&p, 70).unwrap(), "-novid \"a b\" C:\\x");
        write(&p, 80, "-high").unwrap();
        assert_eq!(read(&p, 80).unwrap(), "-high");
        write(&p, 90, "-w 800").unwrap();
        assert_eq!(read(&p, 90).unwrap(), "-w 800");
        // The second apps section (wrong path) is untouched.
        assert!(fs::read_to_string(&p).unwrap().contains("\"wrong\""));
        write(&p, 70, "").unwrap();
        assert_eq!(read(&p, 70).unwrap(), "");
    }
}

#[cfg(test)]
mod real_file {
    /// Manual check on a copy of the real file:
    /// VAPORUST_LC=<copy of localconfig.vdf> cargo test real_copy -- --ignored
    #[test]
    #[ignore]
    fn real_copy() {
        let p = std::path::PathBuf::from(std::env::var("VAPORUST_LC").unwrap());
        println!("70 = {:?}", super::read(&p, 70).unwrap());
        super::write(&p, 70, "-gl -novid").unwrap();
        super::write(&p, 3620, "-test").unwrap();
    }
}
