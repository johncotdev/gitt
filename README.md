# gitt

A terminal UI for *reviewing* git — arrow through changed files or recent commits,
eyeball the diffs, and run wrapped git commands without typing `git`.

Built with [ratatui](https://ratatui.rs/). v1 shells out to the `git` binary (no
libgit2 / C toolchain needed); `git diff` and `git show` already produce exactly
the text it renders. Diffs are syntax-highlighted with a Monokai palette via
[`syntect`](https://github.com/trishume/syntect) (pure-Rust backend — still no C
toolchain); tune the colors in `monokai_theme()` in `src/main.rs`.

## Run

```sh
cargo run            # in any git repository
cargo build --release   # produces a single binary at target/release/gitt
```

Then run `gitt` from inside any repo.

## Keys

| Key | Action |
|-----|--------|
| `←`/`→` or `h`/`l` | focus the list ⇄ the diff |
| `Ctrl`+`←`/`→` | resize the split — `→` widens the list, `←` widens the diff |
| `↑`/`↓` or `j`/`k` | move within the focused pane — select item, or scroll the diff |
| `PgUp`/`PgDn` or `u`/`d` | scroll the diff |
| `g` / `Home` | jump diff to top |
| `G` / `End` | jump diff to bottom |
| `Tab` | switch Working-tree ⇄ Commits |
| `r` | saved-repos switcher (`Enter` open · `a` add · `x` remove · `Esc` back) |
| `F5` / `Ctrl-r` | refresh |
| `s` | toggle simple ↔ raw diff view |
| `p` | sync — pull if behind · push if ahead · else fetch |
| `e` | open the current file in your editor at the cursor's line |
| `,` | open the settings file for editing |
| `:` | focus the command box |
| `?` | show keys & macros (help) |
| `q` | quit |

The mouse works too — click a pane to focus it (or a list row to select it), and the
wheel scrolls whichever pane the cursor is over. A top bar shows the repo, branch, and
whether origin is ahead/behind; `p` runs the matching pull/push/fetch in one keystroke.

In the command box: type a git subcommand **without** `git` (e.g. `checkout main`),
`Enter` runs it and shows output on the right, `Esc` returns to navigation, `↑`/`↓`
recall history. Press `?` anytime for the key & macro list (or type `help` in the box).

## Browsing commits

Press `Tab` to switch to **Commits**. Selecting a commit shows its full diff; press
`Enter` to drill into the commit's **changed files** and browse them just like the
working tree (one file's diff at a time), then `Esc` to return to the commit list.

## Saved repos

Press `r` for the repo switcher — a list of repos you've opened. `Enter` opens the
selected repo, `a` opens a file browser to add another (navigate with the keyboard or
mouse — `Enter`/click on a folder descends, on a git repo adds & opens it), `x` forgets
it, `Esc` goes back. Every repo you launch gitt in is also remembered automatically.
The list lives in a small JSON settings file at `%APPDATA%\gitt\settings.json`.

## Diff view

Diffs render in a clean **simple** view by default — a line-number gutter, `+`/`-`
in the margin, syntax-highlighted, with the `diff --git` / `index` / `@@` decoration
stripped. Press `s` to toggle to the **raw** git diff and back; the choice is saved.

## Open in editor

In the diff, `↑`/`↓` move a current-line cursor (the `▸` marker). Press `e` to open
the current file at that line. By default it opens with your OS's default app for the
file type (no line number); set `"editor"` in `%APPDATA%\gitt\settings.json` to
`"vscode"`, `"cursor"`, or `"zed"` to jump straight to the line. Press `,` in gitt to
open that file (changes apply immediately — no restart).

## Macros

Short aliases that expand to longer commands (edit the `MACROS` table in
`src/main.rs`): `st`, `lg`, `graph`, `last`, `unstage`, `undo`, `amend`, `branches`.

## Where to extend

- **Per-file diffs inside a commit** — in Commits mode, drill from a commit into its
  file list (a third selectable level), instead of showing the whole `git show`.
- **Drop the git binary dependency** — replace the `git_*` helpers with `gix`
  (gitoxide) for a pure-Rust build.
- **Quote-aware command parsing** (v1 splits the command box on whitespace).
