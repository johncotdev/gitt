//! Lightweight JSON settings (saved repos, diff style, editor). Room for more later;
//! if we ever store heavier data (e.g. diff snapshots), revisit an embedded DB.

use serde::{Deserialize, Serialize};

/// Persisted settings. JSON keeps this human-editable and dependency-light.
#[derive(Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub repos: Vec<String>,
    #[serde(default = "default_true")]
    pub simple_diff: bool,
    /// Width of the left (list) pane as a percent of the body; the diff gets the rest.
    /// Adjusted live with Ctrl-←/→.
    #[serde(default = "default_split")]
    pub split_pct: u16,
    /// Editor for `e`: "vscode", "cursor", or "zed". None = open with the OS default
    /// app for the file type (no line-number jump).
    #[serde(default)]
    pub editor: Option<String>,
    /// The repo we were viewing last, restored on launch when the cwd isn't itself a
    /// repo. None until a repo is opened.
    #[serde(default)]
    pub last_repo: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { repos: Vec::new(), simple_diff: true, split_pct: 35, editor: None, last_repo: None }
    }
}

fn default_true() -> bool {
    true
}

fn default_split() -> u16 {
    35
}

/// `%APPDATA%\gitt\settings.json` (falls back to `$HOME`); None if neither is set.
pub fn settings_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("APPDATA").or_else(|| std::env::var_os("HOME"))?;
    Some(std::path::Path::new(&base).join("gitt").join("settings.json"))
}

pub fn load_settings() -> Settings {
    settings_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
        .unwrap_or_default()
}

pub fn save_settings(settings: &Settings) {
    let Some(path) = settings_path() else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string_pretty(settings) {
        let _ = std::fs::write(path, json);
    }
}
