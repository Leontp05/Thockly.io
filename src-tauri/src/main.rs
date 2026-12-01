//! Thockly — Phase 0 + 1 MVP entry point.
//!
//! Startup order (see docs/ARCHITECTURE.md for the full thread diagram):
//!   1. audio engine (cpal/WASAPI stream)
//!   2. global keyboard hook (its own thread + message loop)
//!   3. consumer thread: key events -> voice triggers
//!   4. context poller: 500 ms cadence, evaluates rules
//!   5. tray + global hotkey
//!   6. initial pack install (baked at the device sample rate)
//!
//! PRIVACY (stated once here, enforced everywhere): Thockly never records,
//! stores, logs or transmits typed characters. Only key codes, physical key
//! positions and timing are used, in memory only. See docs/PRIVACY.md.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod commands;
mod context;
mod input;
mod packs;
mod settings;

use commands::AppState;
use std::sync::Arc;
use tauri::Manager;

fn main() {
    // ---- Settings ---------------------------------------------------------
    let app_settings = settings::load();
    // Re-apply the Run entry so it always points at the current exe (dev
    // builds, moved installs). Best-effort: a failure must not block startup.
    if app_settings.start_with_windows {
        let _ = settings::apply_start_with_windows(true);
    }

    // ---- Audio engine (must come first: it reports the device sample rate)
    let engine = match audio::AudioEngine::new() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("[thockly] fatal: {e}");
            std::process::exit(1);
        }
    };
    let state = Arc::new(AppState::new(engine, app_settings));

    tauri::Builder::default()
        .manage(state.clone())
        .invoke_handler(tauri::generate_handler![
            commands::get_app_state,
            commands::set_enabled,
            commands::set_volume,
            commands::set_stereo_width,
            commands::set_jitter,
            commands::set_room,
            commands::list_packs,
            commands::set_pack,
            commands::preview_key,
            commands::get_rules,
            commands::set_rules,
            commands::get_context,
            commands::set_start_with_windows,
        ])
        .setup(move |app| {
            let handle = app.handle().clone();

            // ---- Global keyboard hook + consumer thread --------------------
            // The hook stays installed for the process lifetime (nothing ever
            // sends WM_QUIT to its thread); we only need the event receiver.
            let _hook = input::install()
                .map_err(|e| format!("cannot install keyboard hook (another instance running?): {e}"))?;
            let rx = _hook.receiver().clone();
            let consumer_state = state.clone();
            std::thread::Builder::new()
                .name("thockly-consumer".into())
                .spawn(move || {
                    // NOTE: the hook handle stays alive for the process
                    // lifetime; the receiver drains forever.
                    for ev in rx {
                        let (enabled, vol, width, pj, vj) = {
                            let s = consumer_state.settings.lock().unwrap();
                            (s.enabled, s.volume, s.stereo_width, s.pitch_jitter_cents, s.volume_jitter)
                        };
                        if !enabled {
                            continue;
                        }
                        if consumer_state.resolved.lock().unwrap().muted {
                            continue;
                        }
                        if let Some(logical) = input::keys::logical_key(ev.vk) {
                            let engine = consumer_state.engine.lock().unwrap();
                            let mut picker = consumer_state.picker.lock().unwrap();
                            engine.with_pack(|st| {
                                let pack = &st.pack;
                                let Some(group) = pack.group_for_key(logical) else { return };
                                let Some(idx) = picker.pick(pack, group, ev.is_down) else { return };
                                let base = pack.defaults.volume * vol * if ev.is_down { 1.0 } else { 0.45 };
                                let jitter = 1.0 - rand::random::<f32>() * vj;
                                let gain = (base * jitter).clamp(0.0, 1.0);
                                // Equal-power pan from the physical QWERTY position.
                                let pan = (input::keys::physical_x(logical) * 2.0 - 1.0) * width;
                                let pitch = (rand::random::<f32>() * 2.0 - 1.0) * pj;
                                engine.trigger(audio::TriggerOpts {
                                    sample_idx: idx,
                                    gain,
                                    pan,
                                    pitch_cents: pitch,
                                    t_us: ev.t_us,
                                });
                            });
                        }
                    }
                })?;

            // ---- Context poller (cheap, 500 ms) -----------------------------
            let ctx_state = state.clone();
            std::thread::Builder::new()
                .name("thockly-context".into())
                .spawn(move || loop {
                    let d = context::poll();
                    let resolved = {
                        let s = ctx_state.settings.lock().unwrap();
                        context::evaluate(&s.rules, &d)
                    };
                    *ctx_state.detections.lock().unwrap() = d;
                    let pack_override_changed = {
                        let mut r = ctx_state.resolved.lock().unwrap();
                        let changed = r.pack_override != resolved.pack_override;
                        *r = resolved.clone();
                        changed
                    };
                    if resolved.muted {
                        ctx_state.engine.lock().unwrap().all_off();
                    }
                    // Pack override from rules: install whichever pack applies
                    // now — the rule's pack when a rule matches, the user's
                    // own pack again once it stops matching.
                    if pack_override_changed {
                        match commands::apply_active_pack(&ctx_state) {
                            Ok(id) => println!("[thockly] rule pack switch -> '{id}'"),
                            Err(e) => eprintln!("[thockly] rule pack switch failed: {e}"),
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(500));
                })?;

            // ---- Tray icon ---------------------------------------------------
            use tauri::menu::{Menu, MenuItem};
            use tauri::tray::TrayIconBuilder;

            let show_item = MenuItem::with_id(&handle, "show", "Open Thockly", true, None::<&str>)?;
            let toggle_item = MenuItem::with_id(&handle, "toggle", "Toggle sounds (Ctrl+Alt+K)", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(&handle, "quit", "Quit Thockly", true, None::<&str>)?;
            let menu = Menu::with_items(&handle, &[&show_item, &toggle_item, &quit_item])?;

            TrayIconBuilder::with_id("thockly-tray")
                .icon(handle.default_window_icon().expect("app icon missing").clone())
                .tooltip("Thockly — keyboard sounds, zero keylogging")
                .menu(&menu)
                // Left click reopens the window (closing it only hides it);
                // right click opens the menu, as Windows users expect.
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| {
                    match event.id().as_ref() {
                        "show" => show_main_window(app),
                        "toggle" => toggle_sounds(app),
                        "quit" => app.exit(0),
                        _ => {}
                    }
                })
                .on_tray_icon_event(|tray, event| {
                    if let tauri::tray::TrayIconEvent::Click {
                        button: tauri::tray::MouseButton::Left,
                        button_state: tauri::tray::MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main_window(tray.app_handle());
                    }
                })
                .build(&handle)?;

            // ---- Global hotkey: Ctrl+Alt+K ----------------------------------
            use global_hotkey::hotkey::{Code, HotKey, Modifiers};
            use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager};

            if let Ok(manager) = GlobalHotKeyManager::new() {
                let hotkey = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyK);
                if manager.register(hotkey).is_err() {
                    eprintln!("[thockly] hotkey Ctrl+Alt+K unavailable (in use by another app)");
                }
                // Keep the manager alive forever (dropping it unregisters).
                std::mem::forget(manager);
                let hk_state = state.clone();
                std::thread::Builder::new()
                    .name("thockly-hotkey".into())
                    .spawn(move || {
                        let rx = GlobalHotKeyEvent::receiver();
                        while let Ok(ev) = rx.recv() {
                            // global-hotkey also emits `Released` once the keys
                            // go up; toggling on both events would flip twice
                            // per press and cancel out.
                            if ev.state == global_hotkey::HotKeyState::Pressed {
                                toggle_sounds_state(&hk_state);
                            }
                        }
                    })?;
            }

            // ---- Initial pack install ---------------------------------------
            let init_state = state.clone();
            // The resolved override is still None here, so this loads the
            // user's chosen pack (or the first found); the first context poll
            // installs a rule's pack if one matches already.
            match commands::active_pack_dir(&init_state) {
                Ok(dir) => match commands::install_pack_dir(&init_state, &dir, false) {
                    Ok(id) => println!("[thockly] pack '{id}' loaded"),
                    Err(e) => eprintln!("[thockly] pack load failed: {e}"),
                },
                Err(e) => eprintln!("[thockly] {e}"),
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps Thockly running in the tray.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running Thockly");
}

/// Bring the main window back (closing it only hides it) and focus it.
fn show_main_window(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

/// Toggle from the tray (needs the app handle).
fn toggle_sounds(app: &tauri::AppHandle) {
    let state: tauri::State<'_, Arc<AppState>> = app.state();
    toggle_sounds_state(&state);
}

/// Toggle shared logic.
fn toggle_sounds_state(state: &Arc<AppState>) {
    let now = {
        let mut s = state.settings.lock().unwrap();
        s.enabled = !s.enabled;
        settings::save(&s).ok();
        s.enabled
    };
    if !now {
        state.engine.lock().unwrap().all_off();
    }
    println!("[thockly] sounds {}", if now { "ON" } else { "OFF" });
}
