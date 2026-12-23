//! Splitting Steam's text files (VDF) into pieces that remember their place, so that a change can
//! replace one piece and leave every other byte alone.

/// A piece of the text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Tok<'a> {
    /// A quoted string, still escaped: where its first quote is, and what is inside.
    Str(usize, &'a str),
    Open(usize),
    Close(usize),
}

pub(crate) fn vdf_tokens(raw: &str) -> Vec<Tok<'_>> {
    let bytes = raw.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let start = i;
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
                out.push(Tok::Str(start, raw.get(start + 1..i.min(bytes.len())).unwrap_or("")));
            }
            b'{' => out.push(Tok::Open(i)),
            b'}' => out.push(Tok::Close(i)),
            // A comment reaches the end of the line; braces and quotes in it mean nothing.
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i + 1 < bytes.len() && bytes[i + 1] != b'\n' {
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// The text of a quoted string: `D:\\Games` is `D:\Games`.
pub(crate) fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(c @ ('\\' | '"')) => out.push(c),
            // Not an escape: old files have single slashes.
            Some(c) => out.extend(['\\', c]),
            None => out.push('\\'),
        }
    }
    out
}

/// The opposite of [`unescape`].
pub(crate) fn escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\t', "\\t")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_with_places() {
        let raw = "\"a\" { \"b\\\"c\" \"d\" } // \"x\" {\n\"e\"";
        assert_eq!(
            vdf_tokens(raw),
            [Tok::Str(0, "a"), Tok::Open(4), Tok::Str(6, "b\\\"c"), Tok::Str(13, "d"), Tok::Close(17), Tok::Str(28, "e")]
        );
        // Broken input must not panic.
        for raw in ["\"", "\"\\", "\"abc", "\"я\\", "/", "//"] {
            vdf_tokens(raw);
        }
    }

    #[test]
    fn escaping_there_and_back() {
        for text in ["D:\\Games\\\"x\"", "a\nb\tc", "", "\\"] {
            assert_eq!(unescape(&escape(text)), text);
        }
        assert_eq!(unescape("c:\\games"), "c:\\games");
    }
}
