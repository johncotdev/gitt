//! Everything that shells out to the `git` binary, plus OS/editor launching and the
//! git data types. To port to `gix` later, replace this module and nothing else.

use std::process::Command;

/// A changed file from `git status --porcelain`.
pub struct FileEntry {
    pub path: String,
    pub status: String,
    pub untracked: bool,
}

/// A commit from `git log`.
pub struct Commit {
    pub hash: String,
    pub short: String,
    pub subject: String,
    pub age: String,
}

/// Short alias -> full git command. The first whitespace-separated token of the input
/// is matched against these; anything after it is appended unchanged.
pub const MACROS: &[(&str, &str)] = &[
    ("st", "status"),
    ("lg", "log --oneline --graph --decorate -30"),
    ("graph", "log --oneline --graph --all -40"),
    ("last", "show --stat HEAD"),
    ("unstage", "reset HEAD --"),
    ("undo", "reset --soft HEAD~1"),
    ("amend", "commit --amend --no-edit"),
    ("branches", "branch -vv"),
];

pub fn git(root: &str, args: &[&str]) -> String {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

pub fn git_in_repo(root: &str) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--is-inside-work-tree"])
        .output()
        .map(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "true")
        .unwrap_or(false)
}

pub fn git_status(root: &str) -> Vec<FileEntry> {
    git(root, &["status", "--porcelain"])
        .split('\n')
        .filter_map(|line| {
            let line = line.trim_end_matches('\r');
            if line.len() < 3 {
                return None;
            }
            let code = &line[..2];
            let mut path = line[3..].to_string();
            // renames look like "old -> new"; keep the destination.
            if let Some(idx) = path.find(" -> ") {
                path = path[idx + 4..].to_string();
            }
            Some(FileEntry {
                path,
                status: code.trim().to_string(),
                untracked: code.starts_with('?'),
            })
        })
        .collect()
}

pub fn git_log(root: &str) -> Vec<Commit> {
    // 0x1f (unit separator) is safe inside subjects/author names.
    let fmt = "--pretty=format:%H\u{1f}%h\u{1f}%s\u{1f}%ar";
    git(root, &["log", "-n", "200", fmt])
        .split('\n')
        .filter_map(|line| {
            let parts: Vec<&str> = line.trim_end_matches('\r').split('\u{1f}').collect();
            if parts.len() < 4 {
                return None;
            }
            Some(Commit {
                hash: parts[0].into(),
                short: parts[1].into(),
                subject: parts[2].into(),
                age: parts[3].into(),
            })
        })
        .collect()
}

/// The files changed by a commit (status + path), via `git diff-tree`.
pub fn git_commit_files(root: &str, hash: &str) -> Vec<FileEntry> {
    git(root, &["diff-tree", "--no-commit-id", "--name-status", "-r", hash])
        .split('\n')
        .filter_map(|line| {
            let line = line.trim_end_matches('\r');
            let mut parts = line.split('\t');
            let status = parts.next()?.trim();
            if status.is_empty() {
                return None;
            }
            // rename/copy rows have two paths (old, new); keep the destination.
            let path = parts.last()?.to_string();
            if path.is_empty() {
                return None;
            }
            Some(FileEntry {
                path,
                status: status.chars().next().map(String::from).unwrap_or_default(),
                untracked: false,
            })
        })
        .collect()
}

pub fn git_ahead_behind(root: &str) -> (i32, i32) {
    let out = git(root, &["rev-list", "--left-right", "--count", "@{u}...HEAD"]);
    let parts: Vec<&str> = out.split_whitespace().collect();
    if parts.len() == 2 {
        let behind = parts[0].parse().unwrap_or(0);
        let ahead = parts[1].parse().unwrap_or(0);
        (ahead, behind)
    } else {
        (0, 0)
    }
}

pub fn diff_for_file(root: &str, f: &FileEntry) -> String {
    if f.untracked {
        // Synthesize a "new file" diff so untracked files render with the gutter and
        // syntax highlighting, exactly like tracked changes.
        let full = std::path::Path::new(root).join(&f.path);
        let Ok(content) = std::fs::read_to_string(&full) else {
            return format!("(untracked file: {} — not readable as text)", f.path);
        };
        let content = content.strip_suffix('\n').unwrap_or(&content);
        let n = content.split('\n').count();
        let p = &f.path;
        let mut out =
            format!("diff --git a/{p} b/{p}\nnew file mode 100644\n--- /dev/null\n+++ b/{p}\n@@ -0,0 +1,{n} @@\n");
        for line in content.split('\n') {
            out.push('+');
            out.push_str(line.trim_end_matches('\r'));
            out.push('\n');
        }
        return out;
    }
    for args in [
        vec!["diff", "HEAD", "--", &f.path],
        vec!["diff", "--", &f.path],
        vec!["diff", "--cached", "--", &f.path],
    ] {
        let out = git(root, &args);
        if !out.trim().is_empty() {
            return out;
        }
    }
    "(no textual diff — possibly a binary or mode-only change)".into()
}

/// Run an arbitrary (already macro-expanded) git command, returning combined output.
pub fn run_git_command(root: &str, line: &str) -> String {
    let args: Vec<&str> = line.split_whitespace().collect();
    if args.is_empty() {
        return String::new();
    }
    match Command::new("git").arg("-C").arg(root).args(&args).output() {
        Ok(o) => {
            let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
            let err = String::from_utf8_lossy(&o.stderr);
            if !err.trim().is_empty() {
                if !s.is_empty() {
                    s.push('\n');
                }
                s.push_str(&err);
            }
            if s.trim().is_empty() {
                s = "(command produced no output)".into();
            }
            s
        }
        Err(e) => format!("failed to run git: {e}"),
    }
}

pub fn expand_macro(input: &str) -> String {
    let mut it = input.splitn(2, char::is_whitespace);
    let first = it.next().unwrap_or("");
    let rest = it.next().unwrap_or("");
    for (k, v) in MACROS {
        if *k == first {
            return if rest.is_empty() {
                v.to_string()
            } else {
                format!("{v} {rest}")
            };
        }
    }
    input.to_string()
}

/// The git toplevel of the current working directory, or the cwd itself when not in
/// a repo. gitt reviews whatever directory it was launched from.
pub fn detect_repo_root() -> String {
    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| ".".to_string());
    let top = git(&cwd, &["rev-parse", "--show-toplevel"]);
    let top = top.trim();
    if top.is_empty() {
        cwd
    } else {
        top.to_string()
    }
}

/// Open `path` (optionally at `line`) in the configured editor, else the OS default app.
pub fn open_path(editor: Option<&str>, path: &std::path::Path, line: Option<usize>) {
    match editor {
        Some(ed) if !ed.is_empty() => launch_editor(ed, path, line),
        _ => open_default(path),
    }
}

fn launch_editor(editor: &str, path: &std::path::Path, line: Option<usize>) {
    let p = path.to_string_lossy();
    let target = match line {
        Some(n) => format!("{p}:{n}"),
        None => p.to_string(),
    };
    // code/cursor jump with `-g <file>:<line>`; zed takes `<file>:<line>` directly.
    match editor {
        "vscode" | "code" => spawn_editor("code", &["-g", &target]),
        "cursor" => spawn_editor("cursor", &["-g", &target]),
        "zed" => spawn_editor("zed", &[&target]),
        other => spawn_editor(other, &[&target]),
    }
}

fn spawn_editor(bin: &str, args: &[&str]) {
    // On Windows the editor launchers are usually .cmd shims, so go via `cmd /C`.
    #[cfg(target_os = "windows")]
    {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(bin).args(args);
        let _ = c.spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = Command::new(bin).args(args).spawn();
    }
}

fn open_default(path: &std::path::Path) {
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("cmd").arg("/C").arg("start").arg("").arg(path).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(path).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(path).spawn();
    }
}
