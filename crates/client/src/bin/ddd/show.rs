//! Text from others, as printed. On a terminal, control characters are
//! replaced, so a sender can't inject escape sequences; then, in a message
//! (Markdown) and unless `NO_COLOR` is set, bold, italic and code spans are
//! styled with ANSI escapes in place of their delimiters. Everything else
//! (headings, lists, links, images) is printed as written. Not on a
//! terminal, text is printed as is.

use std::borrow::Cow;
use std::io::IsTerminal;
use std::ops::Range;
use std::sync::LazyLock;

use pulldown_cmark::{Event, Parser, Tag};

/// SGR on and off: each off resets only its own attribute, so spans nest.
const BOLD: (&str, &str) = ("\x1b[1m", "\x1b[22m");
const ITALIC: (&str, &str) = ("\x1b[3m", "\x1b[23m");
const CODE: (&str, &str) = ("\x1b[7m", "\x1b[27m");

static TERMINAL: LazyLock<bool> = LazyLock::new(|| std::io::stdout().is_terminal());
static COLOR: LazyLock<bool> =
    LazyLock::new(|| std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty()));

/// A message (Markdown) as printed.
pub fn message(text: &str) -> Cow<'_, str> {
    match (*TERMINAL, *COLOR) {
        (false, _) => text.into(),
        (true, false) => safe(text),
        (true, true) => styled(&safe(text)).into(),
    }
}

/// `text` with control characters (C0 and C1, except newline and tab, and
/// DEL) replaced by U+FFFD.
pub fn safe(text: &str) -> Cow<'_, str> {
    let bad = |c: char| c.is_control() && c != '\n' && c != '\t';
    if text.contains(bad) {
        text.replace(bad, "\u{fffd}").into()
    } else {
        text.into()
    }
}

/// `md` with its bold, italic and code spans styled.
pub fn styled(md: &str) -> String {
    let mut edits: Vec<(Range<usize>, Cow<str>)> = (Parser::new(md).into_offset_iter())
        .flat_map(|(e, r)| {
            let (n, (on, off)) = match e {
                Event::Start(Tag::Strong) => (2, BOLD),
                Event::Start(Tag::Emphasis) => (1, ITALIC),
                Event::Code(c) => return vec![(r, format!("{}{c}{}", CODE.0, CODE.1).into())],
                _ => return vec![],
            };
            vec![
                (r.start..r.start + n, on.into()),
                (r.end - n..r.end, off.into()),
            ]
        })
        .collect();
    edits.sort_by_key(|(r, _)| r.start);
    let (mut out, mut at) = (String::with_capacity(md.len()), 0);
    for (r, s) in edits {
        out.push_str(&md[at..r.start]);
        out.push_str(&s);
        at = r.end;
    }
    out.push_str(&md[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::{safe, styled};

    #[test]
    fn inline_styles() {
        assert_eq!(
            styled("**b** _i_ `c` ***bi*** __b *i*__"),
            "\x1b[1mb\x1b[22m \x1b[3mi\x1b[23m \x1b[7mc\x1b[27m \
             \x1b[3m\x1b[1mbi\x1b[22m\x1b[23m \x1b[1mb \x1b[3mi\x1b[23m\x1b[22m"
        );
        // The rest is printed as written.
        let rest = "# Title\n- a [link](https://e.org) ![cat](c.png)\n\n2 * 3 * 4, a\\*b";
        assert_eq!(styled(rest), rest);
        assert_eq!(styled("> **q\n> r**"), "> \x1b[1mq\n> r\x1b[22m");
    }

    #[test]
    fn control_characters() {
        assert_eq!(safe("a\tb\nc"), "a\tb\nc");
        let sneaky = "\x1b[2J\x00\r\x7f\u{9b}31m\u{85}é ✓";
        let want = "\u{fffd}[2J\u{fffd}\u{fffd}\u{fffd}\u{fffd}31m\u{fffd}é ✓";
        assert_eq!(safe(sneaky), want);
        // Styling the safe text adds only its own escapes.
        assert_eq!(styled(&safe("*\x1b*")), "\x1b[3m\u{fffd}\x1b[23m");
    }
}
