//! Context awareness (#5): foreground app, microphone-in-use, headphones.
//!
//! PRIVACY: the foreground process NAME (e.g. "winword.exe") is used only to
//! select sound rules. Window titles, documents and typed content are never
//! read or stored.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Rules model (serialized into %APPDATA%/Thockly/config.json)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "when", content = "arg", rename_all = "snake_case")]
pub enum Condition {
    Always,
    MicInUse,
    NoHeadphones,
    ProcessIs(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "then", content = "arg", rename_all = "snake_case")]
pub enum Action {
    Mute,
    UsePack(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Rule {
    pub condition: Condition,
    pub action: Action,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

/// Snapshot of what the rules engine decided for the current tick.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ResolvedContext {
    pub muted: bool,
    pub pack_override: Option<String>,
}

/// Evaluate ordered rules against detections. First match wins per action
/// type: mute decisions short-circuit; pack override keeps the LAST match so
/// that a trailing "Always -> use pack X" acts as a sensible default.
pub fn evaluate(rules: &[Rule], d: &Detections) -> ResolvedContext {
    let mut out = ResolvedContext::default();
    for r in rules.iter().filter(|r| r.enabled) {
        let hit = match &r.condition {
            Condition::Always => true,
            Condition::MicInUse => d.mic_in_use,
            Condition::NoHeadphones => d.headphones == Some(false),
            Condition::ProcessIs(p) => d
                .foreground_process
                .as_deref()
                .map(|f| f.eq_ignore_ascii_case(p))
                .unwrap_or(false),
        };
        if hit {
            match &r.action {
                Action::Mute => return out, // mute short-circuits
                Action::UsePack(p) => out.pack_override = Some(p.clone()),
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Detections
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct Detections {
    pub mic_in_use: bool,
    pub foreground_process: Option<String>,
    /// Some(true) = headphones, Some(false) = not, None = undetectable.
    pub headphones: Option<bool>,
}

/// Poll everything cheaply. Called on a 500 ms background thread — never on
/// the audio or input hot path.
#[cfg(windows)]
pub fn poll() -> Detections {
    Detections {
        mic_in_use: mic_in_use(),
        foreground_process: foreground_process(),
        headphones: headphones_connected(),
    }
}

#[cfg(not(windows))]
pub fn poll() -> Detections {
    Detections::default()
}

// ---------------------------------------------------------------------------
// Win32: foreground process name
// ---------------------------------------------------------------------------

#[cfg(windows)]
pub fn foreground_process() -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0 == 0 {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return None;
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let res = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(handle);
        if res.is_err() || len == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        Some(
            Path::new(&full)
                .file_name()
                .map(|f| f.to_string_lossy().to_lowercase())
                .unwrap_or(full.to_lowercase()),
        )
    }
}

#[cfg(windows)]
use std::path::Path;

// ---------------------------------------------------------------------------
// Windows: microphone-in-use via CapabilityAccessManager consent store.
//
// HKCU\Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\
//   ConsentStore\microphone\{app}
//     Value = "Allow"
//     LastUsedTimeStart / LastUsedTimeStop (FILETIME, present while in use)
// NonPackaged apps live under ...\microphone\NonPackaged\{app#exe}.
//
// "In use" = some app with Value=Allow has LastUsedTimeStart newer than its
// LastUsedTimeStop. This is the same mechanism many tray meters use; it is
// cheap (registry read) and needs no admin rights.
// ---------------------------------------------------------------------------

#[cfg(windows)]
const MIC_STORE: &str =
    r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";

#[cfg(windows)]
pub fn mic_in_use() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let hkcu = match RegKey::predef(HKEY_CURRENT_USER) {
        k => k,
    };
    let root = match hkcu.open_subkey_with_flags(MIC_STORE, winreg::enums::KEY_READ) {
        Ok(k) => k,
        Err(_) => return false,
    };
    for app_key in root.enum_keys().flatten() {
        let app = match root.open_subkey_with_flags(&app_key, winreg::enums::KEY_READ) {
            Ok(k) => k,
            Err(_) => continue,
        };
        if app_in_use(&app) {
            return true;
        }
        // NonPackaged sub-tree (classic win32 apps)
        if app_key == "NonPackaged" {
            for np_key in app.enum_keys().flatten() {
                if let Ok(np) = app.open_subkey_with_flags(&np_key, winreg::enums::KEY_READ) {
                    if app_in_use(&np) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

#[cfg(windows)]
fn app_in_use(app: &winreg::RegKey) -> bool {
    use winreg::RegValue;

    let allowed: Result<String, _> = app.get_value("Value");
    if allowed.as_deref() != Ok("Allow") {
        return false;
    }
    let start: Option<RegValue> = app.get_raw_value("LastUsedTimeStart").ok();
    let stop: Option<RegValue> = app.get_raw_value("LastUsedTimeStop").ok();
    match (start, stop) {
        (Some(s), Some(t)) => raw_u64(&s) > raw_u64(&t),
        (Some(_), None) => true, // started, never stopped -> in use
        _ => false,
    }
}

#[cfg(windows)]
fn raw_u64(v: &winreg::RegValue) -> u64 {
    match &v.vtype {
        winreg::RegType::REG_QWORD => {
            u64::from_le_bytes(v.bytes.as_slice().try_into().unwrap_or([0; 8]))
        }
        winreg::RegType::REG_DWORD => u32::from_le_bytes(v.bytes.as_slice().try_into().unwrap_or([0; 4])) as u64,
        _ => 0,
    }
}

// ---------------------------------------------------------------------------
// Headphone detection (best-effort).
//
// TODO(Phase 1.1): enumerate render endpoints via IMMDeviceEnumerator and read
// the FormFactor property (Headphones = 3, Headset = 5). Many laptop drivers
// do not expose it, which is why rules treat None as "unknown, rule skipped".
// ---------------------------------------------------------------------------

#[cfg(windows)]
pub fn headphones_connected() -> Option<bool> {
    None // documented stub; see comment above
}

// ---------------------------------------------------------------------------
// Default rule set shown on first launch.
// ---------------------------------------------------------------------------

pub fn default_rules() -> Vec<Rule> {
    vec![
        Rule {
            condition: Condition::MicInUse,
            action: Action::Mute,
            enabled: true,
        },
    ]
}

/// Serialize rules with their detection context for the UI.
pub fn describe(d: &Detections) -> HashMap<&'static str, String> {
    HashMap::from([
        ("mic_in_use", d.mic_in_use.to_string()),
        (
            "foreground_process",
            d.foreground_process.clone().unwrap_or_else(|| "unknown".into()),
        ),
        (
            "headphones",
            match d.headphones {
                Some(true) => "connected".into(),
                Some(false) => "not connected".into(),
                None => "unknown".into(),
            },
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(mic: bool, hp: Option<bool>, proc: Option<&str>) -> Detections {
        Detections {
            mic_in_use: mic,
            headphones: hp,
            foreground_process: proc.map(String::from),
        }
    }

    #[test]
    fn mic_mutes_first() {
        let rules = vec![
            Rule { condition: Condition::MicInUse, action: Action::Mute, enabled: true },
            Rule { condition: Condition::Always, action: Action::UsePack("typewriter".into()), enabled: true },
        ];
        let out = evaluate(&rules, &d(true, None, None));
        assert!(out.muted);
        // no mic -> pack override applies
        let out = evaluate(&rules, &d(false, None, None));
        assert!(!out.muted);
        assert_eq!(out.pack_override.as_deref(), Some("typewriter"));
    }

    #[test]
    fn process_rule_is_case_insensitive() {
        let rules = vec![Rule {
            condition: Condition::ProcessIs("code.exe".into()),
            action: Action::UsePack("clacky".into()),
            enabled: true,
        }];
        let out = evaluate(&rules, &d(false, None, Some("CODE.EXE")));
        assert_eq!(out.pack_override.as_deref(), Some("clacky"));
        let out = evaluate(&rules, &d(false, None, Some("notepad.exe")));
        assert!(out.pack_override.is_none());
    }

    #[test]
    fn disabled_rules_are_skipped() {
        let rules = vec![Rule {
            condition: Condition::Always,
            action: Action::Mute,
            enabled: false,
        }];
        assert!(!evaluate(&rules, &d(true, None, None)).muted);
    }

    #[test]
    fn no_headphones_requires_a_definitive_false() {
        let rules = vec![Rule { condition: Condition::NoHeadphones, action: Action::Mute, enabled: true }];
        assert!(!evaluate(&rules, &d(false, None, None)).muted, "unknown must not mute");
        assert!(evaluate(&rules, &d(false, Some(false), None)).muted);
        assert!(!evaluate(&rules, &d(false, Some(true), None)).muted);
    }
}
