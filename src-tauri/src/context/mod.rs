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
                Action::Mute => {
                    out.muted = true;
                    return out; // mute short-circuits
                }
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
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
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
// "In use" = some app has LastUsedTimeStart newer than its LastUsedTimeStop
// (Stop stays 0 while the mic is open). No per-app "Allow" value is required:
// recent Windows 11 builds omit it for desktop apps (see `mic_in_use_decision`).
// This is the same mechanism many tray meters use; it is cheap (registry read)
// and needs no admin rights.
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

    let value: Option<String> = app.get_value("Value").ok();
    let start: Option<RegValue> = app.get_raw_value("LastUsedTimeStart").ok();
    let stop: Option<RegValue> = app.get_raw_value("LastUsedTimeStop").ok();
    mic_in_use_decision(
        value.as_deref(),
        start.as_ref().map(raw_u64),
        stop.as_ref().map(raw_u64),
    )
}

/// Decision core for one consent-store entry, kept pure so it is testable:
/// the microphone is in use iff a `LastUsedTimeStart` is newer than the last
/// `LastUsedTimeStop` (Windows keeps Stop at 0 while the mic is open).
///
/// `value` is the per-app consent ("Allow"/"Deny") *when Windows wrote one*.
/// It must NOT be required to be "Allow": recent Windows 11 builds create
/// `NonPackaged` entries (Chrome, desktop Zoom, Discord, ...) with no `Value`
/// name at all, and requiring "Allow" silently disabled detection for every
/// desktop app on those builds. A denied app never gets a Start, so only an
/// explicit "Deny" is a veto.
fn mic_in_use_decision(value: Option<&str>, start: Option<u64>, stop: Option<u64>) -> bool {
    if matches!(value, Some(v) if v.eq_ignore_ascii_case("Deny")) {
        return false;
    }
    match (start, stop) {
        (Some(s), Some(t)) => s > t,
        (Some(_), None) => true, // started, never stopped -> in use
        _ => false,
    }
}

#[cfg(windows)]
fn raw_u64(v: &winreg::RegValue) -> u64 {
    use winreg::enums::RegType;
    match v.vtype {
        RegType::REG_QWORD => {
            u64::from_le_bytes(v.bytes.as_slice().try_into().unwrap_or([0; 8]))
        }
        RegType::REG_DWORD => u32::from_le_bytes(v.bytes.as_slice().try_into().unwrap_or([0; 4])) as u64,
        _ => 0,
    }
}

// ---------------------------------------------------------------------------
// Headphone detection (best-effort).
//
// Reads the FormFactor property of the default render endpoint via
// IMMDeviceEnumerator: Headphones (3) or Headset (5) => Some(true), anything
// else identifiable (e.g. Speakers = 1) => Some(false). Many laptop drivers
// do not expose a useful FormFactor (or report Speakers for wired jacks),
// which is why rules treat None as "unknown, rule skipped".
// ---------------------------------------------------------------------------

/// Map an EndpointFormFactor value to "is this private listening?".
/// Digital/HDMI/line-out and unknown values get no verdict, so a rule can
/// never mute by accident on an endpoint we do not understand.
#[cfg(any(windows, test))]
fn classify_form_factor(form_factor: Option<u32>) -> Option<bool> {
    const SPEAKERS: u32 = 1;
    const HEADPHONES: u32 = 3;
    const HEADSET: u32 = 5;
    match form_factor {
        Some(HEADPHONES | HEADSET) => Some(true),
        Some(SPEAKERS) => Some(false),
        _ => None,
    }
}

#[cfg(windows)]
pub fn headphones_connected() -> Option<bool> {
    use windows::core::{GUID, PROPVARIANT};
    use windows::core::imp::VT_UI4;
    use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
    };
    use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
    use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, PROPERTYKEY};

    // DEVPKEY_Device_FormFactor (the `windows` crate does not ship this key).
    const PKEY_DEVICE_FORM_FACTOR: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e),
        pid: 0,
    };

    unsafe {
        // The 500 ms poller thread owns its COM apartment; S_OK / S_FALSE are
        // both fine and RPC_E_CHANGED_MODE only means it is already initialized.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let store: IPropertyStore = device.OpenPropertyStore(STGM_READ).ok()?;

        let mut pv: PROPVARIANT = store.GetValue(&PKEY_DEVICE_FORM_FACTOR).ok()?;
        // The raw view is a tagged union; we only touch `ulVal` when the
        // tag says VT_UI4. Reading a union field is the only unsafe part.
        let raw = *pv.as_raw();
        let form = if raw.Anonymous.Anonymous.vt == VT_UI4 {
            Some(raw.Anonymous.Anonymous.Anonymous.ulVal)
        } else {
            None
        };
        let _ = PropVariantClear(&mut pv);
        classify_form_factor(form)
    }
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

    #[test]
    fn headphone_detection_is_conservative() {
        let c = super::classify_form_factor;
        assert_eq!(c(Some(3)), Some(true), "headphones");
        assert_eq!(c(Some(5)), Some(true), "headset");
        assert_eq!(c(Some(1)), Some(false), "speakers");
        assert_eq!(c(Some(9)), None, "digital / HDMI -> no verdict");
        assert_eq!(c(None), None, "property missing -> no verdict");
    }

    /// Regression: detection used to require a per-app `Value == "Allow"`,
    /// which recent Windows 11 builds never write for desktop apps.
    #[test]
    fn mic_detection_does_not_require_a_per_app_allow_value() {
        // no `Value` name at all (Windows 11 NonPackaged entries)
        assert!(!mic_in_use_decision(None, None, None), "never used -> idle");
        assert!(!mic_in_use_decision(None, Some(100), Some(200)), "stopped -> idle");
        assert!(mic_in_use_decision(None, Some(300), Some(200)), "start newer than stop -> in use");
        assert!(mic_in_use_decision(None, Some(300), Some(0)), "Stop stays 0 while the mic is open");
        // explicit consent entries
        assert!(mic_in_use_decision(Some("Allow"), Some(300), Some(0)));
        assert!(!mic_in_use_decision(Some("Deny"), Some(300), Some(0)));
    }
}
