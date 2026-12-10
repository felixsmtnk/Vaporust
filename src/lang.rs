//! Interface language and the language in which Vaporust asks Steam for texts (descriptions, news,
//! reviews, item names) - they follow each other.
//!
//! Strings are translated in place: `tr!("Готово.", "Done.")` for plain text and
//! `trf!("Скачано {n} из {}", "Downloaded {n} of {}", total)` instead of `format!`.
//! Russian and English sit side by side in the code, the compiler checks both format strings.
//!
//! Other languages are translation files: lang/<code>.tsv in the program (bundled: Ukrainian) or
//! <data>\lang\<code>.tsv added by the user, "English<TAB>translation" per line (lang/template.tsv
//! lists every string, made by lang/extract.pl). A string missing in the file stays English. For
//! trf! the English result is matched against its template to take the values out, and they are put
//! into the translated template ({...} placeholders may change their order).
//!
//! Some pages are intentionally requested in a fixed language (l=english or l=russian): their
//! parsing relies on Steam's own words - their language must not be changed.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

/// One interface language. 0 - Russian, 1 - English, the rest - from translation files.
pub struct Lang {
    pub code: String,
    /// The name in the language itself ("Українська").
    pub name: String,
    /// Steam's language name for texts ("ukrainian").
    pub steam: &'static str,
    table: HashMap<&'static str, &'static str>,
}

static CUR: AtomicUsize = AtomicUsize::new(0);

/// Translations bundled into the program.
const BUNDLED: &[(&str, &str)] = &[
    ("uk", include_str!("../lang/uk.tsv")),
    ("es", include_str!("../lang/es.tsv")),
];

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    out
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// Read a translation file. Only English keys known to the program are kept (the rest are ignored).
pub fn parse_file(code: &str, text: &str) -> Lang {
    let mut name = code.to_string();
    let mut steam = "english";
    let mut table = HashMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(h) = line.strip_prefix("#name=") {
            name = h.trim().to_string();
            continue;
        }
        if let Some(h) = line.strip_prefix("#steam=") {
            let h = h.trim();
            if !h.is_empty() && h.chars().all(|c| c.is_ascii_lowercase()) {
                steam = leak(h.to_string());
            }
            continue;
        }
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let Some((en, tr)) = line.split_once('\t') else { continue };
        let (en, tr) = (unescape(en), unescape(tr));
        if en.is_empty() || tr.trim().is_empty() {
            continue;
        }
        table.insert(leak(en), leak(tr));
    }
    Lang { code: code.to_string(), name, steam, table }
}

/// All languages: Russian, English, bundled translations, then the user's files.
pub fn all() -> &'static [Lang] {
    static ALL: std::sync::OnceLock<Vec<Lang>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let mut v = vec![
            Lang { code: "ru".into(), name: "Русский".into(), steam: "russian", table: HashMap::new() },
            Lang { code: "en".into(), name: "English".into(), steam: "english", table: HashMap::new() },
        ];
        for (code, text) in BUNDLED {
            v.push(parse_file(code, text));
        }
        if let Some(dir) = crate::portable::data_dir().map(|d| d.join("lang")) {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension().and_then(|x| x.to_str()) != Some("tsv") {
                        continue;
                    }
                    let Some(code) = p.file_stem().and_then(|s| s.to_str()).map(|s| s.to_ascii_lowercase()) else { continue };
                    if !code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') || code.len() > 12 {
                        continue;
                    }
                    let Ok(text) = std::fs::read_to_string(&p) else { continue };
                    let l = parse_file(&code, &text);
                    // A user file with a bundled code replaces the bundled one (a newer translation).
                    match v.iter().position(|x| x.code == code) {
                        Some(0) | Some(1) => {}
                        Some(i) => v[i] = l,
                        None => v.push(l),
                    }
                }
            }
        }
        v
    })
}

fn cur() -> &'static Lang {
    let a = all();
    &a[CUR.load(Ordering::Relaxed).min(a.len() - 1)]
}

/// Not the Russian interface: English or a translation (English is the fallback of translations).
pub fn en() -> bool {
    CUR.load(Ordering::Relaxed) != 0
}

pub fn set_en(on: bool) {
    CUR.store(on as usize, Ordering::Relaxed);
}

/// Switch to a language by its code (unknown - English).
pub fn set_code(code: &str) {
    let i = all().iter().position(|l| l.code == code).unwrap_or(1);
    CUR.store(i, Ordering::Relaxed);
}

/// Language of Steam texts (the l= and language parameters).
pub fn steam() -> &'static str {
    cur().steam
}

/// `tr!`: the string in the current language.
pub fn pick(ru: &'static str, en: &'static str) -> &'static str {
    match CUR.load(Ordering::Relaxed) {
        0 => ru,
        1 => en,
        _ => cur().table.get(en).copied().unwrap_or(en),
    }
}

/// Whether the current language is a translation (trf! then goes through `translate`).
pub fn translated() -> bool {
    CUR.load(Ordering::Relaxed) > 1
}

#[derive(Debug, PartialEq)]
enum Piece {
    Lit(String),
    /// A placeholder as written: "{}", "{n}", "{:.1}".
    Ph(String),
}

fn pieces(t: &str) -> Option<Vec<Piece>> {
    let mut out = Vec::new();
    let mut lit = String::new();
    let mut it = t.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '{' if it.peek() == Some(&'{') => {
                it.next();
                lit.push('{');
            }
            '}' if it.peek() == Some(&'}') => {
                it.next();
                lit.push('}');
            }
            '{' => {
                let mut ph = String::from("{");
                loop {
                    let n = it.next()?;
                    ph.push(n);
                    if n == '}' {
                        break;
                    }
                }
                if !lit.is_empty() {
                    out.push(Piece::Lit(std::mem::take(&mut lit)));
                }
                out.push(Piece::Ph(ph));
            }
            _ => lit.push(c),
        }
    }
    if !lit.is_empty() {
        out.push(Piece::Lit(lit));
    }
    Some(out)
}

/// The values of a formatted English string, by its template: [(placeholder, value)].
fn values(tpl: &[Piece], out: &str) -> Option<Vec<(String, String)>> {
    let mut rest = out;
    let mut vals = Vec::new();
    let mut i = 0;
    while i < tpl.len() {
        match &tpl[i] {
            Piece::Lit(l) => rest = rest.strip_prefix(l.as_str())?,
            Piece::Ph(p) => {
                let v = match tpl.get(i + 1) {
                    Some(Piece::Lit(next)) => {
                        let at = rest.find(next.as_str())?;
                        let v = &rest[..at];
                        rest = &rest[at..];
                        v
                    }
                    // Two placeholders in a row cannot be told apart.
                    Some(Piece::Ph(_)) => return None,
                    None => std::mem::take(&mut rest),
                };
                vals.push((p.clone(), v.to_string()));
            }
        }
        i += 1;
    }
    rest.is_empty().then_some(vals)
}

/// `trf!` in a translation: the English result put into the translated template. Anything that does
/// not fit (no translation, other placeholders) stays English.
pub fn translate(en_tpl: &'static str, en_out: String) -> String {
    let Some(tr) = cur().table.get(en_tpl) else { return en_out };
    match fill(en_tpl, tr, &en_out) {
        Some(s) => s,
        None => en_out,
    }
}

fn fill(en_tpl: &str, tr_tpl: &str, en_out: &str) -> Option<String> {
    let src = pieces(en_tpl)?;
    let mut vals = values(&src, en_out)?;
    let dst = pieces(tr_tpl)?;
    let mut out = String::new();
    for p in dst {
        match p {
            Piece::Lit(l) => out.push_str(&l),
            Piece::Ph(ph) => {
                let i = vals.iter().position(|(k, _)| *k == ph)?;
                out.push_str(&vals.remove(i).1);
            }
        }
    }
    vals.is_empty().then_some(out)
}

/// Whether a translated template uses exactly the placeholders of the English one (for the checks).
#[cfg(test)]
pub fn same_placeholders(en_tpl: &str, tr_tpl: &str) -> bool {
    let ph = |t: &str| -> Option<Vec<String>> {
        let mut v: Vec<String> = pieces(t)?.into_iter().filter_map(|p| if let Piece::Ph(s) = p { Some(s) } else { None }).collect();
        v.sort();
        Some(v)
    };
    matches!((ph(en_tpl), ph(tr_tpl)), (Some(a), Some(b)) if a == b)
}

/// Language from the setting: a code, or "" (as in Windows).
pub fn resolve(setting: &str) -> String {
    // VAPORUST_LANG=<code> overrides the setting (screenshots for the README in several languages).
    if let Ok(f) = std::env::var("VAPORUST_LANG") {
        if all().iter().any(|l| l.code == f) {
            return f;
        }
    }
    if !setting.is_empty() && all().iter().any(|l| l.code == setting) {
        return setting.to_string();
    }
    windows_lang().to_string()
}

/// The language of the Windows interface: Ukrainian -> "uk" (if there is a translation), Russian,
/// Belarusian, Kazakh -> "ru" (such users usually read Russian), Spanish -> "es", everyone else -> "en".
pub fn windows_lang() -> &'static str {
    match windows_primary() {
        0x22 if all().iter().any(|l| l.code == "uk") => "uk",
        0x0a if all().iter().any(|l| l.code == "es") => "es",
        0x19 | 0x22 | 0x23 | 0x3f => "ru",
        _ => "en",
    }
}

fn windows_primary() -> u16 {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        // Primary language id: lower 10 bits. 0x19 Russian, 0x22 Ukrainian, 0x23 Belarusian, 0x3F Kazakh, 0x0A Spanish.
        unsafe { GetUserDefaultUILanguage() & 0x3ff }
    }
    #[cfg(not(windows))]
    {
        0x19
    }
}

/// Plain text in two languages: `tr!("Готово.", "Done.")`.
macro_rules! tr {
    ($ru:literal, $en:literal) => {
        $crate::lang::pick($ru, $en)
    };
}

/// `format!` in two languages: `trf!("Скачано {}", "Downloaded {}", n)`.
macro_rules! trf {
    ($ru:literal, $en:literal $($rest:tt)*) => {
        if !$crate::lang::en() {
            format!($ru $($rest)*)
        } else if $crate::lang::translated() {
            $crate::lang::translate($en, format!($en $($rest)*))
        } else {
            format!($en $($rest)*)
        }
    };
}

#[cfg(test)]
mod tests {
    #[test]
    fn macros_follow_language() {
        // Only the default (Russian) branch: other tests run in parallel and expect Russian texts.
        assert_eq!(tr!("Готово.", "Done."), "Готово.");
        assert_eq!(trf!("{:.1} МБ", "{:.1} MB", 1.25f64), "1.2 МБ");
    }

    #[test]
    fn templates() {
        assert_eq!(super::fill("Downloaded {n} of {}", "Завантажено {n} з {}", "Downloaded 5 of 10").as_deref(), Some("Завантажено 5 з 10"));
        // Order changes by the placeholder names; repeated "{}" keep their order.
        assert_eq!(super::fill("{a} has {b}", "{b} у {a}", "Bob has 3").as_deref(), Some("3 у Bob"));
        assert_eq!(super::fill("{} and {}", "{} і {}", "x and y").as_deref(), Some("x і y"));
        // Braces escaped, values with the separator inside, and mismatches.
        assert_eq!(super::fill("{{x}} {}", "{{x}} - {}", "{x} 7").as_deref(), Some("{x} - 7"));
        assert_eq!(super::fill("Hi {}", "Привіт {} {}", "Hi Bob"), None);
        assert_eq!(super::fill("Hi {}!", "Привіт {}!", "Hello Bob!"), None);
        assert!(super::same_placeholders("{n} of {}", "{} з {n}"));
        assert!(!super::same_placeholders("{n} of {}", "{} з"));
    }

    #[test]
    fn file_format() {
        let l = super::parse_file("xx", "#name=Test\n#steam=german\n# comment\nDone.\tFertig.\nA\\nB\tC\\tD\nEmpty\t\n");
        assert_eq!((l.name.as_str(), l.steam), ("Test", "german"));
        assert_eq!(l.table.get("Done."), Some(&"Fertig."));
        assert_eq!(l.table.get("A\nB"), Some(&"C\tD"));
        assert!(!l.table.contains_key("Empty"));
    }

    /// Bundled translations: every placeholder set matches the English template, and every key is a
    /// string the program has (lang/template.tsv, made by lang/extract.pl).
    #[test]
    fn bundled_translations_fit() {
        let template = include_str!("../lang/template.tsv");
        let known: std::collections::HashSet<String> =
            template.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split_once('\t')).map(|(en, _)| super::unescape(en)).collect();
        for (code, text) in super::BUNDLED {
            let l = super::parse_file(code, text);
            for (en, tr) in &l.table {
                assert!(super::same_placeholders(en, tr), "{code}: placeholders differ: {en:?} -> {tr:?}");
                assert!(known.contains(*en), "{code}: unknown string {en:?}");
            }
        }
    }
}
