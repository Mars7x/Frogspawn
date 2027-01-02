//! Checks that Frogspawn's views compose Skaera's widgets and draw no controls
//! of their own (the "nothing custom" rule: "Built from widgets" in Skaera's
//! docs/hig.md). It finds, in the app's code:
//!
//! - a raw fill that answers hover or a press (`press_fill`, `hover_fill`,
//!   `rimmed_*`): a hand-built button or row
//! - a hover or press look given by hand (`.hover(|`, `.active(|`)
//! - a scroll area put together by hand (`.overflow_y_scroll(`,
//!   `.track_scroll(`): Skaera's `ScrolledWindow` has the shared scroll bar and
//!   the shadows
//! - painting on a canvas (`canvas(`)
//! - a rounded box with a fill of its own (`.rounded*` and `.bg(` on one
//!   element): a hand-built pill, badge, button or card
//! - a header's or footer's shadow placed by hand, or a gradient of its own:
//!   every page, pane and dialog casts its shadows from Skaera's `ToolbarView`
//!
//! Each is allowed only for drawing that is truly Frogspawn's own, marked
//! within the few lines above it with one of the [`KINDS`] and why:
//!
//! ```text
//! // nothing-custom: <kind>, <why>
//! ```

use std::fs;
use std::path::Path;

/// What no widget can draw.
const KINDS: [&str; 5] = [
    "project-art",
    "skin-model",
    // The picture of a block an installation is shown as, large or on its
    // card, with the shade its name is read by.
    "block",
    // What the running game draws.
    "game",
    // What a world has to say of whoever plays it: a large number, and
    // pictures of the game's on tiles, with nothing to press.
    "number",
];
const MARK: &str = "nothing-custom:";
/// How many lines away what belongs to something can be.
const NEAR: usize = 12;

/// Whether `line` calls something whose name starts with `start` and goes on
/// in small letters, numbers and lines.
fn calls_any(line: &str, start: &str) -> bool {
    let more = |c: char| c == '_' || c.is_ascii_lowercase() || c.is_ascii_digit();
    let mut found = line.match_indices(start);
    found.any(|(at, _)| {
        let rest = line[at + start.len()..].trim_start_matches(more);
        rest.trim_start().starts_with('(')
    })
}

/// Whether `line` calls one of `names`.
fn calls(line: &str, names: &[&str]) -> bool {
    names.iter().any(|name| {
        let mut found = line.match_indices(name);
        found.any(|(at, _)| line[at + name.len()..].trim_start().starts_with('('))
    })
}

fn has(line: &str, parts: &[&str]) -> bool {
    parts.iter().any(|part| line.contains(part))
}

fn ends(line: &str) -> bool {
    line.trim_end().ends_with(';')
}

/// What's kept by a `let` in `line`.
fn kept(line: &str) -> Option<&str> {
    let (_, rest) = line.rsplit_once("let ")?;
    let (name, _) = rest.split_once(" = ")?;
    let plain = |c: char| c == '_' || c.is_ascii_lowercase();
    (!name.is_empty() && name.chars().all(plain)).then_some(name)
}

/// Whether the element that's rounded in line `at` has a fill as well.
fn is_filled(lines: &[&str], at: usize) -> bool {
    // Back to where it starts, and on to where its children or the next
    // element do.
    let starts = ["div()", "img(", ".child(", ".children("];
    let before = (at.saturating_sub(NEAR)..at).rev();
    let from = before
        .take_while(|line| !has(lines[*line], &starts) && !ends(lines[*line]))
        .last()
        .unwrap_or(at);
    let mut to = at;
    while !ends(lines[to]) && to < at + NEAR && to + 1 < lines.len() {
        let next = lines[to + 1];
        if has(next, &["div()", ".child(", ".children("]) || next.trim_start().starts_with('}') {
            break;
        }
        to += 1;
    }
    let mut own = lines[from.saturating_sub(1)..=to].iter();
    if own.any(|line| has(line, &[".bg(", ".backdrop_blur("])) {
        return true;
    }
    // Kept in a `let` and filled after.
    let mut name = None;
    for line in (at.saturating_sub(NEAR)..=at).rev() {
        name = kept(lines[line]);
        if name.is_some() || (line < at && ends(lines[line])) {
            break;
        }
    }
    name.is_some_and(|name| {
        let mut after = (to + 1)..lines.len().min(to + 16);
        after.any(|line| {
            let next = lines.get(line + 1);
            let alone = lines[line]
                .trim_end()
                .strip_suffix(name)
                .is_some_and(|rest| !rest.ends_with(|c: char| c == '_' || c.is_ascii_lowercase()));
            lines[line].contains(&format!("{name}.bg("))
                || alone && next.is_some_and(|next| next.trim_start().starts_with(".bg("))
        })
    })
}

/// What's wrong with line `at`, if anything is.
fn fault(lines: &[&str], at: usize) -> Option<&'static str> {
    let line = lines[at];
    // Comments say what code does.
    if line.trim_start().starts_with("//") {
        return None;
    }
    let shadows = [
        "header_shadow",
        "footer_shadow",
        "scroll_shadow",
        "linear_gradient",
    ];
    let scrolls = [
        ".overflow_scroll(",
        ".overflow_x_scroll(",
        ".overflow_y_scroll(",
        ".track_scroll(",
    ];
    if calls(line, &["press_fill", "hover_fill"]) || calls_any(line, "rimmed_") {
        Some("a raw hover or press fill: use a widget (Button, a row, ListView)")
    } else if has(line, &[".hover(|", ".active(|"]) {
        Some("a hover or press look by hand: use a widget (Button, a row, GridView)")
    } else if has(line, &scrolls) {
        Some("a scroll area by hand: use Skaera's ScrolledWindow")
    } else if calls(line, &["canvas"]) {
        Some("painting on a canvas: use a widget")
    } else if calls(line, &shadows) {
        Some("a shadow placed by hand: cast it from Skaera's ToolbarView")
    } else if calls_any(line, ".rounded") && is_filled(lines, at) {
        Some(
            "a rounded box with a fill of its own: use a widget (Button, Tag, Badge, Avatar, a row)",
        )
    } else {
        None
    }
}

/// What's drawn by hand in `text` without a mark that allows it.
fn faults(file: &str, text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let found = (0..lines.len()).filter_map(|at| {
        let line = lines[at].trim_start();
        if !line.starts_with("//")
            && (line.contains("PointingHand") || calls(line, &[".cursor_pointer"]))
        {
            return Some(format!(
                "{file}:{}: keep the arrow over clickable content",
                at + 1
            ));
        }
        let fault = fault(&lines, at)?;
        let mut near = (at.saturating_sub(NEAR)..=at).rev();
        let mark = near.find_map(|line| lines[line].split_once(MARK));
        let kind = mark.map(|(_, said)| said.split([' ', ',']).find(|word| !word.is_empty()));
        match kind.map(Option::unwrap_or_default) {
            Some(kind) if KINDS.contains(&kind) => None,
            Some(kind) => Some(format!("{file}:{}: “{kind}” isn’t a kind", at + 1)),
            None => Some(format!("{file}:{}: {fault}\n    {}", at + 1, lines[at])),
        }
    });
    found.collect()
}

fn look(folder: &Path, found: &mut Vec<String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap();
        if path.is_dir() {
            look(&path, found);
        } else if path.extension().is_some_and(|kind| kind == "rs")
            && name != "tests.rs"
            && name != "by_hand.rs"
        {
            let text = fs::read_to_string(&path).unwrap();
            found.extend(faults(&path.display().to_string(), &text));
        }
    }
}

#[test]
fn nothing_is_drawn_by_hand() {
    let mut found = Vec::new();
    look(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut found,
    );
    found.sort();
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn what_is_drawn_by_hand_is_found() {
    let is_found = |text: &str| !faults("a.rs", text).is_empty();
    for text in [
        "style.rimmed_card(x)",
        "button.cursor_pointer()",
        "// nothing-custom: game, still clickable\ndiv().cursor(CursorStyle::PointingHand)",
        "div().hover(|it| it)",
        "div().overflow_y_scroll()",
        "canvas (|| {})",
        "linear_gradient(1)",
        "div()\n    .rounded_full()\n    .p_2()\n    .bg(red)",
        "div()\n    .bg(red)\n    .rounded(px(4.))",
        "let pill = div().rounded(px(4.));\npill.bg(red)",
        "let pill = div().rounded(px(4.));\nlet pill = pill\n    .bg(red);",
        "// nothing-custom: button, it's nicer\ncanvas()",
    ] {
        assert!(is_found(text), "{text}");
    }
    for text in [
        "// canvas() paints",
        "// nothing-custom: game, it draws itself\ncanvas()",
        "div().rounded(px(4.))\n    .child(div().bg(red))",
        "div().bg(red)",
        "Button::new(1).on_hover(it)",
    ] {
        assert!(!is_found(text), "{text}");
    }
}
