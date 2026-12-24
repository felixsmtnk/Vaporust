//! Steam's trees of keys and values as they come from its servers, in the text or the binary form.

use super::vdf_text::{Tok, vdf_tokens};
use anyhow::{Context, Result, anyhow, bail};
use steam_vdf_parser::Vdf;
pub use steam_vdf_parser::{Obj, Value};

/// Real trees are about ten deep. The parser goes into each level by a call of itself, so without a
/// limit a damaged answer could use up the stack and end the program.
const DEEPEST: usize = 64;

pub fn parse(data: &[u8]) -> Result<Vdf<'static>> {
    if matches!(data.first(), Some(b'"' | b'{')) {
        let text = String::from_utf8_lossy(data);
        // Not the words of the error: the parser cuts the text at byte 50 for them and panics in the middle of a letter.
        if !text_is_sound(&text) {
            bail!("a damaged answer from Steam");
        }
        return steam_vdf_parser::parse_text(&text).map(Vdf::into_owned).map_err(|_| anyhow!("a damaged answer from Steam"));
    }
    // The number of the package may stand before the binary form.
    [data.get(..), data.get(4..)]
        .into_iter()
        .flatten()
        .filter(|rest| rest.first() == Some(&0) && binary_is_sound(rest))
        .find_map(|rest| steam_vdf_parser::parse_binary(rest).ok())
        .map(Vdf::into_owned)
        .context("a damaged answer from Steam")
}

fn text_is_sound(text: &str) -> bool {
    let mut depth = 0;
    for token in vdf_tokens(text) {
        match token {
            Tok::Open(_) => depth += 1,
            Tok::Close(_) if depth == 0 => return false,
            Tok::Close(_) => depth -= 1,
            Tok::Str(..) => {}
        }
        if depth > DEEPEST {
            return false;
        }
    }
    depth == 0
}

/// Walk through the whole tree without going into itself: every value has its end, every level is
/// closed, there are not too many of them.
fn binary_is_sound(data: &[u8]) -> bool {
    fn skip_text(data: &[u8], width: usize) -> Option<&[u8]> {
        let end = data.chunks_exact(width).position(|c| c.iter().all(|&b| b == 0))?;
        data.get((end + 1) * width..)
    }
    let mut rest = data;
    let mut depth = 0;
    while let [kind, after @ ..] = rest {
        if *kind == 8 {
            if depth == 0 {
                return true;
            }
            depth -= 1;
            rest = after;
            continue;
        }
        let Some(value) = skip_text(after, 1) else { return false };
        let next = match kind {
            0 => {
                depth += 1;
                Some(value)
            }
            1 => skip_text(value, 1),
            5 => skip_text(value, 2),
            2 | 3 | 4 | 6 => value.get(4..),
            7 => value.get(8..),
            _ => None,
        };
        match next {
            Some(next) if depth <= DEEPEST => rest = next,
            _ => return false,
        }
    }
    depth == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const TREE: &[u8] = b"\x00app\0\x01name\0Game\0\x02id\0\x05\0\0\0\x07size\0\x01\0\0\0\0\0\0\0\x00sub\0\x08\x08\x08";

    #[test]
    fn both_forms_are_read() {
        let mut data = vec![9, 1, 0, 0];
        data.extend_from_slice(TREE);
        for data in [TREE, &data, br#""app" { "name" "Game" }"#] {
            let tree = parse(data).unwrap();
            let name = tree.value().get_str(&["app", "name"]).or_else(|| tree.value().get_str(&["name"]));
            assert_eq!(name, Some("Game"));
        }
    }

    #[test]
    fn a_cut_answer_is_an_error() {
        for end in 0..TREE.len() - 1 {
            assert!(parse(&TREE[..end]).is_err(), "{end}");
        }
        assert!(parse(br#""app" { "name" "Game" "#).is_err() && parse(br#""app" { } }"#).is_err());
    }

    #[test]
    fn an_error_near_a_long_letter() {
        for n in 0..60 {
            let _ = parse(format!("\"a\" {{ {}\u{130}\u{44f}\u{1f600} = }}", "x".repeat(n)).as_bytes());
        }
    }

    #[test]
    fn too_deep_a_tree_does_not_end_the_program() {
        let mut data = b"\x00a\0".repeat(200_000);
        data.extend(vec![8; 200_001]);
        assert!(parse(&data).is_err());
        let text = format!("{}{}", r#""a" { "#.repeat(200_000), "}".repeat(200_000));
        assert!(parse(text.as_bytes()).is_err());
    }
}
