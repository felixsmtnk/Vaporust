//! Export the library to a CSV table (opens in Excel and LibreOffice) with a UTF-8 mark at the start.
//! The separator and the decimal mark are the Windows ones: Excel takes the columns apart by them.

use crate::net::NetState;
use crate::LauncherApp;

/// Windows regional settings: (list separator, decimal mark). ";" and "," if they are not plain.
fn marks() -> (char, char) {
    #[cfg(windows)]
    {
        use winreg::{enums::HKEY_CURRENT_USER, RegKey};
        if let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Control Panel\International") {
            let one = |n: &str| k.get_value::<String, _>(n).ok().and_then(|v| v.chars().next());
            if let (Some(l @ (',' | ';')), Some(d @ (',' | '.'))) = (one("sList"), one("sDecimal")) {
                if l != d {
                    return (l, d);
                }
            }
        }
    }
    (';', ',')
}

/// CSV field: quoted if it contains the separator, " or a line break.
fn field(s: &str, sep: char) -> String {
    if s.contains([sep, '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Table rows: (appid, name, installed, size, minutes, family, collections).
pub fn csv(rows: &[(u32, String, bool, u64, Option<u32>, bool, String)], (sep, dot): (char, char)) -> String {
    let head = tr!("appid;Название;Установлена;Размер, ГБ;Часов в игре;Семейная библиотека;Коллекции", "appid;Name;Installed;Size, GB;Hours played;Family library;Collections");
    let line = |v: Vec<String>| v.iter().map(|s| field(s, sep)).collect::<Vec<_>>().join(&sep.to_string()) + "\r\n";
    let mut out = String::from("\u{feff}");
    out.push_str(&line(head.split(';').map(String::from).collect()));
    let dot = dot.to_string();
    for (appid, name, installed, size, min, family, colls) in rows {
        let gb = if *size > 0 { format!("{:.2}", *size as f64 / 1_073_741_824.0).replace('.', &dot) } else { String::new() };
        let hours = min.map(|m| format!("{:.1}", m as f64 / 60.0).replace('.', &dot)).unwrap_or_default();
        let yes = |on: bool| if on { tr!("да", "yes").to_string() } else { String::new() };
        out.push_str(&line(vec![appid.to_string(), name.clone(), yes(*installed), gb, hours, yes(*family), colls.clone()]));
    }
    out
}

impl LauncherApp {
    /// Ask where to save and write the table of all games. Returns text for the user.
    pub(crate) fn export_library(&self, net: &NetState) -> Option<String> {
        let path = rfd::FileDialog::new()
            .set_title(tr!("Сохранить список игр", "Save the game list"))
            .set_file_name(tr!("Vaporust - мои игры.csv", "Vaporust - my games.csv"))
            .add_filter(tr!("Таблица CSV", "CSV table"), &["csv"])
            .save_file()?;
        let colls = net.collections.as_deref().unwrap_or(&[]);
        // Every collection by its own rule: dynamic and smart ones have no list of games.
        let smart: Vec<String> = (0..self.settings.smart.len()).map(|i| format!("{}{i}", crate::smartcoll::PREFIX)).collect();
        let mut all: Vec<(String, Box<dyn Fn(&crate::Row) -> bool + '_>)> = colls.iter().map(|c| (c.name.clone(), self.coll_pred(Some(&c.id), net))).collect();
        for (id, s) in smart.iter().zip(&self.settings.smart) {
            all.push((s.name.clone(), self.coll_pred(Some(id), net)));
        }
        let mut rows: Vec<_> = self
            .row_map(net)
            .values()
            .cloned()
            .map(|r| {
                let c: Vec<&str> = all.iter().filter(|c| (c.1)(&r)).map(|c| c.0.as_str()).collect();
                (r.appid, r.name, r.installed, r.size, r.playtime_min, r.family, c.join(", "))
            })
            .collect();
        rows.sort_by_key(|r| r.1.to_lowercase());
        Some(match std::fs::write(&path, csv(&rows, marks())) {
            Ok(()) => trf!("Сохранено игр: {} - {}", "Games saved: {} - {}", rows.len(), path.display()),
            Err(e) => trf!("Не удалось сохранить: {e}", "Could not save: {e}"),
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn csv_format() {
        let t = super::csv(&[
            (70, "Half-Life".into(), true, 1_073_741_824, Some(90), false, "Избранное".into()),
            (10, "Игра; с \"кавычками\"".into(), false, 0, None, true, String::new()),
        ], (';', ','));
        assert!(t.starts_with('\u{feff}'));
        let lines: Vec<&str> = t.trim_end().split("\r\n").collect();
        assert_eq!(lines[1], "70;Half-Life;да;1,00;1,5;;Избранное");
        assert_eq!(lines[2], "10;\"Игра; с \"\"кавычками\"\"\";;;;да;");
    }
}
