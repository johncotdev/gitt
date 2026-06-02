//! Diff parsing + Monokai/syntect highlighting. A diff parses into cheap `DiffRow`s on
//! selection; highlighting is deferred to render time (only the visible window), so it
//! stays fast for diffs of any size.

use std::str::FromStr;

use ratatui::prelude::*;
use syntect::easy::HighlightLines;
use syntect::highlighting::{
    Color as SynColor, FontStyle as SynFontStyle, ScopeSelectors, StyleModifier, Theme, ThemeItem,
    ThemeSettings,
};
use syntect::parsing::{SyntaxReference, SyntaxSet};

/// Color for a `git status` code letter.
pub fn status_color(code: &str) -> Color {
    match code.chars().next().unwrap_or(' ') {
        '?' => Color::Gray,
        'A' => Color::Green,
        'M' => Color::Yellow,
        'D' => Color::Red,
        'R' => Color::Magenta,
        _ => Color::White,
    }
}

/// Flat styling for a raw diff/command line (no syntax highlighting).
pub fn style_diff_line(raw: &str) -> Line<'static> {
    let style = if raw.starts_with("diff --git")
        || raw.starts_with("index ")
        || raw.starts_with("+++ ")
        || raw.starts_with("--- ")
        || raw.starts_with("new file")
        || raw.starts_with("deleted file")
        || raw.starts_with("rename ")
        || raw.starts_with("similarity ")
        || raw.starts_with("old mode")
        || raw.starts_with("new mode")
    {
        Style::new().fg(Color::White).add_modifier(Modifier::BOLD)
    } else if raw.starts_with("@@") {
        Style::new().fg(Color::Cyan)
    } else if raw.starts_with("commit ") {
        Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else if raw.starts_with('+') {
        Style::new().fg(Color::Green)
    } else if raw.starts_with('-') {
        Style::new().fg(Color::Red)
    } else {
        Style::new()
    };
    Line::from(Span::styled(raw.to_string(), style))
}

/// A hand-built Monokai theme (the canonical palette) so we can syntax-highlight
/// without shipping a .tmTheme asset. Tweak the colors here to taste.
pub fn monokai_theme() -> Theme {
    fn rgb(r: u8, g: u8, b: u8) -> SynColor {
        SynColor { r, g, b, a: 0xFF }
    }
    fn item(scope: &str, fg: SynColor, font: SynFontStyle) -> ThemeItem {
        ThemeItem {
            scope: ScopeSelectors::from_str(scope).unwrap(),
            style: StyleModifier { foreground: Some(fg), background: None, font_style: Some(font) },
        }
    }
    let mut settings = ThemeSettings::default();
    settings.foreground = Some(rgb(0xF8, 0xF8, 0xF2));
    settings.background = Some(rgb(0x27, 0x28, 0x22));
    Theme {
        name: Some("Monokai (gitt)".into()),
        author: None,
        settings,
        scopes: vec![
            item("comment", rgb(0x75, 0x71, 0x5E), SynFontStyle::empty()),
            item("string", rgb(0xE6, 0xDB, 0x74), SynFontStyle::empty()),
            item("constant.numeric", rgb(0xAE, 0x81, 0xFF), SynFontStyle::empty()),
            item(
                "constant.language, constant.character, constant.other",
                rgb(0xAE, 0x81, 0xFF),
                SynFontStyle::empty(),
            ),
            item(
                "keyword, storage.modifier, keyword.operator",
                rgb(0xF9, 0x26, 0x72),
                SynFontStyle::empty(),
            ),
            item("storage.type", rgb(0x66, 0xD9, 0xEF), SynFontStyle::ITALIC),
            item(
                "entity.name.function, support.function",
                rgb(0xA6, 0xE2, 0x2E),
                SynFontStyle::empty(),
            ),
            item(
                "entity.name.type, entity.name.class, support.type, support.class",
                rgb(0x66, 0xD9, 0xEF),
                SynFontStyle::ITALIC,
            ),
            item("variable.parameter", rgb(0xFD, 0x97, 0x1F), SynFontStyle::ITALIC),
            item("entity.other.attribute-name", rgb(0xA6, 0xE2, 0x2E), SynFontStyle::empty()),
        ],
    }
}

/// The file extension from a `+++ b/<path>` or `diff --git … b/<path>` header,
/// used to look up the syntax lazily at render time.
fn ext_of(header_path: &str) -> Option<String> {
    let path = header_path.trim();
    if path == "/dev/null" {
        return None;
    }
    let path = path.strip_prefix("b/").unwrap_or(path);
    std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_string())
}

/// Diff metadata / header lines that keep their plain styling (no code highlight).
fn is_diff_meta(l: &str) -> bool {
    l.starts_with("diff --git")
        || l.starts_with("index ")
        || l.starts_with("+++ ")
        || l.starts_with("--- ")
        || l.starts_with("new file")
        || l.starts_with("deleted file")
        || l.starts_with("rename ")
        || l.starts_with("similarity ")
        || l.starts_with("old mode")
        || l.starts_with("new mode")
        || l.starts_with("@@")
        || l.starts_with("commit ")
}

/// One parsed row of a diff, ready to render. Code rows defer syntax highlighting to
/// render time so only the visible window is ever highlighted (cheap for huge diffs).
pub enum DiffRow {
    /// A pre-styled, non-code line (file header, hunk separator, commit/meta, log).
    Plain(Line<'static>),
    /// A code line; highlighted lazily by `to_line`.
    Code {
        gutter: Option<usize>, // line number for the simple view; None = raw view
        marker: char,          // '+', '-', or ' '
        code: String,
        ext: Option<String>, // file extension, for syntax lookup
    },
}

impl DiffRow {
    pub fn to_line(&self, ss: &SyntaxSet, theme: &Theme) -> Line<'static> {
        match self {
            DiffRow::Plain(line) => line.clone(),
            DiffRow::Code { gutter, marker, code, ext } => {
                let syntax = ext.as_deref().and_then(|e| ss.find_syntax_by_extension(e));
                match gutter {
                    Some(n) => simple_line(*n, *marker, code, syntax, ss, theme),
                    None => highlight_code_line(*marker, code, syntax, ss, theme),
                }
            }
        }
    }
}

/// Plain (un-highlighted) rows — for command/log output that isn't a diff.
pub fn build_plain_rows(text: &str) -> Vec<DiffRow> {
    text.split('\n')
        .map(|l| DiffRow::Plain(style_diff_line(l.trim_end_matches('\r'))))
        .collect()
}

/// Parse a diff for the raw view: git decoration kept (styled), code rows deferred.
pub fn build_raw_rows(text: &str) -> Vec<DiffRow> {
    let mut out = Vec::new();
    let mut ext: Option<String> = None;
    for raw in text.split('\n').map(|l| l.trim_end_matches('\r')) {
        if let Some(path) = raw.strip_prefix("+++ ") {
            ext = ext_of(path);
            out.push(DiffRow::Plain(style_diff_line(raw)));
        } else if is_diff_meta(raw) {
            out.push(DiffRow::Plain(style_diff_line(raw)));
        } else if let Some(code) = raw.strip_prefix('+') {
            out.push(DiffRow::Code { gutter: None, marker: '+', code: code.to_string(), ext: ext.clone() });
        } else if let Some(code) = raw.strip_prefix('-') {
            out.push(DiffRow::Code { gutter: None, marker: '-', code: code.to_string(), ext: ext.clone() });
        } else if let Some(code) = raw.strip_prefix(' ') {
            out.push(DiffRow::Code { gutter: None, marker: ' ', code: code.to_string(), ext: ext.clone() });
        } else {
            out.push(DiffRow::Plain(style_diff_line(raw)));
        }
    }
    out
}

/// Highlight one diff content line (raw view): a colored prefix glyph (+/-/space)
/// then the code highlighted with `syntax`, over a faint add/remove background tint.
fn highlight_code_line(
    prefix: char,
    code: &str,
    syntax: Option<&SyntaxReference>,
    ss: &SyntaxSet,
    theme: &Theme,
) -> Line<'static> {
    let (prefix_color, tint) = match prefix {
        '+' => (Color::Green, Some(Color::Rgb(20, 40, 20))),
        '-' => (Color::Red, Some(Color::Rgb(45, 22, 22))),
        _ => (Color::DarkGray, None),
    };
    // Without a known language, keep the simple flat coloring.
    if syntax.is_none() {
        return style_diff_line(&format!("{prefix}{code}"));
    }
    let prefix_style = match tint {
        Some(bg) => Style::new().fg(prefix_color).bg(bg),
        None => Style::new().fg(prefix_color),
    };
    let mut spans = vec![Span::styled(prefix.to_string(), prefix_style)];
    spans.extend(code_spans(code, syntax, ss, theme, tint));
    Line::from(spans)
}

/// Syntax-highlight `code` into spans with an optional background tint. Falls back to
/// a single plain (tinted) span when there's no syntax or highlighting fails.
fn code_spans(
    code: &str,
    syntax: Option<&SyntaxReference>,
    ss: &SyntaxSet,
    theme: &Theme,
    tint: Option<Color>,
) -> Vec<Span<'static>> {
    let tinted = |mut s: Style| {
        if let Some(bg) = tint {
            s = s.bg(bg);
        }
        s
    };
    let Some(syntax) = syntax else {
        return vec![Span::styled(code.to_string(), tinted(Style::new()))];
    };
    match HighlightLines::new(syntax, theme).highlight_line(code, ss) {
        Ok(ranges) => ranges
            .into_iter()
            .map(|(st, piece)| {
                let fg = Color::Rgb(st.foreground.r, st.foreground.g, st.foreground.b);
                let mut style = tinted(Style::new().fg(fg));
                if st.font_style.contains(SynFontStyle::BOLD) {
                    style = style.add_modifier(Modifier::BOLD);
                }
                if st.font_style.contains(SynFontStyle::ITALIC) {
                    style = style.add_modifier(Modifier::ITALIC);
                }
                if st.font_style.contains(SynFontStyle::UNDERLINE) {
                    style = style.add_modifier(Modifier::UNDERLINED);
                }
                Span::styled(piece.to_string(), style)
            })
            .collect(),
        Err(_) => vec![Span::styled(code.to_string(), tinted(Style::new()))],
    }
}

/// Parse the old/new starting line numbers from a `@@ -old,n +new,m @@` hunk header.
fn parse_hunk_header(line: &str) -> Option<(usize, usize)> {
    let rest = line.strip_prefix("@@ -")?;
    let (old_part, after) = rest.split_once(" +")?;
    let new_part = after.split_once(" @@").map(|(a, _)| a).unwrap_or(after);
    let old_start = old_part.split(',').next()?.parse().ok()?;
    let new_start = new_part.split(',').next()?.parse().ok()?;
    Some((old_start, new_start))
}

/// One line in the simple view: a line-number gutter, a +/- margin, then the code.
fn simple_line(
    line_no: usize,
    marker: char,
    code: &str,
    syntax: Option<&SyntaxReference>,
    ss: &SyntaxSet,
    theme: &Theme,
) -> Line<'static> {
    let (marker_color, tint) = match marker {
        '+' => (Color::Green, Some(Color::Rgb(20, 40, 20))),
        '-' => (Color::Red, Some(Color::Rgb(45, 22, 22))),
        _ => (Color::DarkGray, None),
    };
    let tinted = |mut s: Style| {
        if let Some(bg) = tint {
            s = s.bg(bg);
        }
        s
    };
    let mut spans = vec![
        Span::styled(format!("{line_no:>4} "), tinted(Style::new().fg(Color::DarkGray))),
        Span::styled(format!("{marker} "), tinted(Style::new().fg(marker_color))),
    ];
    spans.extend(code_spans(code, syntax, ss, theme, tint));
    Line::from(spans)
}

/// Parse a diff for the clean "simple" view — line-number gutter, +/- margin, syntax
/// highlighting — with the diff --git / index / @@ decoration stripped.
pub fn build_simple_rows(text: &str, file_headers: bool) -> Vec<DiffRow> {
    let mut out: Vec<DiffRow> = Vec::new();
    let mut ext: Option<String> = None;
    let (mut old_ln, mut new_ln) = (0usize, 0usize);
    let mut in_hunk = false;
    let mut seen_hunk = false;

    for raw in text.split('\n').map(|l| l.trim_end_matches('\r')) {
        if let Some(rest) = raw.strip_prefix("diff --git ") {
            // Remember the syntax for this file's lines. Show a per-file header only
            // when asked (multi-file commit diffs); in working-tree mode the pane title
            // already names the single file, so a header there would just repeat it.
            let path = rest.split_once(" b/").map(|(_, b)| b).unwrap_or(rest);
            ext = ext_of(path);
            in_hunk = false;
            seen_hunk = false;
            if file_headers {
                if !out.is_empty() {
                    out.push(DiffRow::Plain(Line::from("")));
                }
                out.push(DiffRow::Plain(Line::from(Span::styled(
                    format!("▌ {path}"),
                    Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
                ))));
            }
            continue;
        }
        if raw.starts_with("index ")
            || raw.starts_with("+++ ")
            || raw.starts_with("--- ")
            || raw.starts_with("new file")
            || raw.starts_with("deleted file")
            || raw.starts_with("rename ")
            || raw.starts_with("similarity ")
            || raw.starts_with("old mode")
            || raw.starts_with("new mode")
        {
            continue; // drop git decoration
        }
        if let Some((o, n)) = parse_hunk_header(raw) {
            old_ln = o;
            new_ln = n;
            in_hunk = true;
            if seen_hunk {
                out.push(DiffRow::Plain(Line::from(Span::styled(
                    "  ⋮",
                    Style::new().fg(Color::DarkGray),
                ))));
            }
            seen_hunk = true;
            continue;
        }
        if !in_hunk {
            // Preamble (commit header, message, --stat from `git show`): keep as-is.
            out.push(DiffRow::Plain(style_diff_line(raw)));
            continue;
        }
        if let Some(code) = raw.strip_prefix('+') {
            out.push(DiffRow::Code { gutter: Some(new_ln), marker: '+', code: code.to_string(), ext: ext.clone() });
            new_ln += 1;
        } else if let Some(code) = raw.strip_prefix('-') {
            out.push(DiffRow::Code { gutter: Some(old_ln), marker: '-', code: code.to_string(), ext: ext.clone() });
            old_ln += 1;
        } else if let Some(code) = raw.strip_prefix(' ') {
            out.push(DiffRow::Code { gutter: Some(new_ln), marker: ' ', code: code.to_string(), ext: ext.clone() });
            old_ln += 1;
            new_ln += 1;
        } else if !raw.is_empty() {
            // e.g. "\ No newline at end of file"
            out.push(DiffRow::Plain(Line::from(Span::styled(
                format!("      {raw}"),
                Style::new().fg(Color::DarkGray),
            ))));
        }
    }
    if out.is_empty() {
        out.push(DiffRow::Plain(Line::from("(no changes)")));
    }
    out
}
