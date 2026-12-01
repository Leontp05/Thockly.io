//! Settings persistence: %APPDATA%/Thockly/config.json
//!
//! PRIVACY: the config contains UI settings and rule definitions only. It can
//! never contain keystrokes, key codes, timing data or process history.

use crate::context::Rule;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Master on/off (tray + hotkey toggle this).
    pub enabled: bool,
    /// 0.0 .. 1.0 master volume.
    pub volume: f32,
    /// 0.0 (mono) .. 1.0 (full stereo pan spread).
    pub stereo_width: f32,
    /// Per-press random pitch variation in cents (pack default unless set).
    pub pitch_jitter_cents: f32,
    /// Per-press random volume variation 0.0 .. 0.5.
    pub volume_jitter: f32,
    /// Room preset id: desk | small_room | studio.
    pub room: String,
    /// Currently selected pack id ("" = first found).
    pub pack_id: String,
    /// Ordered context rules.
    pub rules: Vec<Rule>,
    /// Launch minimized at Windows startup (registry Run key managed by the UI).
    pub start_with_windows: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            volume: 0.85,
            stereo_width: 0.9,
            pitch_jitter_cents: 15.0,
            volume_jitter: 0.06,
            room: "desk".into(),
            pack_id: String::new(),
            rules: crate::context::default_rules(),
            start_with_windows: false,
        }
    }
}

pub fn config_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|p| p.join("Thockly"))
}

pub fn config_path() -> Option<PathBuf> {
    config_dir().map(|p| p.join("config.json"))
}

pub fn load() -> Settings {
    match config_path().and_then(|p| std::fs::read(p).ok()) {
        Some(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        None => Settings::default(),
    }
}

pub fn save(s: &Settings) -> Result<(), String> {
    let dir = config_dir().ok_or("cannot resolve config directory")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("config.json");
    let json = serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

/// Sync the `HKCU\...\Run` registry entry with the `start_with_windows`
/// setting. Per-user (no admin needed), pointing at the *current* exe —
/// note that in dev mode that is `target/debug/thockly.exe`.
pub fn apply_start_with_windows(enabled: bool) -> Result<(), String> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let run =
        hkcu.open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Run", KEY_SET_VALUE | KEY_READ)
            .map_err(|e| format!("cannot open Run key: {e}"))?;

    if !enabled {
        // Absent value = fine, that is already what we want.
        run.delete_value("Thockly").or_else(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Ok(()),
            _ => Err(e),
        }).map_err(|e| format!("cannot remove Run entry: {e}"))?;
        return Ok(());
    }

    let exe = std::env::current_exe().map_err(|e| format!("cannot resolve exe path: {e}"))?;
    // Quote the path: the Run key command line may contain spaces.
    let cmdline = format!("\"{}\"", exe.display());
    run.set_value("Thockly", &cmdline)
        .map_err(|e| format!("cannot write Run entry: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_json() {
        let s = Settings::default();
        let j = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&j).unwrap();
        assert_eq!(back.rules, s.rules);
        assert_eq!(back.room, "desk");
    }
}
