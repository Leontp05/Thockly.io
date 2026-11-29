//! Tauri commands + shared application state.
//!
//! The UI NEVER sits on the audio or input hot path: every command here runs
//! on Tauri's IPC thread pool, and the only things it can do are settings
//! changes, pack switches (baked off-thread in practice) and previews.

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

/// Load + bake a pack directory and atomically install it. Called from
/// commands (IPC thread) or during startup — never from the audio callback.
pub fn install_pack_dir(state: &AppState, dir: &std::path::Path) -> Result<String, String> {
    let (room, settings_lock) = {
        let s = state.settings.lock().unwrap();
        (RoomPreset::from_name(&s.room).unwrap_or(RoomPreset::Desk), s)
    };
    let rate = state.engine.lock().unwrap().sample_rate;
    let (samples, pack) = packs::load_pack(dir, rate, room)?;
    let pack_id = pack.id.clone();
    state.engine.lock().unwrap().install_pack(samples, pack);
    // Persist the selection.
    {
        let mut s = settings_lock;
        s.pack_id = pack_id.clone();
        settings::save(&s).ok();
    }
    Ok(pack_id)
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
    // Re-bake the current pack with the new room (pack id drives reload).
    let pack_id = state.settings.lock().unwrap().pack_id.clone();
    let packs_root = find_packs_root().ok_or("packs folder not found")?;
    let installed = packs::list_installed(&packs_root);
    let dir = installed
        .into_iter()
        .find(|(_, m)| m.id == pack_id)
        .map(|(d, _)| d)
        .ok_or("current pack not found on disk")?;
    install_pack_dir(&state, &dir)?;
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
    install_pack_dir(&state, &dir)?;
    Ok(())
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
    *state.resolved.lock().unwrap() = resolved;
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

/// Helper for code paths that hold `Arc<AppState>` directly (startup threads).
pub fn install_pack_dir_arc(state: &Arc<AppState>, dir: &std::path::Path) -> Result<String, String> {
    install_pack_dir(state, dir)
}
