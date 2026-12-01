//! Tauri commands + shared application state.
//!
//! IMPORTANT (verified against tauri 2.13 + wry 0.58 on Windows): commands
//! declared without `async` run INLINE on the WebView2 protocol-handler
//! thread — the main/UI thread. Anything slow here freezes the whole window,
//! so pack installation (decode + bake, up to seconds with a room preset) is
//! spawned onto its own thread inside `set_pack` / `set_room`. The UI never
//! sits on the audio or input hot path regardless: those live on dedicated
//! threads in `main.rs`.

use crate::audio::{dsp::RoomPreset, TriggerOpts};
use crate::context::{self, Detections, ResolvedContext, Rule};
use crate::input::keys;
use crate::packs::{self, SamplePicker};
use crate::settings::{self, Settings};
use serde::Serialize;
use std::sync::{Arc, Mutex};

/// Everything shared between Tauri commands, the consumer thread and the
/// context poller. All locks are short-lived and never taken inside the audio
/// callback.
pub struct AppState {
    pub settings: Mutex<Settings>,
    pub engine: Mutex<crate::audio::AudioEngine>,
    pub detections: Mutex<Detections>,
    pub resolved: Mutex<ResolvedContext>,
    pub picker: Mutex<SamplePicker>,
}

impl AppState {
    pub fn new(engine: crate::audio::AudioEngine, settings: Settings) -> Self {
        Self {
            settings: Mutex::new(settings),
            engine: Mutex::new(engine),
            detections: Mutex::new(Detections::default()),
            resolved: Mutex::new(ResolvedContext::default()),
            picker: Mutex::new(SamplePicker::new()),
        }
    }
}

/// UI-facing pack summary.
#[derive(Serialize)]
pub struct PackInfo {
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    pub license: String,
}

/// Locate the packs directory across dev (`../packs`) and installed layouts.
pub fn find_packs_root() -> Option<std::path::PathBuf> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("packs"));
            candidates.push(dir.parent().map(|p| p.join("packs")).unwrap_or_default());
        }
    }
    candidates.push(std::path::PathBuf::from("packs"));
    candidates.push(std::path::PathBuf::from("../packs"));
    candidates.into_iter().find(|p| p.is_dir())
}

/// Load + bake a pack directory and atomically install it. Never called from
/// the audio callback.
///
/// `persist = true` makes this the user's saved pack choice. Rule-driven
/// installs pass `false`, so a per-app pack never overwrites what the user
/// picked. No lock is held while baking: the consumer thread takes the
/// settings lock on every keypress and would otherwise go silent.
pub fn install_pack_dir(
    state: &AppState,
    dir: &std::path::Path,
    persist: bool,
) -> Result<String, String> {
    let room =
        RoomPreset::from_name(&state.settings.lock().unwrap().room).unwrap_or(RoomPreset::Desk);
    let rate = state.engine.lock().unwrap().sample_rate;
    let (samples, pack) = packs::load_pack(dir, rate, room)?;
    let pack_id = pack.id.clone();
    state.engine.lock().unwrap().install_pack(samples, pack);
    if persist {
        let mut s = state.settings.lock().unwrap();
        s.pack_id = pack_id.clone();
        settings::save(&s).ok();
    }
    Ok(pack_id)
}

/// Which pack should be active: a matching rule's override, else the user's
/// choice, else the first installed pack. A rule naming a pack that is not
/// installed falls back to the user's choice instead of going silent.
pub fn choose_pack_dir(
    installed: &[(std::path::PathBuf, packs::PackManifest)],
    override_id: Option<&str>,
    chosen_id: &str,
) -> Option<std::path::PathBuf> {
    let find = |id: &str| {
        installed
            .iter()
            .find(|(_, m)| m.id == id)
            .map(|(d, _)| d.clone())
    };
    let by_rule = override_id.and_then(find);
    let by_user = (!chosen_id.is_empty()).then(|| find(chosen_id)).flatten();
    by_rule.or(by_user).or_else(|| installed.first().map(|(d, _)| d.clone()))
}

/// Directory of the pack that should be active right now (see `choose_pack_dir`).
pub fn active_pack_dir(state: &AppState) -> Result<std::path::PathBuf, String> {
    let (override_id, chosen_id) = {
        let o = state.resolved.lock().unwrap().pack_override.clone();
        let c = state.settings.lock().unwrap().pack_id.clone();
        (o, c)
    };
    let root = find_packs_root().ok_or("packs folder not found")?;
    let installed = packs::list_installed(&root);
    let dir = choose_pack_dir(&installed, override_id.as_deref(), &chosen_id)
        .ok_or("no packs found")?;
    Ok(dir)
}

/// Install the pack the rules say should be active right now (without
/// touching the saved choice). Called when the rule override changes, so
/// leaving an app with its own pack switches back to the user's pack.
pub fn apply_active_pack(state: &Arc<AppState>) -> Result<String, String> {
    let dir = active_pack_dir(state)?;
    install_pack_dir(state, &dir, false)
}

/// Trigger a key sound programmatically (used by the UI preview and tests).
pub fn trigger_key(state: &AppState, vk: u32, is_down: bool) -> Result<(), String> {
    let logical = keys::logical_key(vk).ok_or("unsupported key code")?;
    let (vol, width, pj, vj) = {
        let s = state.settings.lock().unwrap();
        (s.volume, s.stereo_width, s.pitch_jitter_cents, s.volume_jitter)
    };
    let engine = state.engine.lock().unwrap();
    let mut picker = state.picker.lock().unwrap();
    engine.with_pack(|st| {
        let pack = &st.pack;
        let Some(group) = pack.group_for_key(logical) else { return };
        let Some(idx) = picker.pick(pack, group, is_down) else { return };
        let base = pack.defaults.volume * vol * if is_down { 1.0 } else { 0.45 };
        let jitter = 1.0 - rand::random::<f32>() * vj;
        let gain = (base * jitter).clamp(0.0, 1.0);
        let pan = (keys::physical_x(logical) * 2.0 - 1.0) * width;
        let pitch = (rand::random::<f32>() * 2.0 - 1.0) * pj;
        engine.trigger(TriggerOpts {
            sample_idx: idx,
            gain,
            pan,
            pitch_cents: pitch,
            t_us: crate::audio::audio_now_us(),
        });
    });
    Ok(())
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct AppStateDto {
    pub settings: Settings,
    pub packs: Vec<PackInfo>,
    pub current_pack: PackInfo,
    pub context: std::collections::HashMap<&'static str, String>,
    pub muted_by_rules: bool,
}

#[tauri::command]
pub fn get_app_state(state: tauri::State<'_, Arc<AppState>>) -> Result<AppStateDto, String> {
    let s = state.settings.lock().unwrap().clone();
    let packs_root = find_packs_root();
    let installed = packs_root
        .map(|p| packs::list_installed(&p))
        .unwrap_or_default();
    let pack_infos: Vec<PackInfo> = installed
        .iter()
        .map(|(_, m)| PackInfo {
            id: m.id.clone(),
            name: m.name.clone(),
            author: m.author.clone(),
            description: m.description.clone(),
            license: m.license.clone(),
        })
        .collect();

    let engine = state.engine.lock().unwrap();
    let current = engine.with_pack(|st| PackInfo {
        id: st.pack.id.clone(),
        name: st.pack.name.clone(),
        author: st.pack.author.clone(),
        description: st.pack.description.clone(),
        license: st.pack.license.clone(),
    });
    drop(engine);

    let ctx = state.detections.lock().unwrap().clone();
    let muted = state.resolved.lock().unwrap().muted;

    Ok(AppStateDto {
        settings: s,
        packs: pack_infos,
        current_pack: current,
        context: context::describe(&ctx),
        muted_by_rules: muted,
    })
}

#[tauri::command]
pub fn set_enabled(state: tauri::State<'_, Arc<AppState>>, enabled: bool) -> Result<(), String> {
    {
        let mut s = state.settings.lock().unwrap();
        s.enabled = enabled;
        settings::save(&s).ok();
    }
    if !enabled {
        state.engine.lock().unwrap().all_off();
    }
    Ok(())
}

#[tauri::command]
pub fn set_volume(state: tauri::State<'_, Arc<AppState>>, volume: f32) -> Result<(), String> {
    let mut s = state.settings.lock().unwrap();
    s.volume = volume.clamp(0.0, 1.0);
    settings::save(&s).ok();
    Ok(())
}

#[tauri::command]
pub fn set_stereo_width(state: tauri::State<'_, Arc<AppState>>, width: f32) -> Result<(), String> {
    let mut s = state.settings.lock().unwrap();
    s.stereo_width = width.clamp(0.0, 1.0);
    settings::save(&s).ok();
    Ok(())
}

#[tauri::command]
pub fn set_jitter(
    state: tauri::State<'_, Arc<AppState>>,
    pitch_cents: f32,
    volume_jitter: f32,
) -> Result<(), String> {
    let mut s = state.settings.lock().unwrap();
    s.pitch_jitter_cents = pitch_cents.clamp(0.0, 100.0);
    s.volume_jitter = volume_jitter.clamp(0.0, 0.5);
    settings::save(&s).ok();
    Ok(())
}

#[tauri::command]
pub fn set_room(state: tauri::State<'_, Arc<AppState>>, room: String) -> Result<(), String> {
    if RoomPreset::from_name(&room).is_none() {
        return Err(format!("unknown room preset '{room}'"));
    }
    {
        let mut s = state.settings.lock().unwrap();
        s.room = room;
        settings::save(&s).ok();
    }
    // Re-bake the pack that is active right now (a rule's override or the
    // user's choice). The bake can take seconds, so it runs off the UI
    // thread (see bake_off_thread).
    let dir = active_pack_dir(&state)?;
    bake_off_thread(&state, dir, false);
    Ok(())
}

#[tauri::command]
pub fn list_packs() -> Result<Vec<PackInfo>, String> {
    let root = find_packs_root().ok_or("packs folder not found")?;
    Ok(packs::list_installed(&root)
        .into_iter()
        .map(|(_, m)| PackInfo {
            id: m.id,
            name: m.name,
            author: m.author,
            description: m.description,
            license: m.license,
        })
        .collect())
}

#[tauri::command]
pub fn set_pack(state: tauri::State<'_, Arc<AppState>>, pack_id: String) -> Result<(), String> {
    let root = find_packs_root().ok_or("packs folder not found")?;
    let dir = packs::list_installed(&root)
        .into_iter()
        .find(|(_, m)| m.id == pack_id)
        .map(|(d, _)| d)
        .ok_or(format!("pack '{pack_id}' not found"))?;
    bake_off_thread(&state, dir, true);
    Ok(())
}

/// Bake + install a pack on a background thread so the UI thread (where sync
/// commands execute on Windows) never blocks for the bake. Triggers and
/// in-flight voices keep using the previous ArcSwap snapshot meanwhile.
/// Two overlapping installs resolve last-write-wins — acceptable for Phase 1.
fn bake_off_thread(state: &Arc<AppState>, dir: std::path::PathBuf, persist: bool) {
    let st = state.clone();
    let _ = std::thread::Builder::new()
        .name("thockly-packload".into())
        .spawn(move || {
            if let Err(e) = install_pack_dir(&st, &dir, persist) {
                eprintln!("[thockly] pack install failed: {e}");
            }
        });
}

#[tauri::command]
pub fn preview_key(state: tauri::State<'_, Arc<AppState>>, group: String) -> Result<(), String> {
    // Lock order discipline: settings -> engine (see ARCHITECTURE.md).
    let vol = state.settings.lock().unwrap().volume;
    let engine = state.engine.lock().unwrap();
    engine.with_pack(|st| {
        let Some(gs) = st.pack.groups.get(&group) else { return };
        if gs.down.is_empty() {
            return;
        }
        engine.trigger(TriggerOpts {
            sample_idx: gs.down[0],
            gain: (st.pack.defaults.volume * vol).clamp(0.0, 1.0),
            pan: 0.0,
            pitch_cents: 0.0,
            t_us: crate::audio::audio_now_us(),
        });
    });
    Ok(())
}

#[tauri::command]
pub fn get_rules(state: tauri::State<'_, Arc<AppState>>) -> Result<Vec<Rule>, String> {
    Ok(state.settings.lock().unwrap().rules.clone())
}

#[tauri::command]
pub fn set_rules(state: tauri::State<'_, Arc<AppState>>, rules: Vec<Rule>) -> Result<(), String> {
    let prev_override = state.resolved.lock().unwrap().pack_override.clone();
    {
        let mut s = state.settings.lock().unwrap();
        s.rules = rules;
        settings::save(&s).ok();
    }
    // Re-evaluate immediately so the effect is instant.
    let d = state.detections.lock().unwrap().clone();
    let resolved = {
        let s = state.settings.lock().unwrap();
        context::evaluate(&s.rules, &d)
    };
    if resolved.muted {
        state.engine.lock().unwrap().all_off();
    }
    state.resolved.lock().unwrap().clone_from(&resolved);
    // A new or edited rule can change which pack applies right now.
    if resolved.pack_override != prev_override {
        let dir = active_pack_dir(&state)?;
        bake_off_thread(&state, dir, false);
    }
    Ok(())
}

#[tauri::command]
pub fn set_start_with_windows(
    state: tauri::State<'_, Arc<AppState>>,
    enabled: bool,
) -> Result<(), String> {
    // Registry first: if that fails we do not persist a setting the system
    // will not honor.
    settings::apply_start_with_windows(enabled)?;
    let mut s = state.settings.lock().unwrap();
    s.start_with_windows = enabled;
    settings::save(&s).ok();
    Ok(())
}

#[tauri::command]
pub fn get_context(state: tauri::State<'_, Arc<AppState>>) -> Result<ContextDto, String> {
    let d = state.detections.lock().unwrap().clone();
    let r = state.resolved.lock().unwrap().clone();
    Ok(ContextDto {
        mic_in_use: d.mic_in_use,
        foreground_process: d.foreground_process,
        headphones: d.headphones,
        muted_by_rules: r.muted,
        pack_override: r.pack_override,
    })
}

#[derive(Serialize)]
pub struct ContextDto {
    pub mic_in_use: bool,
    pub foreground_process: Option<String>,
    pub headphones: Option<bool>,
    pub muted_by_rules: bool,
    pub pack_override: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn installed() -> Vec<(std::path::PathBuf, packs::PackManifest)> {
        ["a", "b", "c"]
            .iter()
            .map(|id| {
                let m = packs::PackManifest {
                    spec_version: 1,
                    id: id.to_string(),
                    name: id.to_string(),
                    author: String::new(),
                    license: String::new(),
                    description: String::new(),
                    sample_rate: 48_000,
                    defaults: packs::PackDefaults { volume: 1.0, pitch_jitter_cents: 0.0, volume_jitter: 0.0 },
                    groups: HashMap::new(),
                    key_map: HashMap::new(),
                    fallback_group: "alpha".into(),
                };
                (std::path::PathBuf::from(id), m)
            })
            .collect()
    }

    fn id_of(dir: &std::path::Path) -> &str {
        dir.to_str().unwrap()
    }

    /// A rule's pack wins while it matches, the user's own pack comes back
    /// when it stops, and a rule naming a missing pack cannot silence the app.
    #[test]
    fn rule_pack_overrides_then_yields_to_user_choice() {
        let p = installed();
        let user = "c";
        assert_eq!(id_of(&choose_pack_dir(&p, Some("a"), user).unwrap()), "a");
        assert_eq!(id_of(&choose_pack_dir(&p, None, user).unwrap()), "c", "override gone -> user's pack");
        assert_eq!(id_of(&choose_pack_dir(&p, Some("missing"), user).unwrap()), "c", "unknown rule pack -> user's pack");
        assert_eq!(id_of(&choose_pack_dir(&p, None, "").unwrap()), "a", "no choice yet -> first pack");
        assert_eq!(id_of(&choose_pack_dir(&p, Some("missing"), "also-missing").unwrap()), "a");
        assert!(choose_pack_dir(&[], None, "").is_none());
    }
}
