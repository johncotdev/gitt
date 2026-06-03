//! Application state, the view/focus enums, and key/mouse handling. `App` methods
//! mutate state and may call the `git`/`diff`/`settings` helpers; rendering lives in
//! `ui`, which reads `App`'s `pub(crate)` fields.

use std::path::{Path, PathBuf};

use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::widgets::ListState;
use syntect::highlighting::Theme;
use syntect::parsing::SyntaxSet;

use crate::diff::{build_plain_rows, build_raw_rows, build_simple_rows, monokai_theme, DiffRow};
use crate::git::{
    detect_repo_root, diff_for_file, expand_macro, git, git_ahead_behind, git_commit_files,
    git_in_repo, git_log, git_status, open_path, run_git_command, Commit, FileEntry,
};
use crate::settings::{load_settings, save_settings, settings_path};

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    WorkingTree,
    Commits,
    Repos,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Focus {
    Nav,
    Command,
}

/// Which side of the body has keyboard focus while in `Focus::Nav`.
#[derive(Clone, Copy, PartialEq)]
pub enum Pane {
    List,
    Diff,
}

/// In Commits mode: the commit list, or the changed files of one drilled-into commit.
#[derive(Clone, Copy, PartialEq)]
pub enum CommitView {
    List,
    Files,
}

/// A directory entry in the repo browser.
pub struct BrowseEntry {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) is_repo: bool,
    pub(crate) is_up: bool,
}

/// State for the "add repo" file-browser modal.
pub struct Browser {
    pub(crate) dir: PathBuf,
    pub(crate) entries: Vec<BrowseEntry>,
    pub(crate) state: ListState,
}

pub struct App {
    pub(crate) mode: Mode,
    pub(crate) focus: Focus,
    pub(crate) pane: Pane,
    pub(crate) files: Vec<FileEntry>,
    pub(crate) commits: Vec<Commit>,
    pub(crate) file_state: ListState,
    pub(crate) commit_state: ListState,
    pub(crate) commit_view: CommitView,
    pub(crate) commit_files: Vec<FileEntry>,
    pub(crate) commit_file_state: ListState,
    pub(crate) commit_hash: String,
    pub(crate) diff_rows: Vec<DiffRow>,
    pub(crate) diff_cache: Vec<Option<Line<'static>>>,
    pub(crate) diff_scroll: u16,
    pub(crate) diff_cursor: usize,
    pub(crate) input: String,
    pub(crate) history: Vec<String>,
    pub(crate) history_idx: Option<usize>,
    pub(crate) branch: String,
    pub(crate) ahead: i32,
    pub(crate) behind: i32,
    pub(crate) status_msg: String,
    pub(crate) repo_ok: bool,
    pub(crate) should_quit: bool,
    pub(crate) help_open: bool,
    pub(crate) command_output: Option<String>,
    pub(crate) output_scroll: u16,
    pub(crate) repo_root: String,
    pub(crate) repos: Vec<String>,
    pub(crate) repo_state: ListState,
    pub(crate) simple_diff: bool,
    pub(crate) split_pct: u16,
    pub(crate) body_left: Rect,
    pub(crate) body_right: Rect,
    pub(crate) browse: Option<Browser>,
    pub(crate) browse_area: Rect,
    pub(crate) syntax_set: SyntaxSet,
    pub(crate) theme: Theme,
}

impl App {
    pub fn new() -> Self {
        let settings = load_settings();
        // GitHub-Desktop style: reopen the repo you were last viewing, regardless of
        // where gitt was launched from. Fall back to the cwd's repo on first run (or if
        // the saved repo has since moved or been deleted).
        let cwd_root = detect_repo_root();
        let repo_root = match settings.last_repo.as_deref() {
            Some(last) if git_in_repo(last) => last.to_string(),
            _ => cwd_root.clone(),
        };
        let mut app = App {
            mode: Mode::WorkingTree,
            focus: Focus::Nav,
            pane: Pane::List,
            files: Vec::new(),
            commits: Vec::new(),
            file_state: ListState::default(),
            commit_state: ListState::default(),
            commit_view: CommitView::List,
            commit_files: Vec::new(),
            commit_file_state: ListState::default(),
            commit_hash: String::new(),
            diff_rows: Vec::new(),
            diff_cache: Vec::new(),
            diff_scroll: 0,
            diff_cursor: 0,
            input: String::new(),
            history: Vec::new(),
            history_idx: None,
            branch: String::new(),
            ahead: 0,
            behind: 0,
            status_msg: "press ? for help".into(),
            repo_ok: false,
            should_quit: false,
            help_open: false,
            command_output: None,
            output_scroll: 0,
            repo_root,
            repos: settings.repos,
            repo_state: ListState::default(),
            simple_diff: settings.simple_diff,
            split_pct: settings.split_pct,
            body_left: Rect::new(0, 0, 0, 0),
            body_right: Rect::new(0, 0, 0, 0),
            browse: None,
            browse_area: Rect::new(0, 0, 0, 0),
            syntax_set: SyntaxSet::load_defaults_nonewlines(),
            theme: monokai_theme(),
        };
        // Remember the repo we launched in (so it's always in the switcher), even when
        // we restored a different last_repo above.
        if git_in_repo(&cwd_root) {
            app.remember_repo(&cwd_root);
        }
        app.refresh_data();
        // Record the repo we actually opened as the last-viewed repo for next launch.
        if app.repo_ok {
            let root = app.repo_root.clone();
            app.remember_repo(&root);
            app.persist();
        }
        app.update_diff();
        app
    }

    /// Reload repo state without disturbing the diff/output pane.
    fn refresh_data(&mut self) {
        fix_selection(&mut self.repo_state, self.repos.len());
        self.repo_ok = git_in_repo(&self.repo_root);
        if !self.repo_ok {
            self.files.clear();
            self.commits.clear();
            self.branch.clear();
            self.ahead = 0;
            self.behind = 0;
            return;
        }
        self.files = git_status(&self.repo_root);
        self.commits = git_log(&self.repo_root);
        self.branch = git(&self.repo_root, &["rev-parse", "--abbrev-ref", "HEAD"])
            .trim()
            .to_string();
        let (ahead, behind) = git_ahead_behind(&self.repo_root);
        self.ahead = ahead;
        self.behind = behind;
        fix_selection(&mut self.file_state, self.files.len());
        fix_selection(&mut self.commit_state, self.commits.len());
    }

    fn refresh(&mut self) {
        self.refresh_data();
        self.update_diff();
        self.status_msg = "refreshed".into();
    }

    /// One-button sync (à la GitHub Desktop): pull if origin is ahead, push if we're
    /// ahead, otherwise fetch. Blocks briefly on the network; output shows in the pane.
    fn sync(&mut self) {
        if !self.repo_ok {
            return;
        }
        let action = if self.behind > 0 {
            "pull"
        } else if self.ahead > 0 {
            "push"
        } else {
            "fetch"
        };
        let output = run_git_command(&self.repo_root, action);
        self.command_output = Some(format!("❯ git {action}\n\n{output}"));
        self.output_scroll = 0;
        self.refresh_data();
        self.update_diff();
        self.status_msg = format!("ran: git {action}");
    }

    fn active_len(&self) -> usize {
        match self.mode {
            Mode::WorkingTree => self.files.len(),
            Mode::Commits if self.commit_view == CommitView::Files => self.commit_files.len(),
            Mode::Commits => self.commits.len(),
            Mode::Repos => self.repos.len(),
        }
    }

    fn active_state(&mut self) -> &mut ListState {
        match self.mode {
            Mode::WorkingTree => &mut self.file_state,
            Mode::Commits if self.commit_view == CommitView::Files => &mut self.commit_file_state,
            Mode::Commits => &mut self.commit_state,
            Mode::Repos => &mut self.repo_state,
        }
    }

    fn toggle_mode(&mut self) {
        self.mode = match self.mode {
            Mode::WorkingTree => Mode::Commits,
            Mode::Commits => Mode::WorkingTree,
            Mode::Repos => Mode::WorkingTree,
        };
        self.commit_view = CommitView::List; // always start on the commit list
        let len = self.active_len();
        if len > 0 && self.active_state().selected().is_none() {
            self.active_state().select(Some(0));
        }
        self.update_diff();
    }

    /// Drill into the selected commit: show its changed files as a navigable list.
    fn drill_into_commit(&mut self) {
        let Some(hash) = self
            .commit_state
            .selected()
            .and_then(|i| self.commits.get(i))
            .map(|c| c.hash.clone())
        else {
            return;
        };
        self.commit_files = git_commit_files(&self.repo_root, &hash);
        self.commit_hash = hash;
        self.commit_view = CommitView::Files;
        self.pane = Pane::List;
        self.commit_file_state
            .select(if self.commit_files.is_empty() { None } else { Some(0) });
        self.update_diff();
    }

    /// Back out of a commit's file list to the commit list.
    fn back_to_commits(&mut self) {
        self.commit_view = CommitView::List;
        self.update_diff();
    }

    /// Open the saved-repos switcher.
    fn show_repos(&mut self) {
        self.mode = Mode::Repos;
        // Land the highlight on the repo we're currently viewing, not always the top.
        if !self.repos.is_empty() {
            let cur = self.repos.iter().position(|r| *r == self.repo_root).unwrap_or(0);
            self.repo_state.select(Some(cur));
        }
        self.update_diff();
    }

    /// Switch the whole UI to the selected saved repo.
    fn open_selected_repo(&mut self) {
        let Some(path) = self.repo_state.selected().and_then(|i| self.repos.get(i)).cloned() else {
            return;
        };
        if !git_in_repo(&path) {
            self.status_msg = format!("not a git repo: {path}");
            return;
        }
        self.repo_root = path.clone();
        self.persist();
        self.mode = Mode::WorkingTree;
        self.refresh_data();
        self.update_diff();
        self.status_msg = format!("opened {path}");
    }

    /// Drop the selected repo from the saved list (does not touch the repo itself).
    fn remove_selected_repo(&mut self) {
        let Some(i) = self.repo_state.selected() else {
            return;
        };
        if i >= self.repos.len() {
            return;
        }
        let removed = self.repos.remove(i);
        self.persist();
        fix_selection(&mut self.repo_state, self.repos.len());
        self.status_msg = format!("removed {removed}");
        self.update_diff();
    }

    /// Open the "add repo" file browser, starting next to the current repo.
    fn open_browser(&mut self) {
        let start = Path::new(&self.repo_root)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(&self.repo_root));
        self.browse_to(start);
    }

    /// List `dir` into the browser (a `..` entry plus its subdirectories).
    fn browse_to(&mut self, dir: PathBuf) {
        let entries = read_dir_entries(&dir);
        let mut state = ListState::default();
        if !entries.is_empty() {
            state.select(Some(0));
        }
        self.browse = Some(Browser { dir, entries, state });
    }

    fn browser_select(&mut self, delta: i32) {
        if let Some(b) = &mut self.browse {
            let len = b.entries.len();
            if len == 0 {
                return;
            }
            let cur = b.state.selected().unwrap_or(0) as i32;
            b.state.select(Some((cur + delta).clamp(0, len as i32 - 1) as usize));
        }
    }

    fn browser_up(&mut self) {
        let parent = self.browse.as_ref().and_then(|b| b.dir.parent().map(Path::to_path_buf));
        if let Some(p) = parent {
            self.browse_to(p);
        }
    }

    /// Enter the highlighted entry: descend into a folder (or `..`), or add+open a repo.
    fn browser_activate(&mut self) {
        let target = {
            let Some(b) = &self.browse else { return };
            let Some(i) = b.state.selected() else { return };
            let Some(e) = b.entries.get(i) else { return };
            (e.is_repo, e.path.clone())
        };
        let (is_repo, path) = target;
        if is_repo {
            self.add_and_open_repo(&path);
        } else {
            self.browse_to(path);
        }
    }

    /// Add a browsed directory to the saved list and open it.
    fn add_and_open_repo(&mut self, path: &Path) {
        let path_str = path.to_string_lossy().into_owned();
        let top = git(&path_str, &["rev-parse", "--show-toplevel"]);
        let top = top.trim();
        let root = if top.is_empty() { path_str } else { top.to_string() };
        if !git_in_repo(&root) {
            self.status_msg = format!("not a git repo: {root}");
            return;
        }
        self.repo_root = root.clone();
        self.remember_repo(&root);
        self.persist();
        self.browse = None;
        self.mode = Mode::WorkingTree;
        self.refresh_data();
        self.update_diff();
        self.status_msg = format!("added & opened {root}");
    }

    /// Add a repo to the saved list if it isn't already there, and persist.
    fn remember_repo(&mut self, path: &str) {
        if !path.is_empty() && !self.repos.iter().any(|r| r == path) {
            self.repos.push(path.to_string());
            self.persist();
        }
    }

    /// Toggle between the clean "simple" diff view and the raw git diff.
    fn toggle_diff_style(&mut self) {
        self.simple_diff = !self.simple_diff;
        self.persist();
        self.update_diff();
        self.status_msg = if self.simple_diff { "simple diff" } else { "raw git diff" }.into();
    }

    /// Move the split between the list and diff panes. `delta > 0` slides the divider
    /// right (list grows, diff shrinks); `delta < 0` slides it left. Clamped so neither
    /// pane vanishes, and persisted like the other view prefs.
    fn resize_split(&mut self, delta: i32) {
        let next = (self.split_pct as i32 + delta).clamp(15, 85) as u16;
        if next != self.split_pct {
            self.split_pct = next;
            self.persist();
        }
        self.status_msg = format!("list {}%  ·  diff {}%", self.split_pct, 100 - self.split_pct);
    }

    /// Write current settings to disk, merging so fields gitt doesn't own (e.g. a
    /// hand-edited `editor`) stay intact.
    fn persist(&self) {
        let mut settings = load_settings();
        settings.repos = self.repos.clone();
        settings.simple_diff = self.simple_diff;
        settings.split_pct = self.split_pct;
        settings.last_repo = Some(self.repo_root.clone());
        save_settings(&settings);
    }

    fn select_next(&mut self) {
        let len = self.active_len();
        if len == 0 {
            return;
        }
        let i = self.active_state().selected().map_or(0, |i| (i + 1).min(len - 1));
        self.active_state().select(Some(i));
        self.update_diff();
    }

    fn select_prev(&mut self) {
        let len = self.active_len();
        if len == 0 {
            return;
        }
        let i = self.active_state().selected().map_or(0, |i| i.saturating_sub(1));
        self.active_state().select(Some(i));
        self.update_diff();
    }

    /// Up/Down (and the mouse wheel) act on whichever pane has focus: move the list
    /// selection when the list is focused, move the diff cursor when it is.
    fn nav_up(&mut self) {
        match self.pane {
            Pane::List => self.select_prev(),
            Pane::Diff => self.move_cursor(-1),
        }
    }

    fn nav_down(&mut self) {
        match self.pane {
            Pane::List => self.select_next(),
            Pane::Diff => self.move_cursor(1),
        }
    }

    fn scroll_diff(&mut self, delta: i32) {
        let max = self.diff_rows.len().saturating_sub(1) as i32;
        let next = (self.diff_scroll as i32 + delta).clamp(0, max.max(0));
        self.diff_scroll = next as u16;
    }

    /// Move the diff's current-line cursor, keeping it within the visible window. If
    /// the wheel scrolled the cursor out of view, grab it at the nearest visible edge
    /// first — so the wheel (free view scroll) and the arrows don't fight each other.
    fn move_cursor(&mut self, delta: i32) {
        if self.diff_rows.is_empty() {
            return;
        }
        let last = self.diff_rows.len() - 1;
        let h = self.body_right.height.saturating_sub(1).max(1) as usize;
        let top = self.diff_scroll as usize;
        let bottom = (top + h - 1).min(last);
        let cur = self.diff_cursor.clamp(top, bottom);
        self.diff_cursor = (cur as i32 + delta).clamp(0, last as i32) as usize;
        self.ensure_cursor_visible();
    }

    /// Page the diff a full screen, with the selected row at the top of the new page —
    /// like an editor's PageUp/PageDown.
    fn page_diff(&mut self, down: bool) {
        if self.diff_rows.is_empty() {
            return;
        }
        let h = self.body_right.height.saturating_sub(1).max(1) as usize;
        let max_scroll = self.diff_rows.len().saturating_sub(h);
        let new_top = if down {
            (self.diff_scroll as usize + h).min(max_scroll)
        } else {
            (self.diff_scroll as usize).saturating_sub(h)
        };
        self.diff_scroll = new_top as u16;
        self.diff_cursor = new_top;
    }

    fn jump_cursor(&mut self, to_end: bool) {
        self.diff_cursor = if to_end { self.diff_rows.len().saturating_sub(1) } else { 0 };
        self.ensure_cursor_visible();
    }

    /// Scroll just enough that the cursor row is on screen.
    fn ensure_cursor_visible(&mut self) {
        let h = self.body_right.height.saturating_sub(1).max(1) as usize; // minus rule row
        let top = self.diff_scroll as usize;
        if self.diff_cursor < top {
            self.diff_scroll = self.diff_cursor as u16;
        } else if self.diff_cursor >= top + h {
            self.diff_scroll = (self.diff_cursor + 1 - h) as u16;
        }
    }

    /// Open the selected working-tree file at the cursor's line. With no configured
    /// editor, opens with the OS default app (no line number).
    fn open_in_editor(&mut self) {
        if self.mode != Mode::WorkingTree {
            return;
        }
        let Some(rel) = self
            .file_state
            .selected()
            .and_then(|i| self.files.get(i))
            .map(|f| f.path.clone())
        else {
            return;
        };
        let line = match self.diff_rows.get(self.diff_cursor) {
            Some(DiffRow::Code { gutter: Some(n), .. }) => Some(*n),
            _ => None,
        };
        let path = std::path::Path::new(&self.repo_root).join(&rel);
        let editor = load_settings().editor;
        open_path(editor.as_deref(), &path, line);
        self.status_msg = format!("opened {rel}");
    }

    /// Open the JSON settings file for hand-editing (editor, or the OS default app).
    /// `editor` is read fresh on each open, so changes apply immediately — no restart.
    fn open_settings(&mut self) {
        self.persist(); // make sure the file exists with current values
        match settings_path() {
            Some(path) => {
                let editor = load_settings().editor;
                open_path(editor.as_deref(), &path, None);
                self.status_msg = "opened settings".into();
            }
            None => self.status_msg = "settings unavailable (APPDATA/HOME unset)".into(),
        }
    }

    fn scroll_output(&mut self, delta: i32) {
        let lines = self.command_output.as_deref().map_or(0, |o| o.split('\n').count());
        let max = lines.saturating_sub(1) as i32;
        let next = (self.output_scroll as i32 + delta).clamp(0, max.max(0));
        self.output_scroll = next as u16;
    }

    /// Recompute the right-hand pane from the current selection.
    fn update_diff(&mut self) {
        let text = match self.mode {
            Mode::WorkingTree => match self.file_state.selected().and_then(|i| self.files.get(i)) {
                Some(f) => diff_for_file(&self.repo_root, f),
                None => "No changes in the working tree.".into(),
            },
            Mode::Commits if self.commit_view == CommitView::Files => {
                match self.commit_file_state.selected().and_then(|i| self.commit_files.get(i)) {
                    Some(f) => git(
                        &self.repo_root,
                        &["show", "--color=never", "--format=", &self.commit_hash, "--", &f.path],
                    ),
                    None => "No files in this commit.".into(),
                }
            }
            Mode::Commits => match self.commit_state.selected().and_then(|i| self.commits.get(i)) {
                Some(c) => git(&self.repo_root, &["show", "--color=never", "--stat", "-p", &c.hash]),
                None => "No commits.".into(),
            },
            Mode::Repos => match self.repo_state.selected().and_then(|i| self.repos.get(i)) {
                Some(path) if git_in_repo(path) => {
                    let log = git(path, &["log", "--oneline", "--decorate", "-30"]);
                    let log = if log.trim().is_empty() { "(no commits yet)".to_string() } else { log };
                    format!("{path}\n\n{log}")
                }
                Some(path) => {
                    format!("{path}\n\n(not a git repository — it may have moved or been deleted)")
                }
                None => "No saved repos yet.\n\nPress  a  to add one by its path, or launch gitt inside any repo to remember it automatically.".into(),
            },
        };
        // Cheap parse only — highlighting is deferred to render time (visible window).
        self.diff_rows = match self.mode {
            Mode::Repos => build_plain_rows(&text),
            // Per-file headers only for multi-file commit diffs; the working-tree pane
            // title already names the single file being shown.
            _ if self.simple_diff => {
                build_simple_rows(&text, self.mode == Mode::Commits && self.commit_view == CommitView::List)
            }
            _ => build_raw_rows(&text),
        };
        // Reset the per-row highlight cache to match diff_rows; filled lazily on render.
        self.diff_cache = vec![None; self.diff_rows.len()];
        self.diff_scroll = 0;
        self.diff_cursor = 0;
    }

    fn history_prev(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let idx = match self.history_idx {
            None => self.history.len() - 1,
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.history_idx = Some(idx);
        self.input = self.history[idx].clone();
    }

    fn history_next(&mut self) {
        match self.history_idx {
            Some(i) if i + 1 < self.history.len() => {
                self.history_idx = Some(i + 1);
                self.input = self.history[i + 1].clone();
            }
            Some(_) => {
                self.history_idx = None;
                self.input.clear();
            }
            None => {}
        }
    }

    fn execute_command(&mut self) {
        let raw = self.input.trim().to_string();
        if raw.is_empty() {
            return;
        }
        self.history.push(raw.clone());
        self.history_idx = None;
        self.input.clear();

        if raw == "help" {
            self.show_help();
            return;
        }

        let expanded = expand_macro(&raw);
        let output = run_git_command(&self.repo_root, &expanded);
        self.command_output = Some(format!("❯ git {expanded}\n\n{output}"));
        self.output_scroll = 0;
        self.status_msg = format!("ran: git {expanded}");
        // State may have changed (checkout, reset, stage, …); reload the lists and the
        // diff pane. The output shows in a full-screen overlay (Esc returns), so the
        // worktree view underneath is never overwritten.
        self.refresh_data();
        self.update_diff();
    }

    fn show_help(&mut self) {
        self.help_open = true;
    }
}

fn fix_selection(state: &mut ListState, len: usize) {
    if len == 0 {
        state.select(None);
    } else {
        let i = state.selected().unwrap_or(0).min(len - 1);
        state.select(Some(i));
    }
}

/// Directory listing for the repo browser: a `..` entry (unless at the root) plus the
/// subdirectories, sorted, each flagged if it's a git repo (has a `.git`).
fn read_dir_entries(dir: &Path) -> Vec<BrowseEntry> {
    let mut entries = Vec::new();
    if let Some(parent) = dir.parent() {
        entries.push(BrowseEntry {
            name: "..".into(),
            path: parent.to_path_buf(),
            is_repo: false,
            is_up: true,
        });
    }
    let mut dirs: Vec<BrowseEntry> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if !path.is_dir() {
                return None;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let is_repo = path.join(".git").exists();
            Some(BrowseEntry { name, path, is_repo, is_up: false })
        })
        .collect();
    dirs.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    entries.extend(dirs);
    entries
}

pub fn handle_key(app: &mut App, key: KeyEvent) {
    let code = key.code;
    // Ctrl (or Cmd on macOS) held — used for Ctrl-r refresh and Ctrl-←/→ pane resize.
    let ctrl = key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER);
    // Help is a modal: while open it swallows input until dismissed.
    if app.help_open {
        if matches!(code, KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') | KeyCode::Enter) {
            app.help_open = false;
        }
        return;
    }
    // Git command/macro output takes over the screen; Esc returns to the worktree.
    if app.command_output.is_some() {
        match code {
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => {
                app.command_output = None;
                app.focus = Focus::Nav;
            }
            KeyCode::Down | KeyCode::Char('j') => app.scroll_output(1),
            KeyCode::Up | KeyCode::Char('k') => app.scroll_output(-1),
            KeyCode::PageDown | KeyCode::Char('d') => app.scroll_output(10),
            KeyCode::PageUp | KeyCode::Char('u') => app.scroll_output(-10),
            KeyCode::Home | KeyCode::Char('g') => app.output_scroll = 0,
            _ => {}
        }
        return;
    }
    // Repo browser modal: navigate folders, Enter to descend or add the repo.
    if app.browse.is_some() {
        match code {
            KeyCode::Esc => app.browse = None,
            KeyCode::Up | KeyCode::Char('k') => app.browser_select(-1),
            KeyCode::Down | KeyCode::Char('j') => app.browser_select(1),
            KeyCode::PageUp | KeyCode::Char('u') => app.browser_select(-10),
            KeyCode::PageDown | KeyCode::Char('d') => app.browser_select(10),
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => app.browser_activate(),
            KeyCode::Left | KeyCode::Char('h') | KeyCode::Backspace => app.browser_up(),
            _ => {}
        }
        return;
    }
    match app.focus {
        Focus::Nav => match code {
            KeyCode::Char('q') => app.should_quit = true,
            // Refresh: F5 or Ctrl-r / Cmd-r. Plain `r` is the repos switcher.
            KeyCode::F(5) => app.refresh(),
            KeyCode::Char('r') if ctrl => app.refresh(),
            KeyCode::Char('r') => app.show_repos(),
            KeyCode::Char('s') => app.toggle_diff_style(),
            KeyCode::Char('p') => app.sync(),
            KeyCode::Char('e') => app.open_in_editor(),
            KeyCode::Char(',') => app.open_settings(),
            KeyCode::Char(':') => app.focus = Focus::Command,
            KeyCode::Char('?') => app.show_help(),
            KeyCode::Tab => app.toggle_mode(),
            KeyCode::Enter if app.mode == Mode::Repos => app.open_selected_repo(),
            KeyCode::Enter if app.mode == Mode::Commits && app.commit_view == CommitView::List => {
                app.drill_into_commit()
            }
            KeyCode::Char('a') if app.mode == Mode::Repos => app.open_browser(),
            KeyCode::Char('x') if app.mode == Mode::Repos => app.remove_selected_repo(),
            KeyCode::Esc if app.mode == Mode::Repos => app.toggle_mode(),
            KeyCode::Esc if app.mode == Mode::Commits && app.commit_view == CommitView::Files => {
                app.back_to_commits()
            }
            // Ctrl-←/→ resize the split; plain ←/→ (h/l) switch which pane has focus.
            KeyCode::Left if ctrl => app.resize_split(-5),
            KeyCode::Right if ctrl => app.resize_split(5),
            KeyCode::Left | KeyCode::Char('h') => app.pane = Pane::List,
            KeyCode::Right | KeyCode::Char('l') => app.pane = Pane::Diff,
            KeyCode::Up | KeyCode::Char('k') => app.nav_up(),
            KeyCode::Down | KeyCode::Char('j') => app.nav_down(),
            KeyCode::PageDown | KeyCode::Char('d') => {
                if app.pane == Pane::Diff { app.page_diff(true) } else { app.scroll_diff(10) }
            }
            KeyCode::PageUp | KeyCode::Char('u') => {
                if app.pane == Pane::Diff { app.page_diff(false) } else { app.scroll_diff(-10) }
            }
            KeyCode::Home | KeyCode::Char('g') => {
                if app.pane == Pane::Diff { app.jump_cursor(false) } else { app.diff_scroll = 0 }
            }
            KeyCode::End | KeyCode::Char('G') => {
                if app.pane == Pane::Diff {
                    app.jump_cursor(true)
                } else {
                    app.diff_scroll = app.diff_rows.len().saturating_sub(1) as u16
                }
            }
            _ => {}
        },
        Focus::Command => match code {
            KeyCode::Esc => app.focus = Focus::Nav,
            KeyCode::Enter => app.execute_command(),
            KeyCode::Backspace => {
                app.input.pop();
            }
            KeyCode::Up => app.history_prev(),
            KeyCode::Down => app.history_next(),
            KeyCode::Char(c) => app.input.push(c),
            _ => {}
        },
    }
}

/// Is the point (col, row) inside rect `r`?
fn rect_contains(r: Rect, col: u16, row: u16) -> bool {
    col >= r.x && col < r.x.saturating_add(r.width) && row >= r.y && row < r.y.saturating_add(r.height)
}

/// Mouse: click a pane to focus it (and a list row to select it); the wheel scrolls
/// the list or the diff depending on which pane the cursor is over.
pub fn handle_mouse(app: &mut App, me: MouseEvent) {
    if app.help_open || app.command_output.is_some() {
        return;
    }
    // Repo browser: wheel selects; left-click selects + activates that row.
    if app.browse.is_some() {
        match me.kind {
            MouseEventKind::ScrollDown => app.browser_select(1),
            MouseEventKind::ScrollUp => app.browser_select(-1),
            MouseEventKind::Down(MouseButton::Left) => {
                if rect_contains(app.browse_area, me.column, me.row) {
                    let offset = app.browse.as_ref().map_or(0, |b| b.state.offset());
                    let idx = offset + me.row.saturating_sub(app.browse_area.y) as usize;
                    let ok = app.browse.as_mut().is_some_and(|b| {
                        let hit = idx < b.entries.len();
                        if hit {
                            b.state.select(Some(idx));
                        }
                        hit
                    });
                    if ok {
                        app.browser_activate();
                    }
                }
            }
            _ => {}
        }
        return;
    }
    let (col, row) = (me.column, me.row);
    let in_left = rect_contains(app.body_left, col, row);
    let in_right = rect_contains(app.body_right, col, row);
    match me.kind {
        MouseEventKind::ScrollDown => {
            if in_left {
                app.select_next();
            } else if in_right {
                app.scroll_diff(3);
            }
        }
        MouseEventKind::ScrollUp => {
            if in_left {
                app.select_prev();
            } else if in_right {
                app.scroll_diff(-3);
            }
        }
        MouseEventKind::Down(MouseButton::Left) => {
            if in_left {
                app.focus = Focus::Nav;
                app.pane = Pane::List;
                let inner_top = app.body_left.y + 1; // first row is the pane title
                if row >= inner_top {
                    let idx = app.active_state().offset() + (row - inner_top) as usize;
                    if idx < app.active_len() {
                        app.active_state().select(Some(idx));
                        app.update_diff();
                    }
                }
            } else if in_right {
                app.focus = Focus::Nav;
                app.pane = Pane::Diff;
                // Click selects the line (move the cursor to the clicked diff row).
                let inner_top = app.body_right.y + 1; // first row is the pane title
                if row >= inner_top {
                    let idx = app.diff_scroll as usize + (row - inner_top) as usize;
                    if idx < app.diff_rows.len() {
                        app.diff_cursor = idx;
                    }
                }
            }
        }
        _ => {}
    }
}
