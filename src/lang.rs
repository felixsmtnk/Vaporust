//! Interface language and the language in which Vaporust asks Steam for texts (descriptions, news,
//! reviews, item names) - they follow each other.
//!
//! Strings are translated in place: `tr!("Готово.", "Done.")` for plain text and
//! `trf!("Скачано {n} из {}", "Downloaded {n} of {}", total)` instead of `format!`.
//! Russian and English sit side by side in the code, the compiler checks both format strings.
//!
//! Other languages are translation files: lang/<code>.tsv in the program (bundled: Ukrainian, Spanish)
//! or <data>\lang\<code>.tsv added by the user, "English<TAB>translation" per line (lang/template.tsv
//! lists every string, made by lang/extract.pl). A string missing in the file stays English. For
//! trf! the values are taken from the formatting itself (each one is written separately) and put into
//! the translated template ({...} placeholders may change their order).
//!
//! Some pages are intentionally requested in a fixed language (l=english or l=russian): their
//! parsing relies on Steam's own words - their language must not be changed.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

/// One interface language. 0 - Russian, 1 - English, the rest - from translation files.
pub struct Lang {
    pub code: String,
    /// The name in the language itself ("Українська").
    pub name: String,
    /// Steam's language name for texts ("ukrainian").
    pub steam: &'static str,
    /// The translation file; its strings are read when the language is first used.
    text: &'static str,
    table: OnceLock<HashMap<&'static str, &'static str>>,
}

impl Lang {
    fn table(&self) -> &HashMap<&'static str, &'static str> {
        self.table.get_or_init(|| {
            let mut table = HashMap::new();
            for line in self.text.lines().filter(|l| !l.starts_with('#')) {
                let Some((en, tr)) = line.split_once('\t') else { continue };
                if !en.is_empty() && !tr.trim().is_empty() {
                    table.insert(unescape(en), unescape(tr));
                }
            }
            table
        })
    }
}

static CUR: AtomicUsize = AtomicUsize::new(0);

/// Translations bundled into the program.
const BUNDLED: &[(&str, &str)] = &[
    ("uk", include_str!("../lang/uk.tsv")),
    ("es", include_str!("../lang/es.tsv")),
];

/// "\n", "\t" and the like in a file cell. Most cells have none and are used as they are.
fn unescape(s: &'static str) -> &'static str {
    if !s.contains('\\') {
        return s;
    }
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
    leak(out)
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// A translation file: its header lines now, the strings later (Lang::table).
pub fn parse_file(code: &str, text: &'static str) -> Lang {
    let mut name = code.to_string();
    let mut steam = "english";
    for line in text.trim_start_matches('\u{feff}').lines().take_while(|l| l.starts_with('#')) {
        if let Some(h) = line.strip_prefix("#name=") {
            name = h.trim().to_string();
        }
        if let Some(h) = line.strip_prefix("#steam=") {
            let h = h.trim();
            if !h.is_empty() && h.chars().all(|c| c.is_ascii_lowercase()) {
                steam = h;
            }
        }
    }
    Lang { code: code.to_string(), name, steam, text, table: OnceLock::new() }
}

/// All languages: Russian, English, bundled translations, then the user's files.
pub fn all() -> &'static [Lang] {
    static ALL: OnceLock<Vec<Lang>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut v = vec![parse_file("ru", "#name=Русский\n#steam=russian"), parse_file("en", "#name=English\n#steam=english")];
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
                    let l = parse_file(&code, leak(text));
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

/// Code of the current language: "ru", "en", "uk", "es" or a user's file.
pub fn code() -> &'static str {
    &cur().code
}

/// Language part of Steam site addresses (help.steampowered.com/<code>/, store tags).
/// How the interface language begins in Steam's lists of game languages (small letters).
pub fn site_language_name() -> &'static str {
    match steam() {
        "russian" => "рус",
        "ukrainian" => "укр",
        "spanish" => "espa",
        "german" => "deut",
        "french" => "fran",
        "polish" => "pol",
        _ => "engl",
    }
}

pub fn site() -> &'static str {
    match steam() {
        "russian" => "ru",
        "ukrainian" => "uk",
        "spanish" => "es",
        "german" => "de",
        "french" => "fr",
        "italian" => "it",
        "polish" => "pl",
        "turkish" => "tr",
        "czech" => "cs",
        "brazilian" => "pt-br",
        "portuguese" => "pt",
        _ => "en",
    }
}

/// Steam's number of the language (ELanguage), for Web API methods.
pub fn steam_number() -> u32 {
    const NAMES: [&str; 29] = [
        "english", "german", "french", "italian", "koreana", "spanish", "schinese", "tchinese", "russian", "thai", "japanese", "portuguese", "polish", "danish", "dutch",
        "finnish", "norwegian", "swedish", "hungarian", "czech", "romanian", "turkish", "brazilian", "bulgarian", "greek", "arabic", "ukrainian", "latam", "vietnamese",
    ];
    NAMES.iter().position(|n| *n == steam()).unwrap_or(0) as u32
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
        _ => cur().table().get(en).copied().unwrap_or(en),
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

/// Formatted text together with the separate writes it came in: formatting writes each literal part
/// of the template and each value on its own, so a value may contain any text (" - ", " (").
#[derive(Default)]
struct Parts {
    text: String,
    ends: Vec<usize>,
}

impl std::fmt::Write for Parts {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.text.push_str(s);
        self.ends.push(self.text.len());
        Ok(())
    }
}

/// The values of a formatted English string, by its template: [(placeholder, value)].
fn values(tpl: &[Piece], out: &Parts) -> Option<Vec<(String, String)>> {
    let start = |i: usize| if i == 0 { 0 } else { out.ends[i - 1] };
    let n = out.ends.len();
    let mut vals = Vec::new();
    // Placeholders waiting for their values, and the first write that belongs to them.
    let mut wait: Vec<&String> = Vec::new();
    let mut from = 0;
    let mut take = |wait: &mut Vec<&String>, from: usize, to: usize| -> Option<()> {
        match wait.as_slice() {
            [] => return (from == to).then_some(()),
            [one] => vals.push(((*one).clone(), out.text[start(from)..start(to)].to_string())),
            // Several placeholders in a row: clear only when each was written in one go.
            many if many.len() == to - from => vals.extend(many.iter().zip(from..to).map(|(p, i)| ((*p).clone(), out.text[start(i)..out.ends[i]].to_string()))),
            _ => return None,
        }
        wait.clear();
        Some(())
    };
    for p in tpl {
        match p {
            Piece::Ph(p) => wait.push(p),
            Piece::Lit(l) => {
                let at = (from..n).find(|&i| out.text[start(i)..out.ends[i]] == **l)?;
                take(&mut wait, from, at)?;
                from = at + 1;
            }
        }
    }
    take(&mut wait, from, n)?;
    Some(vals)
}

/// `trf!` in a translation: the values put into the translated template. Anything that does not fit
/// (no translation, other placeholders) stays English.
pub fn translate(en_tpl: &'static str, args: std::fmt::Arguments) -> String {
    let mut out = Parts::default();
    let _ = std::fmt::Write::write_fmt(&mut out, args);
    match cur().table().get(en_tpl).and_then(|tr| fill(en_tpl, tr, &out)) {
        Some(s) => s,
        None => out.text,
    }
}

fn fill(en_tpl: &str, tr_tpl: &str, en_out: &Parts) -> Option<String> {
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

/// Language from the setting: a code, or "" (as in Windows). Asked every frame.
pub fn resolve(setting: &str) -> &'static str {
    // VAPORUST_LANG=<code> overrides the setting (screenshots for the README in several languages).
    static FORCED: OnceLock<Option<String>> = OnceLock::new();
    static WINDOWS: OnceLock<&'static str> = OnceLock::new();
    let known = |code: &str| all().iter().find(|l| l.code == code).map(|l| l.code.as_str());
    let forced = FORCED.get_or_init(|| std::env::var("VAPORUST_LANG").ok());
    forced.as_deref().and_then(known).or_else(|| known(setting)).unwrap_or_else(|| WINDOWS.get_or_init(windows_lang))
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
        // SAFETY: takes nothing, only reads a setting of Windows.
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
            $crate::lang::translate($en, format_args!($en $($rest)*))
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

    /// Format with the first template as trf! does and put the values into the second one.
    macro_rules! filled {
        ($en:literal, $tr:literal $($rest:tt)*) => {{
            let mut p = super::Parts::default();
            std::fmt::Write::write_fmt(&mut p, format_args!($en $($rest)*)).unwrap();
            super::fill($en, $tr, &p)
        }};
    }

    #[test]
    fn templates() {
        // Values go through variables: a literal argument would become a part of the template.
        let (n, bob, x, y) = (5, "Bob".to_string(), "x".to_string(), "y".to_string());
        assert_eq!(filled!("Downloaded {n} of {}", "Завантажено {n} з {}", n * 2).as_deref(), Some("Завантажено 5 з 10"));
        // Order changes by the placeholder names; repeated "{}" keep their order.
        assert_eq!(filled!("{bob} has {n}", "{n} у {bob}").as_deref(), Some("5 у Bob"));
        assert_eq!(filled!("{} and {}", "{} і {}", x, y).as_deref(), Some("x і y"));
        assert_eq!(filled!("{{x}} {}", "{{x}} - {}", n).as_deref(), Some("{x} - 5"));
        assert_eq!(filled!("Hi {}", "Привіт {} {}", bob), None);
        // The separator inside a value does not confuse it.
        let game = "S.T.A.L.K.E.R. - Clear Sky (2008)".to_string();
        assert_eq!(filled!("{game} - Properties", "Властивості - {game}").as_deref(), Some("Властивості - S.T.A.L.K.E.R. - Clear Sky (2008)"));
        assert_eq!(filled!("{} ({})", "({1}) {0}", game, n), None);
        assert_eq!(filled!("{} ({n})", "{n}: {}", game).as_deref(), Some("5: S.T.A.L.K.E.R. - Clear Sky (2008)"));
        // Placeholders side by side, an empty value among them, numbers with a precision.
        let empty = String::new();
        assert_eq!(filled!("Guard: {}{}.", "Захист: {}{}!", bob, empty).as_deref(), Some("Захист: Bob!"));
        assert_eq!(filled!("in {x}{y}: {:.1}", "у {:.1}: {x}{y}", 2.25f64).as_deref(), Some("у 2.2: xy"));
        // An error text that is itself formatted from parts.
        let e = std::io::Error::new(std::io::ErrorKind::Other, "a: b");
        assert_eq!(filled!("Not read {}: {e}", "Не прочитано {}: {e}", game).as_deref(), Some("Не прочитано S.T.A.L.K.E.R. - Clear Sky (2008): a: b"));
        assert!(super::same_placeholders("{n} of {}", "{} з {n}"));
        assert!(!super::same_placeholders("{n} of {}", "{} з"));
    }

    #[test]
    fn file_format() {
        let l = super::parse_file("xx", "#name=Test\n#steam=german\n# comment\nDone.\tFertig.\nA\\nB\tC\\tD\nEmpty\t\n");
        assert_eq!((l.name.as_str(), l.steam), ("Test", "german"));
        assert_eq!(l.table().get("Done."), Some(&"Fertig."));
        assert_eq!(l.table().get("A\nB"), Some(&"C\tD"));
        assert!(!l.table().contains_key("Empty"));
    }

    /// Bundled translations: every placeholder set matches the English template, and every key is a
    /// string the program has (lang/template.tsv, made by lang/extract.pl).
    #[test]
    fn bundled_translations_fit() {
        let template = include_str!("../lang/template.tsv");
        let known: std::collections::HashSet<&str> =
            template.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split_once('\t')).map(|(en, _)| super::unescape(en)).collect();
        for (code, text) in super::BUNDLED {
            let l = super::parse_file(code, text);
            assert!(l.table().len() > 2000, "{code}: {} strings", l.table().len());
            for (en, tr) in l.table() {
                assert!(super::same_placeholders(en, tr), "{code}: placeholders differ: {en:?} -> {tr:?}");
                assert!(known.contains(*en), "{code}: unknown string {en:?}");
            }
        }
    }
}
