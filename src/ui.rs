//! All rendering — the top bar, the two panes, the command line, the status bar, and
//! the help / command-output overlays. Focus is shown by colored rules on each region
//! (blue = focused, grey = blurred).

use ratatui::layout::Position;
use ratatui::prelude::*;
use ratatui::widgets::*;

use crate::app::{App, CommitView, Focus, Mode, Pane};
use crate::diff::{status_color, style_diff_line};
use crate::git::MACROS;

/// Title style for a focusable pane: cyan + bold when focused, dim otherwise.
fn title_style(focused: bool) -> Style {
    if focused {
        Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(Color::DarkGray)
    }
}

/// Style for a focus rule (the horizontal line on a pane / the command box):
/// blue when focused, grey when blurred.
fn rule_style(focused: bool) -> Style {
    Style::new().fg(if focused { Color::Cyan } else { Color::DarkGray })
}

/// One "key  description" cell for the help grid: cyan key (right-aligned), dim
/// description (left-aligned) — so cells line up into clean columns.
fn help_cell(key: &str, desc: &str) -> Vec<Span<'static>> {
    vec![
        Span::styled(format!("{key:>9} "), Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
        Span::styled(format!("{desc:<18}"), Style::new().fg(Color::DarkGray)),
    ]
}

/// Two help cells side by side, forming a two-column row.
fn help_row(a: (&str, &str), b: (&str, &str)) -> Line<'static> {
    let mut spans = help_cell(a.0, a.1);
    spans.extend(help_cell(b.0, b.1));
    Line::from(spans)
}

/// A labeled run of inline "key label" pairs (the status-bar style), dot-separated.
fn help_inline(label: &str, pairs: &[(&str, &str)]) -> Line<'static> {
    let mut spans = vec![Span::styled(format!("{label:>9} "), Style::new().fg(Color::Magenta))];
    for (i, (k, d)) in pairs.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled("· ", Style::new().fg(Color::DarkGray)));
        }
        spans.push(Span::styled(format!("{k} "), Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)));
        spans.push(Span::styled(format!("{d}  "), Style::new().fg(Color::DarkGray)));
    }
    Line::from(spans)
}

/// The help modal contents — a clean, two-column key reference.
fn help_text() -> Vec<Line<'static>> {
    let mut lines = vec![
        Line::from(Span::styled(
            "  gitt — keys",
            Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        help_row(("←/→ h/l", "focus list ⇄ diff"), ("↑/↓ j/k", "move in pane")),
        help_row(("Ctrl ←/→", "resize panes"), ("Tab", "switch view")),
        help_row(("PgUp/PgDn", "scroll diff"), ("g/G", "diff top/bottom")),
        Line::from(""),
        help_row(("p", "pull / push"), ("s", "simple ⇄ raw")),
        help_row(("e", "open in editor"), (",", "edit settings")),
        help_row(("F5", "refresh (Ctrl-r)"), ("r", "saved repos")),
        help_row((":", "command box"), ("?", "help")),
        help_row(("q", "quit"), ("", "")),
        Line::from(""),
        help_inline("commits", &[("↵", "browse files"), ("esc", "back")]),
        help_inline("repos", &[("↵", "open"), ("a", "add"), ("x", "remove"), ("esc", "back")]),
        help_inline("cmd", &[("↵", "run"), ("esc", "nav"), ("↑/↓", "history")]),
        help_inline("mouse", &[("click", "focus"), ("wheel", "scroll")]),
        Line::from(""),
        Line::from(Span::styled(
            "    macros",
            Style::new().fg(Color::Magenta).add_modifier(Modifier::BOLD),
        )),
    ];
    for (k, v) in MACROS {
        lines.push(Line::from(vec![
            Span::styled(format!("{k:>9} "), Style::new().fg(Color::Cyan)),
            Span::styled("→ git ", Style::new().fg(Color::DarkGray)),
            Span::styled(*v, Style::new().fg(Color::DarkGray)),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "    anything else → git <what you typed>",
        Style::new().fg(Color::DarkGray),
    )));
    lines
}

/// A rectangle `pct_x`% × `pct_y`% of `area`, centered — for the help modal.
fn centered_rect(pct_x: u16, pct_y: u16, area: Rect) -> Rect {
    let vertical = Layout::vertical([
        Constraint::Percentage((100 - pct_y) / 2),
        Constraint::Percentage(pct_y),
        Constraint::Percentage((100 - pct_y) / 2),
    ])
    .split(area);
    Layout::horizontal([
        Constraint::Percentage((100 - pct_x) / 2),
        Constraint::Percentage(pct_x),
        Constraint::Percentage((100 - pct_x) / 2),
    ])
    .split(vertical[1])[1]
}

/// GitHub-Desktop-style header: repo + branch, then the push/pull state and the
/// one-key sync hint.
fn render_top_bar(f: &mut Frame, area: Rect, app: &App) {
    let dim = Style::new().fg(Color::DarkGray);
    let repo = app
        .repo_root
        .rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or("—");
    let branch = if app.branch.is_empty() { "—" } else { &app.branch };
    let mut spans = vec![
        Span::styled(format!(" {repo}"), Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
        Span::styled("  ⎇ ", dim),
        Span::styled(branch.to_string(), Style::new().fg(Color::White)),
    ];
    if app.repo_ok {
        let (text, style) = if app.behind > 0 && app.ahead > 0 {
            (format!("   ↓{} ↑{}  ·  p sync", app.behind, app.ahead), Style::new().fg(Color::Yellow))
        } else if app.behind > 0 {
            (format!("   ↓{} to pull  ·  p pull", app.behind), Style::new().fg(Color::Yellow))
        } else if app.ahead > 0 {
            (format!("   ↑{} to push  ·  p push", app.ahead), Style::new().fg(Color::Green))
        } else {
            ("   ✓ up to date  ·  p fetch".to_string(), dim)
        };
        spans.push(Span::styled(text, style.add_modifier(Modifier::BOLD)));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

pub fn ui(f: &mut Frame, app: &mut App) {
    let [top_bar, body, input_area, status_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(3),
        Constraint::Length(1),
    ])
    .areas(f.area());

    render_top_bar(f, top_bar, app);

    if app.command_output.is_some() {
        // Git command/macro output takes over the body, painted on the normal
        // background (no modal) so it reads like the rest of the UI. Esc returns.
        app.body_left = Rect::new(0, 0, 0, 0);
        app.body_right = Rect::new(0, 0, 0, 0);
        let output = app.command_output.as_deref().unwrap();
        render_command_output(f, body, output, app.output_scroll);
    } else if app.repo_ok || app.mode == Mode::Repos {
        let [left, right] = Layout::horizontal([
            Constraint::Percentage(app.split_pct),
            Constraint::Percentage(100 - app.split_pct),
        ])
        .spacing(2)
        .areas(body);
        app.body_left = left;
        app.body_right = right;
        render_list(f, left, app);
        render_diff(f, right, app);
    } else {
        app.body_left = Rect::new(0, 0, 0, 0);
        app.body_right = Rect::new(0, 0, 0, 0);
        let msg = Paragraph::new(
            "\nNot inside a git repository.\n\nPress r for your saved repos, launch gitt from a repo,\nor type init in the command box.",
        )
        .alignment(Alignment::Center)
        .style(Style::new().fg(Color::DarkGray));
        f.render_widget(msg, body);
    }

    render_input(f, input_area, app);
    render_status(f, status_area, app);

    if app.help_open {
        let area = centered_rect(72, 82, f.area());
        f.render_widget(Clear, area);
        let panel = Block::new()
            .style(Style::new().bg(Color::Indexed(236)))
            .padding(Padding::symmetric(2, 1))
            .title(Span::styled(
                " help ",
                Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
            ))
            .title_bottom(Span::styled(" Esc to close ", Style::new().fg(Color::Gray)));
        f.render_widget(Paragraph::new(help_text()).block(panel), area);
    }

    if app.browse.is_some() {
        render_browser(f, app);
    }
}

fn render_list(f: &mut Frame, area: Rect, app: &mut App) {
    let focused = app.focus == Focus::Nav && app.pane == Pane::List;
    let (items, title): (Vec<ListItem>, String) = match app.mode {
        Mode::WorkingTree => (
            app.files
                .iter()
                .map(|fe| {
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("{:<2} ", fe.status), Style::new().fg(status_color(&fe.status))),
                        Span::raw(fe.path.clone()),
                    ]))
                })
                .collect(),
            format!(" Changes [{}] ", app.files.len()),
        ),
        Mode::Commits if app.commit_view == CommitView::Files => (
            app.commit_files
                .iter()
                .map(|fe| {
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("{:<2} ", fe.status), Style::new().fg(status_color(&fe.status))),
                        Span::raw(fe.path.clone()),
                    ]))
                })
                .collect(),
            app.commit_state
                .selected()
                .and_then(|i| app.commits.get(i))
                .map(|c| format!(" {} ", c.subject))
                .unwrap_or_else(|| " files ".into()),
        ),
        Mode::Commits => (
            app.commits
                .iter()
                .map(|c| {
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("{} ", c.short), Style::new().fg(Color::Yellow)),
                        Span::raw(c.subject.clone()),
                        Span::styled(format!("  · {}", c.age), Style::new().fg(Color::DarkGray)),
                    ]))
                })
                .collect(),
            format!(" Commits [{}] ", app.commits.len()),
        ),
        Mode::Repos => (
            app.repos
                .iter()
                .map(|path| {
                    let current = *path == app.repo_root;
                    let name = path
                        .rsplit(['/', '\\'])
                        .find(|s| !s.is_empty())
                        .unwrap_or(path.as_str());
                    ListItem::new(Line::from(vec![
                        Span::styled(
                            if current { "● " } else { "  " },
                            Style::new().fg(Color::Green),
                        ),
                        Span::raw(name.to_string()),
                        Span::styled(format!("  {path}"), Style::new().fg(Color::DarkGray)),
                    ]))
                })
                .collect(),
            format!(" Repos [{}] ", app.repos.len()),
        ),
    };

    let list = List::new(items)
        .block(
            Block::new()
                .borders(Borders::TOP)
                .border_style(rule_style(focused))
                .title(Span::styled(title, title_style(focused))),
        )
        .highlight_style(Style::new().bg(Color::Indexed(238)).add_modifier(Modifier::BOLD))
        .highlight_symbol("❯ ");
    let state = match app.mode {
        Mode::WorkingTree => &mut app.file_state,
        Mode::Commits if app.commit_view == CommitView::Files => &mut app.commit_file_state,
        Mode::Commits => &mut app.commit_state,
        Mode::Repos => &mut app.repo_state,
    };
    f.render_stateful_widget(list, area, state);
}

fn render_diff(f: &mut Frame, area: Rect, app: &mut App) {
    let title = match app.mode {
        Mode::WorkingTree => app
            .file_state
            .selected()
            .and_then(|i| app.files.get(i))
            .map(|fe| format!(" {} ", fe.path))
            .unwrap_or_else(|| " diff ".into()),
        Mode::Commits if app.commit_view == CommitView::Files => app
            .commit_file_state
            .selected()
            .and_then(|i| app.commit_files.get(i))
            .map(|fe| format!(" {} ", fe.path))
            .unwrap_or_else(|| " diff ".into()),
        Mode::Commits => app
            .commit_state
            .selected()
            .and_then(|i| app.commits.get(i))
            .map(|c| format!(" {} · {} ", c.short, c.subject))
            .unwrap_or_else(|| " diff ".into()),
        Mode::Repos => " saved repos ".into(),
    };
    let focused = app.focus == Focus::Nav && app.pane == Pane::Diff;
    let inner_h = area.height.saturating_sub(1) as usize; // minus the top rule row
    let total = app.diff_rows.len();
    let start = (app.diff_scroll as usize).min(total);
    let end = (start + inner_h).min(total).min(app.diff_cache.len());

    // Highlight each visible row at most once, ever, into a per-row cache. Scrolling then
    // re-renders from cheap clones instead of re-highlighting every frame — so a multi-
    // thousand-line diff stays smooth (only a newly revealed row pays to highlight).
    for i in start..end {
        if app.diff_cache[i].is_none() {
            let line = app.diff_rows[i].to_line(&app.syntax_set, &app.theme);
            app.diff_cache[i] = Some(line);
        }
    }
    let visible: Vec<Line> = (start..end)
        .map(|i| {
            let mut line = app.diff_cache[i].as_ref().unwrap().clone();
            let cursor = i == app.diff_cursor;
            let mark = if cursor { "▸" } else { " " };
            line.spans.insert(0, Span::styled(mark, Style::new().fg(Color::Cyan)));
            if cursor {
                // Current-line highlight: a gray wash across the whole row. Override any
                // per-span background (e.g. the +/- tint) and pad to the pane width.
                let hl = Color::Indexed(238);
                for span in &mut line.spans {
                    span.style = span.style.bg(hl);
                }
                let pad = (area.width as usize).saturating_sub(line.width());
                if pad > 0 {
                    line.spans.push(Span::styled(" ".repeat(pad), Style::new().bg(hl)));
                }
            }
            line
        })
        .collect();
    let para = Paragraph::new(visible).block(
        Block::new()
            .borders(Borders::TOP)
            .border_style(rule_style(focused))
            .title(Span::styled(title, title_style(focused))),
    );
    f.render_widget(para, area);
}

/// Git command/macro output, painted into the body on the normal background (no modal)
/// so it reads like the panes: a cyan top rule + title, and Esc to return. `style_diff_line`
/// keeps the familiar +/- coloring for `status`/`log`-style output.
fn render_command_output(f: &mut Frame, area: Rect, output: &str, scroll: u16) {
    let lines: Vec<Line> = output
        .split('\n')
        .map(|l| style_diff_line(l.trim_end_matches('\r')))
        .collect();
    let block = Block::new()
        .borders(Borders::TOP)
        .border_style(Style::new().fg(Color::Cyan))
        .padding(Padding::horizontal(1))
        .title(Span::styled(
            " git output ",
            Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        ));
    f.render_widget(Paragraph::new(lines).block(block).scroll((scroll, 0)), area);
}

fn render_input(f: &mut Frame, area: Rect, app: &App) {
    let cyan = Style::new().fg(Color::Cyan);
    let dim = Style::new().fg(Color::DarkGray);
    // Accept input only when the box is focused AND no output overlay is showing —
    // otherwise the box reads as idle while the output (which owns the keyboard) is up.
    let typing = app.focus == Focus::Command && app.command_output.is_none();
    // (spans, columns before the cursor, whether we're accepting input)
    let (spans, prefix_cols, active) = if typing {
        (
            vec![
                Span::styled(" ❯ ", cyan),
                Span::styled("git ", dim),
                Span::raw(app.input.as_str()),
            ],
            7u16,
            true,
        )
    } else {
        (
            vec![
                Span::styled(" : ", dim),
                Span::styled("command", dim),
                Span::styled("    ? ", dim),
                Span::styled("help", dim),
            ],
            0u16,
            false,
        )
    };
    let block = Block::new()
        .borders(Borders::TOP | Borders::BOTTOM)
        .border_style(rule_style(active));
    f.render_widget(Paragraph::new(Line::from(spans)).block(block), area);
    if active {
        let x = area.x + prefix_cols + app.input.chars().count() as u16;
        let max_x = area.x + area.width.saturating_sub(1);
        f.set_cursor_position(Position::new(x.min(max_x), area.y + 1));
    }
}

fn render_status(f: &mut Frame, area: Rect, app: &App) {
    let dim = Style::new().fg(Color::DarkGray);
    let key = Style::new().fg(Color::Cyan);
    // While git output owns the body, the status bar carries its return/scroll hints.
    if app.command_output.is_some() {
        let spans = vec![
            Span::styled(" git output", Style::new().fg(Color::Magenta)),
            Span::styled("  ·  ", dim),
            Span::styled("esc", key),
            Span::styled(" return   ", dim),
            Span::styled("↑↓ / PgUp PgDn", key),
            Span::styled(" scroll   ", dim),
            Span::styled("g", key),
            Span::styled(" top", dim),
        ];
        f.render_widget(Paragraph::new(Line::from(spans)), area);
        return;
    }
    let mode = match app.mode {
        Mode::WorkingTree => "working tree",
        Mode::Commits => "commits",
        Mode::Repos => "repos",
    };
    let mut spans = vec![
        Span::styled(format!(" {mode}"), Style::new().fg(Color::Magenta)),
        Span::styled("  ·  ", dim),
    ];
    if app.mode == Mode::Repos {
        // Spell out the repo actions in-context.
        for (k, label) in [("↵", " open   "), ("a", " add   "), ("x", " remove   "), ("esc", " back")] {
            spans.push(Span::styled(k, key));
            spans.push(Span::styled(label, dim));
        }
    } else if app.mode == Mode::Commits && app.commit_view == CommitView::Files {
        spans.push(Span::styled("↑↓", key));
        spans.push(Span::styled(" files   ", dim));
        spans.push(Span::styled("esc", key));
        spans.push(Span::styled(" back to commits", dim));
    } else if app.mode == Mode::Commits {
        spans.push(Span::styled("↵", key));
        spans.push(Span::styled(" browse this commit's files", dim));
    } else {
        spans.push(Span::styled(format!("{} changes", app.files.len()), dim));
        spans.push(Span::styled("  ·  ", dim));
        spans.push(Span::styled(app.status_msg.clone(), dim));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// The "add repo" file browser modal: a directory listing with git repos flagged.
fn render_browser(f: &mut Frame, app: &mut App) {
    if app.browse.is_none() {
        return;
    }
    let area = centered_rect(58, 72, f.area());
    f.render_widget(Clear, area);
    let block = Block::new()
        .style(Style::new().bg(Color::Indexed(235)))
        .padding(Padding::symmetric(2, 1))
        .title(Span::styled(
            " add a repo ",
            Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        ))
        .title_bottom(Span::styled(
            " ↑↓ select · →/Enter open · ← up · Esc cancel ",
            Style::new().fg(Color::Gray),
        ));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let [path_area, list_area] =
        Layout::vertical([Constraint::Length(2), Constraint::Min(0)]).areas(inner);
    app.browse_area = list_area;

    let browser = app.browse.as_ref().unwrap();
    let dir_line = Line::from(Span::styled(
        browser.dir.to_string_lossy().into_owned(),
        Style::new().fg(Color::DarkGray),
    ));
    let items: Vec<ListItem> = browser
        .entries
        .iter()
        .map(|e| {
            let (icon, color) = if e.is_up {
                ("⮤  ", Color::DarkGray)
            } else if e.is_repo {
                ("●  ", Color::Green)
            } else {
                ("▸  ", Color::Blue)
            };
            let mut spans = vec![Span::styled(icon, Style::new().fg(color)), Span::raw(e.name.clone())];
            if e.is_repo {
                spans.push(Span::styled("  git repo", Style::new().fg(Color::DarkGray)));
            }
            ListItem::new(Line::from(spans))
        })
        .collect();

    f.render_widget(Paragraph::new(dir_line), path_area);
    let list = List::new(items)
        .highlight_style(Style::new().bg(Color::Indexed(238)).add_modifier(Modifier::BOLD));
    let state = &mut app.browse.as_mut().unwrap().state;
    f.render_stateful_widget(list, list_area, state);
}
