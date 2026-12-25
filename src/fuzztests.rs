//! Pages of Steam and its files spoiled at random: whatever comes, a parser answers something and never
//! brings the program down or hangs. The same start gives the same spoiling, so a failure repeats.

/// Parsers of answers that are already JSON: the fields may be of any kind.
fn answers(t: &str) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(t) else { return };
    let _ = crate::storecal::parse(&v);
    let _ = crate::storecharts::parse(&v, crate::storecharts::Kind::Top);
    let _ = crate::storesales::parse_cards(&v);
    let _ = crate::storesales::parse_sale(&v);
    let _ = (crate::family::parse_group(&v), crate::family::parse_games(&v), crate::family::parse_plays(&v));
    let _ = (crate::family::parse_history(&v), crate::family::parse_purchases(&v));
}

/// Every parser that reads text from outside, by name.
type Parser = (&'static str, fn(&str));

macro_rules! parsers {
    ($($p:path $(, $arg:expr)*;)*) => { &[$((stringify!($p), |t| { let _ = $p(t $(, $arg)*); })),*] };
}

const PARSERS: &[Parser] = parsers! {
    crate::actions::parse_curators, 70;
    crate::badges::parse_badges_page;
    crate::badges::parse_game_cards;
    crate::chatfmt::parse;
    crate::chatfmt::preview;
    crate::chatfmt::copy_text;
    crate::chatfmt::host_of;
    crate::comments::parse_comments;
    crate::community::parse_topics;
    crate::community::parse_topic, "u";
    crate::coplay::parse;
    crate::economy::parse_cheapest_listing, 570, "x", "x";
    crate::economy::parse_boosters;
    crate::economy::parse_gifts;
    crate::economy::parse_trade_url;
    crate::feed::parse;
    crate::forum::parse_home;
    crate::forum::parse_forum;
    crate::friendinvite::parse_invite_link;
    crate::friendinvite::parse_search;
    crate::groupadmin::parse_form, "edit";
    crate::groupadmin::parse_people;
    crate::groupadmin::parse_history;
    crate::groupadmin::parse_feed;
    crate::grouppage::parse;
    crate::grouppage::parse_members;
    crate::guides::parse_list;
    crate::guides::parse_guide, 1;
    crate::helpdocs::parse, "";
    crate::hub::parse_cards;
    crate::hub::parse_shortcuts;
    crate::installask::parse_eula;
    crate::invent::parse_app_contexts;
    crate::invhist::parse;
    crate::keys::parse;
    crate::keys::parse_wallet;
    crate::looks::parse_mini;
    crate::person::parse_reviews;
    crate::person::parse_friends;
    crate::person::parse_groups;
    crate::person::parse_awards;
    crate::person::parse_works, crate::person::Tab::Guides;
    crate::profileedit::parse;
    crate::profile_extra::parse_group_ids;
    crate::profile_extra::parse_groups;
    crate::profile_extra::parse_progress;
    crate::profile_extra::parse_showcases;
    crate::profile_extra::parse_counts;
    crate::profile_extra::parse_page;
    crate::refund::parse;
    crate::reviewpage::parse, 70;
    crate::richtext::parse;
    crate::route::parse_shared;
    crate::showcases::parse;
    crate::social::parse_friend_input;
    crate::steamprefs::parse_store;
    crate::store::parse_review_page;
    crate::store::parse_reviews;
    crate::store::parse_en_date;
    crate::store::description_blocks;
    crate::store::plain_text;
    crate::storeextra::parse_time;
    crate::storeextra::parse_top;
    crate::storeextra::parse_curator, 1;
    crate::storeextra::parse_picks;
    crate::storepage::parse;
    crate::storesales::parse_list;
    crate::storesearch::parse_filters;
    answers;
    crate::support::parse_tickets;
    crate::support::parse_messages;
    crate::support::parse_page;
    crate::support::parse_article;
    crate::trade::parse_history;
    crate::trade::parse_spread;
    crate::trade::parse_spread_page;
    crate::tradeui::parse_money;
    crate::wallet::parse;
    crate::webtext::parse;
};

/// Random numbers that are the same every time.
struct Dice(u64);

impl Dice {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below.max(1) as u64) as usize
    }
}

/// One to six spoiled places: cut out, repeated, replaced by something unexpected, or the end is gone.
fn spoil(text: &[char], d: &mut Dice) -> String {
    let mut t = text.to_vec();
    for _ in 0..=d.next(6) {
        if t.is_empty() {
            break;
        }
        let at = d.next(t.len());
        let most = if d.next(4) == 0 { 2000 } else { 12 };
        let end = (at + d.next(most)).min(t.len());
        match d.next(6) {
            0 => drop(t.drain(at..end)),
            1 => {
                let piece = t[at..end].to_vec();
                t.splice(at..at, piece);
            }
            2 => {
                let odd = ["\u{430}\u{44f}", "\u{1f600}", "\"", "'", "<", ">", "</", "=\"", "\\", "\0", "&#x110000;", "&", "99999999999999999999999", "-1", "\u{130}", "\u{202e}", "[", "]", "{", "}"];
                t.splice(at..end, odd[d.next(odd.len())].chars());
            }
            3 => t.truncate(at),
            4 => {
                let other = d.next(t.len());
                t.swap(at, other);
            }
            // A letter that is longer or shorter in lower case.
            _ => t[at] = ['\u{130}', '\u{1e9e}', '\u{212a}'][d.next(3)],
        }
    }
    t.into_iter().collect()
}

/// Runs every parser over spoiled pieces of the text; the failures by name.
fn hammer(name: &str, text: &str, rounds: usize, out: &mut std::collections::BTreeSet<String>) {
    let chars: Vec<char> = text.chars().collect();
    let mut d = Dice(0x9e37_79b9_7f4a_7c15 ^ (chars.len() as u64) << 7);
    for _ in 0..rounds {
        // A piece of the page: the whole one would take most of the time to copy.
        let len = 1 + d.next(40_000);
        let from = d.next(chars.len().saturating_sub(len / 2));
        let piece = spoil(&chars[from..(from + len).min(chars.len())], &mut d);
        for (parser, run) in PARSERS {
            let started = std::time::Instant::now();
            let failed = std::panic::catch_unwind(|| run(&piece)).err().map(|e| {
                let said = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                said.chars().take(160).collect::<String>()
            });
            if let Some(f) = failed {
                out.insert(format!("{parser} on {name}: {f}"));
            }
            if started.elapsed().as_millis() > 1500 {
                out.insert(format!("{parser} on {name}: {} ms for {} letters", started.elapsed().as_millis(), piece.len()));
            }
        }
    }
}

fn run(dir: &std::path::Path, rounds: usize) {
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|f| f.path()).filter(|p| p.is_file()).collect();
    files.sort();
    let list = std::sync::Mutex::new(files);
    let all = std::sync::Mutex::new(std::collections::BTreeSet::new());
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| loop {
                let Some(p) = list.lock().unwrap().pop() else { break };
                let text = String::from_utf8_lossy(&std::fs::read(&p).unwrap()).into_owned();
                let mut mine = std::collections::BTreeSet::new();
                hammer(&p.file_name().unwrap().to_string_lossy(), &text, rounds, &mut mine);
                all.lock().unwrap().extend(mine);
            });
        }
    });
    let bad: std::collections::BTreeSet<String> = all.into_inner().unwrap();
    assert!(bad.is_empty(), "{} failures:\n{}", bad.len(), bad.into_iter().collect::<Vec<_>>().join("\n"));
}

#[test]
fn spoiled_pages() {
    run(&crate::fixtures::capture::dir(), 25);
}

/// The same with pages saved by probe_live (VAPORUST_DUMP) and more rounds (VAPORUST_ROUNDS).
#[test]
#[ignore]
fn spoiled_pages_live() {
    let Ok(dir) = std::env::var("VAPORUST_DUMP") else { return };
    run(dir.as_ref(), std::env::var("VAPORUST_ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(100));
}

/// Files of Steam that anything on the computer may have changed.
#[test]
fn spoiled_steam_files() {
    let acf = "\"AppState\"\n{\n\t\"appid\"\t\t\"70\"\n\t\"name\"\t\t\"Half-Life\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"Half-Life\"\n\t\"BytesToDownload\"\t\t\"123\"\n\t\"InstalledDepots\"\n\t{\n\t\t\"1\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"99\"\n\t\t\t\"size\"\t\t\"5\"\n\t\t}\n\t}\n\t\"UserConfig\"\n\t{\n\t\t\"language\"\t\t\"english\"\n\t}\n}\n";
    let chars: Vec<char> = acf.chars().collect();
    let mut binary = crate::shortcuts::write(&[("shortcuts".into(), crate::shortcuts::Node::Map(vec![("0".into(), crate::shortcuts::Node::Map(vec![("AppName".into(), crate::shortcuts::Node::Str("osu".into()))]))]))]);
    let good = binary.clone();
    let mut d = Dice(77);
    for _ in 0..4000 {
        let t = spoil(&chars, &mut d);
        let _ = steam::core::acf::parse_app_manifest(&t);
        let _ = steam::core::acf::installed_depots(&t);
        let _ = steam::core::kv::parse(t.as_bytes());
        binary.clone_from(&good);
        for _ in 0..=d.next(4) {
            let at = d.next(binary.len());
            binary[at] = d.next(256) as u8;
        }
        binary.truncate(d.next(binary.len() + 1));
        let _ = crate::shortcuts::parse(&binary);
        let _ = steam::core::kv::parse(&binary);
    }
}
