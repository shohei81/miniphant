//! What a screen shows, how it is drawn again, and what it answers.

use alacritty_terminal::grid::{Cursor as GridCursor, Dimensions, Grid};
use alacritty_terminal::index::Line;
use alacritty_terminal::term::cell::{Cell, Flags};

use crate::redraw::{is_blank, sgr};
use crate::vt::{EMOJI_VARIATION, Vt};
use crate::{Color, CursorShape, Fed, Modes, Mouse, Run, Screen, Size};

const SIZE: Size = Size { cols: 20, rows: 5 };

fn screen(bytes: &str) -> Screen {
    let mut screen = Screen::new(SIZE, 100, true);
    screen.feed(bytes.as_bytes());
    screen
}

/// All that can be seen of a terminal or that decides what comes next, in
/// words, so that a difference can be read.
fn describe(vt: &Vt) -> String {
    let mut text = String::new();
    let main = grid(vt.main());
    text += &format!("main\n{main}cursor {}\n", cursor(&vt.main().cursor));
    if vt.alternate {
        text += &format!("alternate\n{}", grid(vt.grid()));
        text += &format!("cursor {}\n", cursor(&vt.grid().cursor));
    }
    text += &format!("saved {}\n", cursor(&vt.grid().saved_cursor));
    text += &format!("wraps {}\n", vt.grid().cursor.input_needs_wrap);
    text += &format!("mode {:?}\n", vt.term.mode());
    text += &format!("region {:?} tabs {:?}\n", vt.region, vt.tabs);
    text += &format!("title {:?} {:?}\n", vt.title, vt.titles);
    text += &format!("shape {:?} {:?}\n", vt.shape, vt.blink);
    text += &format!("keyboard {:?} {}\n", vt.keyboard, vt.modify_other_keys);
    text += &format!("switched {:?} {}\n", vt.switched, vt.color_reports);
    text += &format!("updating {} shifted {}\n", vt.updating, vt.shifted);
    for index in 0..259 {
        if let Some(color) = vt.term.colors()[index] {
            text += &format!("color {index} {color:?}\n");
        }
    }
    text
}

fn grid(grid: &Grid<Cell>) -> String {
    let mut text = String::new();
    for line in grid.topmost_line().0..=grid.bottommost_line().0 {
        for cell in &grid[Line(line)][..] {
            // The wrap mark goes when nothing follows on the next row, and
            // a blank has no look but its background.
            let mut seen = cell.clone();
            seen.flags &= !(Flags::WRAPLINE | Flags::LEADING_WIDE_CHAR_SPACER);
            if is_blank(cell) {
                seen = Cell::from(cell.bg);
            }
            let mut look = Vec::new();
            sgr(&mut look, &seen);
            if look != b"\x1b[0m" {
                text += &format!("<{}>", look[2..].escape_ascii());
            }
            if let Some(link) = cell.hyperlink() {
                text += &format!("<{}>", link.uri());
            }
            if !cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                text.push(if seen.c == '\t' { ' ' } else { seen.c });
                let wide = cell.flags.contains(Flags::WIDE_CHAR);
                let marks = cell.zerowidth().unwrap_or_default().iter();
                text.extend(marks.filter(|mark| wide || **mark != EMOJI_VARIATION));
            }
        }
        text += "|\n";
    }
    text
}

fn cursor(cursor: &GridCursor<Cell>) -> String {
    let mut look = Vec::new();
    sgr(&mut look, &cursor.template);
    format!(
        "{:?} {} {:?} {:?}",
        cursor.point,
        look.escape_ascii(),
        cursor
            .template
            .hyperlink()
            .map(|link| link.uri().to_owned()),
        cursor.charsets
    )
}

/// Draws `original` into a new screen, expects both to be alike, and returns
/// the new one.
#[track_caller]
fn redrawn(original: &Screen) -> Screen {
    let mut copy = Screen::new(original.size(), 100, true);
    let fed = copy.feed(&original.redraw(100));
    assert_eq!(fed.answer, b"", "drawing asks nothing");
    assert!(!fed.bell);
    same(
        &copy,
        original,
        &original.redraw(100).escape_ascii().to_string(),
    );
    copy
}

#[track_caller]
fn same(copy: &Screen, original: &Screen, after: &str) {
    let (copy, original) = (describe(&copy.vt), describe(&original.vt));
    let differ: String = (copy.lines().zip(original.lines()))
        .filter(|(copy, original)| copy != original)
        .map(|(copy, original)| format!("is        {copy}\nshould be {original}\n"))
        .collect();
    assert!(
        differ.is_empty() && copy.len() == original.len(),
        "after {after}\n{differ}"
    );
}

/// Prints `before`, draws the screen anew, prints `after` on both, and
/// expects them to be alike again.
#[track_caller]
fn round_trip(before: &str, after: &str) -> Screen {
    let mut original = screen(before);
    let mut copy = redrawn(&original);
    original.feed(after.as_bytes());
    copy.feed(after.as_bytes());
    same(&copy, &original, &after.escape_debug().to_string());
    copy
}

#[test]
fn text_and_history_come_back() {
    let lines: String = (0..30).map(|n| format!("line {n}\r\n")).collect();
    let copy = round_trip(&lines, "next");
    assert_eq!(copy.total(), 31);
    assert_eq!(
        copy.rows(),
        ["line 26", "line 27", "line 28", "line 29", "next"]
    );
    assert_eq!(copy.text(3), "line 28\nline 29\nnext");

    // Only as much of the history as asked for.
    let mut short = Screen::new(SIZE, 100, true);
    short.feed(&copy.redraw(2));
    assert_eq!(short.total(), 7);
    assert_eq!(short.rows(), copy.rows());
}

#[test]
fn colours_and_attributes_come_back() {
    round_trip(
        "\x1b[1;31mbold\x1b[0;2;3;38;5;200mdim\x1b[0;4:3;58:2::1:2:3mcurl\x1b[0m \
         \x1b[7minverse\x1b[0;9;48;2;1;2;3mstruck\x1b[0;8mhidden\r\n\
         \x1b[0;44mblue\x1b[K\r\n\x1b[100mwritten    to here  \x1b[0m\r\n\x1b[42m\x1b[2K\x1b[95m",
        "more\r\nand\r\nmore",
    );
    // The terminal's own colours, changed.
    let copy = round_trip(
        "\x1b]4;1;#102030;200;rgb:01/02/03\x07\x1b]11;#ffffff\x07",
        "x",
    );
    let mut copy = copy;
    assert_eq!(
        copy.feed(b"\x1b]11;?\x07").answer,
        b"\x1b]11;rgb:ffff/ffff/ffff\x07"
    );
    // A redraw also undoes the colours an emulator had before.
    copy.feed(&screen("plain").redraw(0));
    assert_eq!(describe(&copy.vt), describe(&screen("plain").vt));
}

#[test]
fn wide_and_combined_characters_come_back() {
    // か with a combining voiced mark, an emoji made wide, a family, a wave
    // with a skin tone.
    let text = "日本語か\u{3099}ﾊﾟ\u{26a0}\u{fe0f}|\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}|\u{1f44b}\u{1f3fd}|";
    let copy = round_trip(text, "");
    assert_eq!(copy.rows()[0], text);
    let cells: usize = copy.line(0).iter().map(|run| run.cells).sum();
    assert_eq!(copy.cursor().col, cells);
    // ... of two cells each.
    assert_eq!(
        screen("\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}")
            .cursor()
            .col,
        2
    );
    assert_eq!(screen("\u{26a0}\u{fe0f}").cursor().col, 2);
    assert_eq!(screen("\u{1f44b}\u{1f3fd}").cursor().col, 2);

    // One that does not fit in the last column goes to the next row whole.
    let copy = round_trip("1234567890123456789日本", "語");
    assert_eq!(copy.rows()[..2], ["1234567890123456789", "日本語"]);
    assert_eq!(copy.text(9), "1234567890123456789日本語", "one line");
    // Half of one is overwritten.
    round_trip("日本\x1b[1;2Hx\x1b[1;3Hy", "z");
}

#[test]
fn long_lines_stay_one_line() {
    let long = "0123456789".repeat(5);
    let mut copy = round_trip(&format!("{long}\r\nshort"), "");
    assert_eq!(
        copy.rows()[..3],
        ["01234567890123456789", "01234567890123456789", "0123456789"]
    );
    copy.resize(Size { cols: 60, rows: 5 });
    assert_eq!(copy.rows()[..2], [long.as_str(), "short"]);
    // The row it went on in was cleared, or has only a background.
    round_trip(
        &format!("{long}\x1b[2;1H\x1b[2K\x1b[3;1H\x1b[45m\x1b[2K"),
        "x",
    );
    // Wrapped at the bottom while a background was in force.
    round_trip(&format!("\x1b[5;1H\x1b[45m{}", &long[..24]), "x");
    // With the last column just written, and the next character to wrap.
    let copy = round_trip(&long[..20], "x");
    assert_eq!(copy.rows()[..2], ["01234567890123456789", "x"]);
    round_trip("\x1b[31m123456789012345678日\x1b[0m", "x");
}

#[test]
fn the_main_screen_comes_back_from_under_the_alternate_one() {
    let mut main: String = (0..12).map(|n| format!("{n}\r\n")).collect();
    main += "\x1b[33mprompt> \x1b[>1u";
    let copy = round_trip(
        &format!(
            "{main}\x1b[?1049h\x1b[>3u\x1b[42m\x1b[2J\x1b[H\x1b[0meditor\x1b[3;4H\x1b7\x1b[5;5H"
        ),
        "typed\x1b8!",
    );
    assert!(copy.alternate());
    assert_eq!(copy.modes().kitty, 3);
    assert_eq!(copy.total(), 5, "no history there");

    let copy = round_trip(&format!("{main}\x1b[?1049h\x1b[>3ueditor"), "\x1b[?1049l$");
    assert!(!copy.alternate());
    assert_eq!(copy.modes().kitty, 1);
    assert_eq!(copy.rows(), ["8", "9", "10", "11", "prompt> $"]);
    assert_eq!(copy.total(), 13);
    // By the older names of the alternate screen.
    assert_eq!(screen("a\x1b[?47hb\x1b[?47l").rows()[0], "a");
    assert_eq!(
        screen("a\x1b[?1048h\x1b[?1047hb\x1b[?1047l\x1b[?1048l").rows()[0],
        "a"
    );
}

#[test]
fn a_resize_wraps_the_main_screen_alone() {
    let mut screen = screen("0123456789abcdefghij\r\n$ \x1b[?1049h\x1b[H0123456789abcdefghij");
    screen.resize(Size { cols: 10, rows: 5 });
    assert_eq!(screen.rows()[..2], ["0123456789", ""]);
    redrawn(&screen);
    screen.feed(b"\x1b[?1049l");
    assert_eq!(screen.text(9), "0123456789abcdefghij\n$");
    assert_eq!(screen.total(), 6);
    redrawn(&screen);
    screen.resize(Size { cols: 1, rows: 0 });
    screen.feed("日本".as_bytes());
    redrawn(&screen);
}

#[test]
fn modes_come_back() {
    let copy = round_trip(
        "\x1b[?1;1000;1002;1003;1006;1015;1004;2004;1007l\x1b[?1;1002;1006;1015;1004;2004h\x1b=\
         \x1b[=5;1u\x1b[>1u\x1b[>3u\x1b[>4;2m",
        "\x1b[<u\x1b[?1002l",
    );
    assert_eq!(
        copy.modes(),
        Modes {
            application_cursor: true,
            application_keypad: true,
            bracketed_paste: true,
            focus: true,
            mouse: Mouse::None,
            sgr_mouse: true,
            kitty: 1,
            modify_other_keys: 2,
        }
    );
    // Where text goes: region, origin, insertion, wrapping, tab stops,
    // characters for boxes, the saved cursor.
    round_trip(
        "a\r\nb\r\nc\x1b[2;4r\x1b[?6h\x1b[2;3H",
        "x\r\n\n\n\n\x1b[Hy",
    );
    round_trip("abc\r\x1b[4h", "x");
    round_trip("\x1b[?7l0123456789012345678901234", "x");
    round_trip("\x1b[3g\x1b[1;5H\x1bH\r", "\tx");
    round_trip("\x1b(0\x1b)Blqk", "\x0elqk\x0flqk");
    round_trip("\x1b)0\x0elqk", "lqk\x0flqk");
    round_trip("ab\x1b[31;1m\x1b7\x1b[0m\x1b[4;4Hcd", "ef\x1b8gh");
    round_trip(
        "a\x1b]8;id=1;https://example.com/?a;b\x1b\\link",
        "ed\x1b]8;;\x1b\\ not",
    );
    round_trip("a\x1b[?2026hb", "\x1b[?2026l");
    round_trip("\x1b[?1h\x1b[4h\x1b[2;3r\x1b[31m\x1b[3;3H\x1b[!p", "x");
}

#[test]
fn the_title_comes_back() {
    let copy = round_trip("\x1b]0;shell\x07\x1b[22;0;0t\x1b]2; vim; 題 \x1b\\", "");
    assert_eq!(copy.title(), Some("vim; 題"));
    let copy = round_trip(
        "\x1b]0;shell\x07\x1b[22;0;0t\x1b]2;vim\x1b\\",
        "\x1b[23;0;0t",
    );
    assert_eq!(copy.title(), Some("shell"));
    assert_eq!(screen("\x1b]2;a\x07\x1b]2;\x07").title(), None);
}

#[test]
fn the_cursor_and_its_shape_come_back() {
    for (number, shape) in [
        (0, CursorShape::Default),
        (1, CursorShape::Block),
        (2, CursorShape::Block),
        (3, CursorShape::Underline),
        (4, CursorShape::Underline),
        (5, CursorShape::Bar),
        (6, CursorShape::Bar),
    ] {
        let copy = round_trip(&format!("ab\r\n\x1b[{number} qc\x1b[?25l"), "");
        let cursor = copy.cursor();
        assert_eq!((cursor.row, cursor.col), (1, 1));
        assert_eq!(cursor.shape, shape, "{number}");
        assert!(!cursor.visible);
    }
    round_trip("\x1b[?12h", "\x1b[?12l");
    assert_eq!(screen("\x1b[6 q\x1bc").cursor().shape, CursorShape::Default);
}

#[test]
fn rows_for_apps_that_draw() {
    let mut original =
        screen("\x1b[1mab  \x1b[0;32mcd日本\x1b[0m \x1b[7m x\x1b[0m   \r\n\x1b[41m \x1b[0m");
    let run = |text: &str, cells| Run {
        text: text.into(),
        cells,
        ..Run::default()
    };
    let green = |text, cells| Run {
        fg: Color::Indexed(2),
        ..run(text, cells)
    };
    assert_eq!(
        original.line(0),
        [
            Run {
                bold: true,
                ..run("ab  ", 4)
            },
            green("cd", 2),
            green("日本", 4),
            run(" ", 1),
            Run {
                inverse: true,
                ..run(" x", 2)
            },
        ]
    );
    assert_eq!(
        original.line(1),
        [Run {
            bg: Color::Indexed(1),
            ..run(" ", 1)
        }]
    );
    assert!(original.line(2).is_empty() && original.line(99).is_empty());
    original.feed(b"\x1b]4;1;#010203\x07");
    assert_eq!(original.line(1)[0].bg, Color::Rgb(1, 2, 3));
}

#[test]
fn what_never_ends_is_not_kept() {
    let marks = "\u{301}".repeat(10_000);
    let joined = "\u{1f469}\u{200d}".repeat(1000);
    let link = "u".repeat(100_000);
    let copy = round_trip(
        &format!("a{marks}\r\n{joined}\r\n\x1b]8;;{link}\x07b\x1b[3;1H\x1b[J"),
        "x",
    );
    assert_eq!(copy.line(0)[0].text.chars().count(), 17);
    assert!(copy.redraw(100).len() < 100_000);
}

/// Every way to split `bytes` in two gives what the whole gives.
#[track_caller]
fn split_everywhere(bytes: &[u8]) -> Fed {
    let feed = |chunks: &[&[u8]]| {
        let mut screen = Screen::new(SIZE, 100, true);
        let mut alone = Screen::new(SIZE, 100, true);
        let mut all = Fed::default();
        for chunk in chunks {
            // What was held back is not lost when the hub restarts here.
            let mut restarted = Screen::new(SIZE, 100, true);
            restarted.feed(&screen.checkpoint(100));
            let fed = screen.feed(chunk);
            assert_eq!(restarted.feed(chunk), fed, "{}", chunk.escape_ascii());
            assert_eq!(alone.show(chunk), fed.answer, "{}", chunk.escape_ascii());
            all.answer.extend(fed.answer);
            all.shown.extend(fed.shown);
            all.bell |= fed.bell;
        }
        assert_eq!(describe(&alone.vt), describe(&screen.vt));
        (all, describe(&screen.vt))
    };
    let whole = feed(&[bytes]);
    for at in 0..=bytes.len() {
        let (left, right) = bytes.split_at(at);
        assert_eq!(feed(&[left, right]), whole, "split at {at}");
    }
    let single: Vec<&[u8]> = bytes.chunks(1).collect();
    assert_eq!(feed(&single), whole);
    whole.0
}

#[test]
fn queries_are_answered_once_wherever_they_are_split() {
    let queries: &[(&str, &str)] = &[
        ("\x1b[c", "\x1b[?62;22c"),
        ("\x1b[0c", "\x1b[?62;22c"),
        ("\x1bZ", "\x1b[?62;22c"),
        ("\x1b[>c", "\x1b[>0;2600;1c"),
        ("\x1b[=c", "\x1bP!|00000000\x1b\\"),
        ("\x1b[5n", "\x1b[0n"),
        ("\x1b[6n", "\x1b[1;5R"),
        ("\x1b[?6n", "\x1b[?1;5;1R"),
        ("\x1b[?996n", "\x1b[?997;1n"),
        ("\x1b[4$p", "\x1b[4;2$y"),
        ("\x1b[?25$p", "\x1b[?25;1$y"),
        ("\x1b[?2026$p", "\x1b[?2026;2$y"),
        ("\x1b[?2048$p", "\x1b[?2048;0$y"),
        ("\x1b[?u", "\x1b[?0u"),
        ("\x1b[?4m", "\x1b[>4;0m"),
        ("\x1b[14t", "\x1b[4;80;160t"),
        ("\x1b[16t", "\x1b[6;16;8t"),
        ("\x1b[18t", "\x1b[8;5;20t"),
        ("\x1b]10;?\x07", "\x1b]10;rgb:f5f5/f5f5/f5f5\x07"),
        ("\x1b]11;?\x1b\\", "\x1b]11;rgb:1515/1515/1717\x1b\\"),
        ("\x1b]12;?\x07", "\x1b]12;rgb:f5f5/f5f5/f5f5\x07"),
        (
            "\x1b]10;?;?\x07",
            "\x1b]10;rgb:f5f5/f5f5/f5f5\x07\x1b]11;rgb:1515/1515/1717\x07",
        ),
        (
            "\x1b]4;1;?;231;?\x07",
            "\x1b]4;1;rgb:cdcd/0000/0000\x07\x1b]4;231;rgb:ffff/ffff/ffff\x07",
        ),
        (
            "\x1bP+q544e;5a5a\x1b\\",
            "\x1bP1+r544e=787465726D2D323536636F6C6F72\x1b\\\x1bP0+r5a5a\x1b\\",
        ),
        ("\x1bP$q q\x1b\\", "\x1bP1$r0 q\x1b\\"),
        ("\x1bP$qm\x1b\\", "\x1bP1$r0;1m\x1b\\"),
        // Not answered, and not for an emulator to answer.
        ("\x1b]52;c;?\x07", ""),
        ("\x1b[21t", ""),
        ("\x1b[8;50;100t", ""),
        ("\x1b_Gi=1,a=q;AAAA\x1b\\", ""),
        ("\x05", ""),
    ];
    for (query, answer) in queries {
        let fed = split_everywhere(format!("\x1b[1mab{query}日\x1b[0m").as_bytes());
        assert_eq!(
            fed.answer.escape_ascii().to_string(),
            answer
                .replace("1;5", "1;3")
                .as_bytes()
                .escape_ascii()
                .to_string(),
            "{}",
            query.escape_debug()
        );
        assert_eq!(
            fed.shown,
            "\x1b[1mab日\x1b[0m".as_bytes(),
            "{}",
            query.escape_debug()
        );
    }
    let version = split_everywhere(b"\x1b[>0q").answer;
    assert!(version.starts_with(b"\x1bP>|miniphant "));
}

#[test]
fn what_is_no_query_is_shown_as_it_is() {
    for shown in [
        "\x1b[?1049h\x1b[2J\x1b[H\x1b[1;1H\x1b[?1049l",
        "\x1b[>1u\x1b[<u\x1b[=1;1u\x1b[>4;2m\x1b[>4m",
        "\x1b]52;c;aGk=\x07\x1b]0;what?\x07\x1b]8;;https://example.com/?q\x1b\\a\x1b]8;;\x1b\\",
        "\x1b]11;#ffffff\x07\x1b]9;done\x07\x1b]133;A\x1b\\",
        "\x1b[22;0;0t\x1b[23;0;0t\x1b[2 q\x1b[u\x1b[s\x1b7\x1b8\x1b(0\x1b(B",
    ] {
        let fed = split_everywhere(shown.as_bytes());
        assert_eq!(
            fed.shown.escape_ascii().to_string(),
            shown.as_bytes().escape_ascii().to_string()
        );
        assert_eq!(fed.answer, b"");
    }
    // Of a mixed one, what is no question.
    let fed = split_everywhere(b"\x1b]4;1;?;2;#010203\x07\x1b[?25;2031;1h");
    assert_eq!(fed.shown, b"\x1b]4;2;#010203\x07\x1b[?25;1h");
    assert!(split_everywhere(b"a\x07").bell);
}

#[test]
fn each_further_colour_is_for_the_next_code() {
    let fed = split_everywhere(b"\x1b]10;#010203;?;#040506\x07\x1b]10;?;?;?\x1b\\");
    assert_eq!(fed.shown, b"\x1b]10;#010203\x07\x1b]12;#040506\x07");
    assert_eq!(
        fed.answer.escape_ascii().to_string(),
        b"\x1b]11;rgb:1515/1515/1717\x07\x1b]10;rgb:0101/0202/0303\x1b\\\
          \x1b]11;rgb:1515/1515/1717\x1b\\\x1b]12;rgb:0404/0505/0606\x1b\\"
            .escape_ascii()
            .to_string()
    );
    // 19 is the last one: 20 and on are no colours.
    let fed = split_everywhere(b"\x1b]18;?;#010203;#040506;?;?x\x07");
    assert_eq!(fed.shown, b"\x1b]19;#010203\x07");
    assert_eq!(fed.answer, b"");
}

#[test]
fn a_long_list_of_colours_does_not_grow() {
    let feed = |start: &str, repeated: &str, end: &str| {
        let list = format!("{start}{}{end}", repeated.repeat(70_000));
        let mut screen = Screen::new(SIZE, 100, true);
        let fed = screen.feed(list.as_bytes());
        // It goes on as if nothing had been.
        assert_eq!(screen.feed(b"\x1b[5n").answer, b"\x1b[0n");
        fed
    };
    let fed = feed("\x1b]10;", "?;", "?\x07");
    assert_eq!(fed.shown, b"");
    assert_eq!(fed.answer, screen("").feed(b"\x1b]10;?;?;?\x07").answer);
    let fed = feed("\x1b]10;", ";", "?\x07");
    let empty: String = (10..=19).map(|code| format!("\x1b]{code};\x07")).collect();
    assert_eq!(fed.shown, empty.as_bytes());
    assert_eq!(fed.answer, b"");

    // As many as there are colours, and no more.
    let all: String = (0..256).map(|index| format!(";{index};?")).collect();
    let answer = screen("")
        .feed(format!("\x1b]4{all}\x07").as_bytes())
        .answer;
    assert_eq!(answer.iter().filter(|byte| **byte == 0x07).count(), 256);
    let fed = feed("\x1b]4", ";255;?", "\x07");
    assert_eq!(fed.answer, b"\x1b]4;255;rgb:eeee/eeee/eeee\x07".repeat(256));
    for code in ["4", "5"] {
        let fed = feed(&format!("\x1b]{code};"), ";", "?\x07");
        assert_eq!(
            fed.shown,
            format!("\x1b]{code};;\x07").repeat(256).as_bytes()
        );
        assert_eq!(fed.answer, b"");
    }
}

#[test]
fn a_program_that_wants_to_is_told_of_the_dark() {
    let mut screen = screen("");
    assert_eq!(screen.set_dark(false), b"");
    assert_eq!(
        screen.feed(b"\x1b]11;?\x07").answer,
        b"\x1b]11;rgb:ffff/ffff/ffff\x07"
    );
    screen.feed(b"\x1b[?2031h");
    assert_eq!(screen.set_dark(false), b"");
    assert_eq!(screen.set_dark(true), b"\x1b[?997;1n");
    redrawn(&screen);
}

/// Programs do not only what one thinks of. Draws many made-up ones anew at
/// any moment and lets both screens go on.
#[test]
fn any_screen_can_be_drawn_again() {
    const PIECES: &[&str] = &[
        "a",
        "word ",
        "日本語",
        "か\u{3099}",
        "\u{26a0}\u{fe0f}",
        "\u{1f44b}\u{1f3fd}",
        "\t",
        "\r\n",
        "\n",
        "\r",
        "\x08",
        "0123456789abcdefghijklmnopqrstuvwxyz",
        "                    ",
        "\x1b[0m",
        "\x1b[1;32m",
        "\x1b[44m",
        "\x1b[7m",
        "\x1b[4:3m",
        "\x1b[38;2;1;2;3;48;5;99m",
        "\x1b[H",
        "\x1b[5;1H",
        "\x1b[3;18H",
        "\x1b[2;20H",
        "\x1b[A",
        "\x1b[3C",
        "\x1b[J",
        "\x1b[1J",
        "\x1b[2J",
        "\x1b[3J",
        "\x1b[K",
        "\x1b[1K",
        "\x1b[2K",
        "\x1b[L",
        "\x1b[2M",
        "\x1b[3@",
        "\x1b[2P",
        "\x1b[4X",
        "\x1b[S",
        "\x1b[T",
        "\x1bM",
        "\x1bD",
        "\x1b[2;4r",
        "\x1b[r",
        "\x1b[4h",
        "\x1b[4l",
        "\x1b[?7l",
        "\x1b[?7h",
        "\x1b7",
        "\x1b8",
        "\x1b[?1049h",
        "\x1b[?1049l",
        "\x1b[?1049l",
        "\x1b(0",
        "\x1b(B",
        "\x1b)0",
        "\x0e",
        "\x0f",
        "\x1b[>1u",
        "\x1b[<u",
        "\x1bH",
        "\x1b[3g",
        "\x1b]0;t\x07",
        "\x1b[22t",
        "\x1b[23t",
        "\x1b[!p",
        "\x1b]8;;u:x\x07",
        "\x1b]8;;\x07",
        "\x1b[5 q",
        "\x1b[?25l",
        "\x1b[3b",
        "\x1b#8",
    ];
    // Always the same ones: xorshift.
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut any = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    for _ in 0..600 {
        let mut original = Screen::new(SIZE, 100, true);
        let mut printed = String::new();
        for _ in 0..any(60) {
            if any(40) == 0 {
                let size = Size {
                    cols: 2 + any(30) as u16,
                    rows: 1 + any(8) as u16,
                };
                original.resize(size);
                printed += &format!("[{size:?}]");
            }
            let piece = PIECES[any(PIECES.len())];
            original.feed(piece.as_bytes());
            printed += piece;
        }
        println!("{}", printed.escape_debug());
        printed += " then ";
        let mut copy = redrawn(&original);
        for _ in 0..any(10) {
            let piece = PIECES[any(PIECES.len())];
            // Repeats a character the emulator did not see last.
            if piece == "\x1b[3b" {
                continue;
            }
            original.feed(piece.as_bytes());
            copy.feed(piece.as_bytes());
            printed += piece;
            same(&copy, &original, &printed.escape_debug().to_string());
        }
    }
}

#[test]
fn what_nobody_sees_is_never_too_small_and_else_stays() {
    let size = |cols, rows| Size { cols, rows };
    let large = Size::unseen(None);
    assert!(large.cols >= 80 && large.rows >= 24);
    for has in [size(80, 24), size(200, 60)] {
        assert_eq!(Size::unseen(Some(has)), has);
    }
    for has in [size(20, 60), size(200, 5), size(45, 20)] {
        let given = Size::unseen(Some(has));
        assert!(given.cols >= has.cols.max(80) && given.rows >= has.rows.max(24));
        assert_eq!(Size::unseen(Some(given)), given, "once is enough");
    }
}
