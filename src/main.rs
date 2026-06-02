//! gitt — a terminal UI for reviewing git changes and commits.
//!
//! Three views:
//!   * Working tree — changed files on the left, the file's diff on the right.
//!   * Commits      — recent commits on the left, the commit's diff on the right.
//!   * Repos (press `r`) — switch between repos you've saved; Enter opens one.
//! Tab toggles Working tree ⇄ Commits.
//!
//! A command box at the bottom wraps `git`: press `:`, type a subcommand without the
//! `git` prefix (e.g. `checkout main`), Enter to run, Esc to go back. `?` for help.
//!
//! v1 shells out to the `git` binary rather than linking libgit2: it compiles with no
//! C toolchain and `git diff`/`git show` already emit exactly the text we render.
//!
//! Module map:
//!   * `git`      — shelling out to git, OS/editor launching, the git data types
//!   * `settings` — the JSON settings file (saved repos · diff style · editor)
//!   * `diff`     — diff parsing + Monokai/syntect highlighting (lazy, per visible row)
//!   * `ui`       — all rendering
//!   * `app`      — `App` state, the view/focus enums, and key/mouse handling

mod app;
mod diff;
mod git;
mod settings;
mod ui;

use std::io;

use anyhow::Result;
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
};
use ratatui::DefaultTerminal;

use app::{handle_key, handle_mouse, App};

fn run(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    while !app.should_quit {
        terminal.draw(|f| ui::ui(f, app))?;
        // Blocking read: redraws only on input, mouse, or resize — no busy loop.
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                // Ctrl-C always quits — raw mode means the terminal won't do it for us.
                if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                    app.should_quit = true;
                } else {
                    handle_key(app, key);
                }
            }
            Event::Mouse(me) => handle_mouse(app, me),
            _ => {}
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut app = App::new();
    let mut terminal = ratatui::init();
    let _ = ratatui::crossterm::execute!(io::stdout(), EnableMouseCapture);
    let result = run(&mut terminal, &mut app);
    let _ = ratatui::crossterm::execute!(io::stdout(), DisableMouseCapture);
    ratatui::restore();
    result
}
