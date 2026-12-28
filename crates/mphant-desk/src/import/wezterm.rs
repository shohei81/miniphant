//! WezTerm, whose configuration is a program in Lua. It is not run: what stands
//! in it plainly, `color_scheme = "…"` and the like, is taken as it stands.

use toml::Table;

use super::text::color;
use super::{Colors, Import, Places, Source, World, keys, named_theme, one_sided, stem};
use crate::TerminalColors;
use crate::config::{Cursor, OptionAsAlt, is_feature};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Token<'a> {
    Name(&'a str),
    Text(&'a str),
    Number(f64),
    Sign(char),
}

pub fn find(places: &Places, world: &dyn World) -> Option<Import> {
    let paths = [
        format!("{}/.wezterm.lua", places.home),
        format!("{}/wezterm/wezterm.lua", places.config),
    ];
    let (path, bytes) = paths
        .into_iter()
        .find_map(|path| world.read(&path).map(|bytes| (path, bytes)))?;
    let text = String::from_utf8_lossy(&bytes);
    let tokens = tokens(&text);
    let mut import = Import::new(Source::WezTerm, &path);
    let mut scheme = None;
    let mut inline = None;
    for (at, pair) in tokens.windows(2).enumerate() {
        let [Token::Name(name), Token::Sign('=')] = *pair else {
            continue;
        };
        let value = &tokens[at + 2..];
        let first = value.first().copied();
        let number = match first {
            Some(Token::Number(number)) => Some(number),
            _ => None,
        };
        let on = match first {
            Some(Token::Name("true")) => Some(true),
            Some(Token::Name("false")) => Some(false),
            _ => None,
        };
        let text = match first {
            Some(Token::Text(text)) => Some(text),
            _ => None,
        };
        match name {
            "color_scheme" => match text {
                Some(name) => scheme = Some(name),
                None => import.stays("color_scheme"),
            },
            "colors" if first == Some(Token::Sign('{')) => inline = Some(colors(value)),
            "font" => import.font = font(value),
            "font_size" => import.font_size = number,
            "line_height" => import.line_height = number,
            "window_background_opacity" => import.opacity = number,
            "macos_window_background_blur" => import.blur = number.map(|blur| blur as u32),
            "scrollback_lines" => import.scrollback = number.map(|lines| lines as u32),
            "cursor_blink_rate" => import.cursor_blink = number.map(|rate| rate > 0.0),
            "harfbuzz_features" => {
                let all = value
                    .iter()
                    .skip(1)
                    .take_while(|token| **token != Token::Sign('}'));
                let all = all.filter_map(|token| match token {
                    Token::Text(one) if is_feature(one) => Some((*one).into()),
                    _ => None,
                });
                import.font_features = all.collect();
            }
            "default_cursor_style" => {
                import.cursor = match text {
                    Some("SteadyBlock" | "BlinkingBlock") => Some(Cursor::Block),
                    Some("SteadyBar" | "BlinkingBar") => Some(Cursor::Bar),
                    Some("SteadyUnderline" | "BlinkingUnderline") => Some(Cursor::Underline),
                    _ => None,
                };
                import.cursor_blink = text.map(|text| text.starts_with("Blinking"));
            }
            "send_composed_key_when_left_alt_is_pressed" => alt(&mut import, on, true),
            "send_composed_key_when_right_alt_is_pressed" => alt(&mut import, on, false),
            "key" => key(&mut import, &tokens, at),
            _ => {}
        }
    }
    if let Some(name) = scheme {
        import.theme = own_scheme(name, places, world).or_else(|| {
            named_theme(name, places, world).map(|theme| crate::ThemeFamily {
                name: name.into(),
                ..theme
            })
        });
        if import.theme.is_none() {
            import.stays(&format!("color_scheme “{name}”"));
        }
    }
    if let Some(inline) = inline.filter(Colors::any) {
        // Over the scheme, or what it shows without one.
        import.theme = Some(match import.theme.take() {
            Some(theme) => crate::ThemeFamily {
                light: theme.light.map(|colors| inline.over(&colors)),
                dark: theme.dark.map(|colors| inline.over(&colors)),
                ..theme
            },
            None => one_sided("", inline.over(&defaults())),
        });
    }
    Some(import)
}

/// What WezTerm calls it is the other way round: whether ⌥ types a character.
/// The left one does not and the right one does while nothing is said.
fn alt(import: &mut Import, types: Option<bool>, is_left: bool) {
    let Some(types) = types else { return };
    let known = import.option_as_alt.unwrap_or(OptionAsAlt::Left);
    let mut left = matches!(known, OptionAsAlt::Left | OptionAsAlt::Both);
    let mut right = matches!(known, OptionAsAlt::Right | OptionAsAlt::Both);
    *(if is_left { &mut left } else { &mut right }) = !types;
    import.option_as_alt = Some(match (left, right) {
        (true, true) => OptionAsAlt::Both,
        (true, false) => OptionAsAlt::Left,
        (false, true) => OptionAsAlt::Right,
        (false, false) => OptionAsAlt::Off,
    });
}

/// `wezterm.font("JetBrains Mono", …)`, `wezterm.font_with_fallback { … }`: the
/// first name in it.
fn font(value: &[Token]) -> Option<String> {
    let asks = value
        .iter()
        .take(4)
        .any(|token| matches!(token, Token::Name("font" | "font_with_fallback")));
    let mut names = value.iter().take(8).filter_map(|token| match token {
        Token::Text(text) => Some((*text).to_string()),
        _ => None,
    });
    names.next().filter(|_| asks)
}

/// The colours right in a table that begins here.
fn colors(table: &[Token]) -> Colors {
    let mut colors = Colors::default();
    let mut depth = 0_usize;
    for (at, token) in table.iter().enumerate() {
        match token {
            Token::Sign('{') => depth += 1,
            Token::Sign('}') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
            }
            Token::Name(name) if depth == 1 && table.get(at + 1) == Some(&Token::Sign('=')) => {
                let value = &table[at + 2..];
                let first = match value.first() {
                    Some(Token::Text(text)) => color(text),
                    _ => None,
                };
                let row = || {
                    let row = value.iter().skip(1);
                    let row = row.take_while(|token| **token != Token::Sign('}'));
                    row.filter_map(|token| match token {
                        Token::Text(text) => Some(color(text)),
                        _ => None,
                    })
                };
                match *name {
                    "ansi" => colors.ansi[..8]
                        .iter_mut()
                        .zip(row())
                        .for_each(|(s, c)| *s = c),
                    "brights" => colors.ansi[8..]
                        .iter_mut()
                        .zip(row())
                        .for_each(|(s, c)| *s = c),
                    name => {
                        if let Some(slot) = slot(&mut colors, name) {
                            *slot = first;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    colors
}

fn slot<'a>(colors: &'a mut Colors, name: &str) -> Option<&'a mut Option<u32>> {
    Some(match name {
        "background" => &mut colors.background,
        "foreground" => &mut colors.foreground,
        "cursor_bg" => &mut colors.cursor,
        "cursor_fg" => &mut colors.cursor_text,
        "selection_bg" => &mut colors.selection,
        "selection_fg" => &mut colors.selection_text,
        _ => return None,
    })
}

/// A scheme of the user's own: a file beside the configuration.
fn own_scheme(name: &str, places: &Places, world: &dyn World) -> Option<crate::ThemeFamily> {
    let folder = format!("{}/wezterm/colors", places.config);
    let files = world.names(&folder);
    let files = files
        .iter()
        .filter(|file| file.ends_with(".toml"))
        .take(500);
    files
        .filter_map(|file| {
            let bytes = world.read(&format!("{folder}/{file}"))?;
            let table: Table = std::str::from_utf8(&bytes).ok()?.parse().ok()?;
            let title = table
                .get("metadata")
                .and_then(|data| data.get("name")?.as_str());
            if title.unwrap_or(stem(file)) != name {
                return None;
            }
            let mut colors = Colors::default();
            for (key, value) in table.get("colors")?.as_table()? {
                let rows = match key.as_str() {
                    "ansi" => 0,
                    "brights" => 8,
                    key => {
                        if let Some(slot) = slot(&mut colors, key) {
                            *slot = value.as_str().and_then(color);
                        }
                        continue;
                    }
                };
                let row = value.as_array().into_iter().flatten().take(8);
                for (slot, value) in colors.ansi[rows..].iter_mut().zip(row) {
                    *slot = value.as_str().and_then(color);
                }
            }
            Some(one_sided(name, colors.theme()?))
        })
        .next()
}

/// `{ key = "d", mods = "CMD", action = act.SplitHorizontal { … } }`.
fn key(import: &mut Import, tokens: &[Token], at: usize) {
    let next = tokens[at + 1..].windows(2);
    let mut next = next.take_while(|pair| *pair != [Token::Name("key"), Token::Sign('=')]);
    let end = at + 2 + next.by_ref().take(60).count();
    let here = &tokens[at..end.min(tokens.len())];
    // Before the key, too, in the same braces.
    let start = tokens[..at]
        .iter()
        .rposition(|token| *token == Token::Sign('{'));
    let before = &tokens[start.unwrap_or(at)..at];
    let text_of = |name: &str| {
        let all = [before, here];
        all.iter().find_map(|part| {
            part.windows(3).find_map(|three| match *three {
                [Token::Name(one), Token::Sign('='), Token::Text(text)] if one == name => {
                    Some(text)
                }
                _ => None,
            })
        })
    };
    let Some(name) = text_of("key") else { return };
    let mut held = keys::NONE;
    for modifier in text_of("mods").unwrap_or_default().split('|') {
        match modifier.trim() {
            "CTRL" => held.ctrl = true,
            "ALT" | "OPT" | "META" => held.alt = true,
            "SHIFT" => held.shift = true,
            "SUPER" | "CMD" | "WIN" => held.cmd = true,
            "" | "NONE" => {}
            // The leader comes before the key.
            _ => return,
        }
    }
    let mut after = here.iter().enumerate();
    let command = after.find_map(|(at, token)| {
        let Token::Name(action) = token else {
            return None;
        };
        let side = || {
            here[at + 1..].iter().find_map(|token| match token {
                Token::Text(text) => Some(*text),
                _ => None,
            })
        };
        match *action {
            "SplitHorizontal" => Some("window.vsplit"),
            "SplitVertical" => Some("window.split"),
            "SplitPane" => match side()? {
                "Up" | "Down" => Some("window.split"),
                _ => Some("window.vsplit"),
            },
            "ActivatePaneDirection" => keys::go(side()?),
            "AdjustPaneSize" => keys::grow(side()?),
            "TogglePaneZoomState" => Some("window.zoom"),
            "CloseCurrentPane" => Some("window.close"),
            _ => None,
        }
    });
    if let Some((key, command)) = keys::named(name, held).zip(command) {
        keys::bind(&mut import.keys, key, Some(command), false);
    } else {
        import.stays("keys");
    }
}

/// The words of the program, without its comments.
fn tokens(text: &str) -> Vec<Token<'_>> {
    let mut all = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let size = match first {
            c if c.is_whitespace() => c.len_utf8(),
            '-' if rest.starts_with("--[[") => rest.find("]]").map_or(rest.len(), |at| at + 2),
            '-' if rest.starts_with("--") => rest.find('\n').unwrap_or(rest.len()),
            '[' if rest.starts_with("[[") => {
                let end = rest.find("]]").unwrap_or(rest.len());
                all.push(Token::Text(&rest[2..end.max(2)]));
                (end + 2).min(rest.len())
            }
            quote @ ('"' | '\'') => {
                let body = &rest[1..];
                let mut is_escaped = false;
                let end = body.find(|c| {
                    let is_end = c == quote && !is_escaped;
                    is_escaped = c == '\\' && !is_escaped;
                    is_end
                });
                let end = end.unwrap_or(body.len());
                all.push(Token::Text(&body[..end]));
                (end + 2).min(rest.len())
            }
            c if c.is_ascii_digit() => {
                let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '.');
                let end = end.unwrap_or(rest.len());
                all.extend(rest[..end].parse().map(Token::Number));
                end
            }
            c if c.is_alphabetic() || c == '_' => {
                let end = rest.find(|c: char| !c.is_alphanumeric() && c != '_');
                let end = end.unwrap_or(rest.len());
                all.push(Token::Name(&rest[..end]));
                end
            }
            '=' if rest.starts_with("==") => 2,
            c => {
                all.push(Token::Sign(c));
                c.len_utf8()
            }
        };
        rest = &rest[size..];
    }
    all
}

/// What WezTerm shows without a scheme.
fn defaults() -> TerminalColors {
    TerminalColors {
        background: 0x000000,
        foreground: 0xB2B2B2,
        ansi: vec![
            0x000000, 0xCC5555, 0x55CC55, 0xCDCD55, 0x5455CB, 0xCC55CC, 0x7ACACA, 0xCCCCCC,
            0x555555, 0xFF5555, 0x55FF55, 0xFFFF55, 0x5555FF, 0xFF55FF, 0x55FFFF, 0xFFFFFF,
        ],
        cursor: Some(0x52AD70),
        cursor_text: Some(0x000000),
        selection: Some(0xFFFACD),
        selection_text: Some(0x000000),
    }
}
