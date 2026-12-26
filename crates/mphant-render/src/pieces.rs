/// A part of a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    /// Markdown, as it was.
    Text(String),
    /// Without its delimiters.
    Math { latex: String, display: bool },
}

/// A formula in a line is short. More is a stray dollar sign.
const MAX_INLINE: usize = 2 << 10;
const MAX_DISPLAY: usize = 16 << 10;

/// Splits Markdown where formulas stand: `$…$`, `$$…$$`, `\(…\)`, `\[…\]`
/// and fences of `math`. What is not closed yet, as while a message arrives,
/// stays text.
pub fn pieces(markdown: &str) -> Vec<Piece> {
    let mut found = Pieces {
        source: markdown,
        out: Vec::new(),
        from: 0,
    };
    let bytes = markdown.as_bytes();
    let mut lines = Lines::default();
    let mut at = 0;
    while at < bytes.len() {
        if at == 0 || bytes[at - 1] == b'\n' {
            let line = line(markdown, at);
            if let Some(fence) = Fence::opening(line) {
                let (body, end) = fence.body(markdown, at + line.len());
                if let Some(body) = body
                    && fence.info.eq_ignore_ascii_case("math")
                {
                    let start = at + if fence.plain { 0 } else { fence.column };
                    let latex = strip(&markdown[body], line);
                    found.math(start, latex, true, end);
                }
                lines = Lines::default();
                at = end;
                continue;
            }
            if lines.code(line) {
                at += line.len() + 1;
                continue;
            }
        }
        at += match bytes[at] {
            b'\n' => 1,
            b'`' => code_span(&markdown[at..]),
            b'$' => match dollars(markdown, at) {
                Some((latex, display, length)) => {
                    found.math(at, latex, display, at + length);
                    length
                }
                None => bytes[at..].iter().take_while(|byte| **byte == b'$').count(),
            },
            b'\\' => match brackets(markdown, at) {
                Some((latex, display, length)) => {
                    found.math(at, latex, display, at + length);
                    length
                }
                // What follows is no delimiter. It may be the first byte of a
                // longer character, whose others are none either.
                None => match bytes.get(at + 1) {
                    Some(b'\n') | None => 1,
                    Some(_) => 2,
                },
            },
            _ => {
                // On to what may start something.
                let next = bytes[at + 1..]
                    .iter()
                    .position(|byte| matches!(byte, b'`' | b'$' | b'\\' | b'\n'));
                match next {
                    // The next line starts after its newline.
                    Some(step) if bytes[at + 1 + step] == b'\n' => step + 2,
                    Some(step) => step + 1,
                    None => bytes.len() - at,
                }
            }
        };
    }
    found.text(markdown.len());
    found.out
}

struct Pieces<'a> {
    source: &'a str,
    out: Vec<Piece>,
    /// Where the text not handed out yet starts.
    from: usize,
}

impl Pieces<'_> {
    fn text(&mut self, end: usize) {
        if self.from < end {
            self.out
                .push(Piece::Text(self.source[self.from..end].to_owned()));
        }
    }

    fn math(&mut self, start: usize, latex: String, display: bool, end: usize) {
        self.text(start);
        self.out.push(Piece::Math { latex, display });
        self.from = end;
    }
}

/// The line from `at` on, without its newline.
fn line(text: &str, at: usize) -> &str {
    let rest = &text[at..];
    &rest[..rest.find('\n').unwrap_or(rest.len())]
}

/// Tells lines of indented code from others.
struct Lines {
    after_blank: bool,
    in_list: bool,
}

impl Default for Lines {
    fn default() -> Self {
        Self {
            after_blank: true,
            in_list: false,
        }
    }
}

impl Lines {
    fn code(&mut self, line: &str) -> bool {
        let text = line.trim_start();
        if text.is_empty() {
            self.after_blank = true;
            return false;
        }
        let indent = &line[..line.len() - text.len()];
        let indented = indent.contains('\t') || indent.len() >= 4;
        if marker(text) > 0 && (self.in_list || !indented) {
            self.in_list = true;
        } else if indent.is_empty() && self.after_blank {
            self.in_list = false;
        }
        // In a list the same indent is a paragraph of the item.
        let code = indented && self.after_blank && !self.in_list;
        self.after_blank = code;
        code
    }
}

/// How long the list marker is that `text` starts with, with its space.
fn marker(text: &str) -> usize {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let sign = match text.as_bytes().get(digits) {
        Some(b'-' | b'*' | b'+') if digits == 0 => true,
        Some(b'.' | b')') => (1..=9).contains(&digits),
        _ => false,
    };
    match text.as_bytes().get(digits + 1) {
        Some(b' ' | b'\t') if sign => digits + 2,
        _ => 0,
    }
}

struct Fence<'a> {
    sign: u8,
    length: usize,
    /// Where in the line the fence is.
    column: usize,
    /// Only spaces stand before it.
    plain: bool,
    info: &'a str,
}

impl<'a> Fence<'a> {
    fn opening(line: &'a str) -> Option<Self> {
        let mut rest = line.trim_start();
        let mut plain = true;
        loop {
            let step = if rest.starts_with('>') {
                1
            } else {
                marker(rest)
            };
            if step == 0 {
                break;
            }
            plain = false;
            rest = rest[step..].trim_start();
        }
        let sign = *rest.as_bytes().first()?;
        if !matches!(sign, b'`' | b'~') {
            return None;
        }
        let length = rest.bytes().take_while(|byte| *byte == sign).count();
        let info = rest[length..].trim();
        let fence = length >= 3 && !(sign == b'`' && info.contains('`'));
        fence.then_some(Self {
            sign,
            length,
            column: line.len() - rest.len(),
            plain,
            info,
        })
    }

    /// The lines between this fence, whose line ends at `at`, and the closing
    /// one, and where that ends. Without one everything is inside.
    fn body(&self, text: &str, at: usize) -> (Option<std::ops::Range<usize>>, usize) {
        let start = (at + 1).min(text.len());
        let mut next = start;
        while next < text.len() {
            let line = line(text, next);
            let inner = line.trim_start_matches([' ', '\t', '>']).trim_end();
            if inner.len() >= self.length && inner.bytes().all(|byte| byte == self.sign) {
                return (Some(start..next), next + line.len());
            }
            next += line.len() + 1;
        }
        (None, text.len())
    }
}

/// Lines from inside a quote, without its signs. `first` is the line the
/// formula starts in.
fn strip(latex: &str, first: &str) -> String {
    if !first.trim_start().starts_with('>') || !latex.contains('\n') {
        return latex.trim().to_owned();
    }
    let lines: Vec<&str> = latex
        .split('\n')
        .map(|line| line.trim_start_matches([' ', '>']))
        .collect();
    lines.join("\n").trim().to_owned()
}

/// How long the code span is that `text` starts with, or the backticks when
/// it is none.
fn code_span(text: &str) -> usize {
    let bytes = text.as_bytes();
    let run = |at: usize| bytes[at..].iter().take_while(|byte| **byte == b'`').count();
    let open = run(0);
    let mut at = open;
    while at < bytes.len() {
        match bytes[at] {
            b'`' => {
                let close = run(at);
                at += close;
                if close == open {
                    return at;
                }
            }
            b'\n' if blank_follows(text, at) => break,
            _ => at += 1,
        }
    }
    open
}

/// Whether the paragraph ends at the newline at `at`.
fn blank_follows(text: &str, at: usize) -> bool {
    line(text, at + 1)
        .bytes()
        .all(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'>'))
}

/// The first `close` in `text`, not escaped, before the paragraph ends, code
/// starts or `limit` bytes are over.
fn find(text: &str, close: &str, limit: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len().min(limit) {
        if bytes[at..].starts_with(close.as_bytes()) {
            return Some(at);
        }
        at += match bytes[at] {
            b'\\' => 2,
            b'`' => return None,
            // Blank lines right after `$$` are only untidy.
            b'\n' if blank_follows(text, at) && !text[..at].trim().is_empty() => {
                let rest = text[at..].trim_start();
                return rest.starts_with(close).then(|| text.len() - rest.len());
            }
            _ => 1,
        };
    }
    None
}

/// The word character before `at`. Japanese has no spaces around formulas, so
/// only letters and digits a price or a name could have count.
fn word_before(text: &str, at: usize) -> bool {
    at > 0 && text.as_bytes()[at - 1].is_ascii_alphanumeric()
}

type Found = (String, bool, usize);

/// The formula between the dollar signs at `at`, and how long it all is.
fn dollars(text: &str, at: usize) -> Option<Found> {
    if word_before(text, at) {
        return None;
    }
    let first = line_around(text, at);
    let rest = &text[at..];
    let ends = |end: usize| {
        !rest
            .as_bytes()
            .get(end)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'$')
    };
    if let Some(inside) = rest.strip_prefix("$$") {
        let length = find(inside, "$$", MAX_DISPLAY)?;
        let latex = strip(&inside[..length], first);
        return (!latex.is_empty() && ends(length + 4)).then_some((latex, true, length + 4));
    }
    let inside = &rest[1..];
    if inside.starts_with(char::is_whitespace) {
        return None;
    }
    // A formula has no dollar sign of its own, so the first one decides.
    let length = find(inside, "$", MAX_INLINE)?;
    let latex = &inside[..length];
    let closed = !latex.is_empty() && !latex.ends_with(char::is_whitespace) && ends(length + 2);
    (closed && !price(latex)).then(|| (strip(latex, first), false, length + 2))
}

/// `5 now, or 10`, from `$5 now, or 10$`: words after a number, and nothing
/// that only formulas have.
fn price(latex: &str) -> bool {
    latex.starts_with(|c: char| c.is_ascii_digit())
        && !latex.contains(['\\', '^', '_', '=', '{'])
        && latex
            .split(|c: char| !c.is_alphabetic())
            .any(|word| word.chars().count() > 1)
}

/// The formula in `\(…\)` or `\[…\]` at `at`.
fn brackets(text: &str, at: usize) -> Option<Found> {
    let rest = &text[at..];
    let (close, display, limit) = match rest.as_bytes().get(1)? {
        b'(' => ("\\)", false, MAX_INLINE),
        b'[' => ("\\]", true, MAX_DISPLAY),
        _ => return None,
    };
    let inside = &rest[2..];
    let length = find(inside, close, limit)?;
    let latex = strip(&inside[..length], line_around(text, at));
    (!latex.is_empty()).then_some((latex, display, length + 4))
}

/// The start of the line that `at` is in.
fn line_around(text: &str, at: usize) -> &str {
    let start = text[..at].rfind('\n').map_or(0, |newline| newline + 1);
    &text[start..at]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Formulas in `⟨⟩`, displayed ones in `⟪⟫`, everything else as it was.
    fn shown(markdown: &str) -> String {
        pieces(markdown)
            .into_iter()
            .map(|piece| match piece {
                Piece::Text(text) => text,
                Piece::Math {
                    latex,
                    display: false,
                } => format!("⟨{latex}⟩"),
                Piece::Math {
                    latex,
                    display: true,
                } => format!("⟪{latex}⟫"),
            })
            .collect()
    }

    #[track_caller]
    fn untouched(markdown: &str) {
        assert_eq!(pieces(markdown), [Piece::Text(markdown.into())]);
    }

    #[test]
    fn every_delimiter_is_known() {
        assert_eq!(shown("so $x^2$, then"), "so ⟨x^2⟩, then");
        assert_eq!(shown(r"so \(x\) and \[y\]"), "so ⟨x⟩ and ⟪y⟫");
        assert_eq!(shown("a\n$$\nx = 1\n$$\nb"), "a\n⟪x = 1⟫\nb");
        assert_eq!(shown("a\n```math\nx\ny\n```\nb"), "a\n⟪x\ny⟫\nb");
        assert_eq!(shown("値は$x$です。$y$、"), "値は⟨x⟩です。⟨y⟩、");
        assert_eq!(shown("$a$-$b$ ($c$) **$d$**"), "⟨a⟩-⟨b⟩ (⟨c⟩) **⟨d⟩**");
        assert_eq!(shown("$$\n\nx\n\n$$"), "⟪x⟫");
        assert_eq!(shown("$5$ or $10 \\text{ km}$"), "⟨5⟩ or ⟨10 \\text{ km}⟩");
    }

    #[test]
    fn code_is_left_alone() {
        untouched("run `echo $a$` and ``x ` $b$``");
        untouched("```sh\necho $a$ $$b$$\n```");
        untouched("~~~\n```math\n$x$\n~~~");
        untouched("1. first\n   ```sh\n   echo $a$\n   ```");
        untouched("so:\n\n    echo $a$\n\n    echo $b$");
        untouched("```\nnot closed yet $a$");
        assert_eq!(shown("```\n$a$\n```\n$b$"), "```\n$a$\n```\n⟨b⟩");
        assert_eq!(shown("a ` alone, $b$"), "a ` alone, ⟨b⟩");
    }

    #[test]
    fn prices_and_variables_are_no_formulas() {
        untouched("$5 and $6");
        untouched("from $5 to $10, or 20$ in all");
        untouched("$5, or 5$ here");
        untouched("US$5/US$6, $100K/$200K, $5-$6");
        untouched("| Plan | $5 | $10 |");
        untouched("set $HOME/$USER and $PATH");
        untouched(r"\$5 and 6\$, \\(not math\\)");
        untouched("cheap ($) or dear ($$$)");
        assert_eq!(shown("costs $5, area $x^2$"), "costs $5, area ⟨x^2⟩");
    }

    #[test]
    fn what_is_not_closed_stays_text() {
        untouched("$$\nx = ");
        untouched("```math\nx = ");
        untouched(r"so \(x + ");
        untouched("a $x\n\ny$ b");
    }

    #[test]
    fn formulas_in_quotes_and_lists_lose_their_marks() {
        assert_eq!(shown("> $$\n> x\n> = y\n> $$"), "> ⟪x\n= y⟫");
        assert_eq!(shown("> ```math\n> x\n> ```\nb"), "> ⟪x⟫\nb");
        assert_eq!(shown("- a\n\n    $x$ is"), "- a\n\n    ⟨x⟩ is");
        assert_eq!(shown("- ```math\n  x\n  ```"), "- ⟪x⟫");
    }

    #[test]
    fn text_keeps_every_byte() {
        let text = "日本語 \\あ `$` \\";
        untouched(text);
        assert_eq!(pieces(""), []);
        assert_eq!(shown("a\r\n$$\r\nx\r\n$$\r\nb"), "a\r\n⟪x⟫\r\nb");
    }
}
