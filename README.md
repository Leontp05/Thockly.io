# Thockly

**Realistic mechanical-keyboard sounds while you type on any keyboard. Windows 10/11.**

> Phase 0 + 1 MVP: global key capture, low-latency audio engine, sound packs,
> spatial panning, pitch/volume jitter, room presets, context rules
> (auto-mute in calls, per-app packs), tray + hotkey, and a playful cartoony
> UI.

## Privacy promise (read this first)

**Thockly never records, stores, logs or transmits what you type.** It only
looks at key *codes*, key *positions* and *timing* — all in memory, never
written to disk, never sent anywhere. Full statement: [docs/PRIVACY.md](docs/PRIVACY.md).

A global keyboard hook can look scary to antivirus tools. That is expected:
Thockly uses the exact same Windows API many macro tools use
(`SetWindowsHookEx(WH_KEYBOARD_LL)`), but it never converts key events into
text and has no code path that could.

## Build from source (Windows)

Prerequisites:

1. **Rust** (MSVC toolchain): <https://rustup.rs> — accept the Visual Studio
   C++ Build Tools prompt.
2. **Node.js** 18+: <https://nodejs.org>
3. **WebView2** (preinstalled on Win 11, most Win 10).
4. Python 3.9+ with `numpy` (only needed to regenerate demo packs).

Steps:

```powershell
# 0. regenerate binary assets that are not committed to git
pip install numpy pillow
python tools/generate_packs.py   # 3 demo packs (deterministic, byte-identical)
python tools/make_icons.py       # app icons (png + ico)

# 1. install UI dependencies
cd ui
npm install

# 2a. run in dev mode (hot-reload UI)
cd ..
cargo tauri dev        # or: npx @tauri-apps/cli@latest dev  from ui/

# 2b. build installers (NSIS + MSI into target/release/bundle/)
cargo tauri build
```

The `packs/` folder must sit next to `src-tauri/` (it does in this repo). In
dev mode the app finds it via relative paths; `tauri.conf.json` already lists
`"resources": ["../packs/**/*"]` so installers ship the packs next to the exe.

## Using Thockly

- **Ctrl+Alt+K** — toggle sounds globally.
- Closing the window keeps Thockly in the **system tray**.
- **Keys tab**: type anywhere and watch the cartoon keyboard bounce; click any
  keycap to preview that sound group; switch packs.
- **Sound tab**: volume, stereo width (left keys sound left!), pitch/volume
  jitter, room presets (Desk / Small Room / Studio), and a **Start with
  Windows** toggle (HKCU Run key — no admin rights).
- **Rules tab**: "IF microphone is in use THEN mute", "IF no headphones THEN
  mute", or "IF app is winword.exe THEN use pack typewriter" — the process
  name is editable on the card, first match wins. When a per-app rule stops
  matching, your previously chosen pack comes back.

## Sound packs

Packs are folders (later: `.thockpack` zips) with a `pack.json` + WAV samples.
Spec: [docs/SOUNDPACK_SPEC.md](docs/SOUNDPACK_SPEC.md). The three built-in
packs are **synthesized** (Python + numpy) impressions of popular switch
characters — great for testing; record your own samples for the real thing.

## FAQ

**My antivirus / SmartScreen warns about the hook.**
Expected for unsigned apps with keyboard hooks. The code is open — audit
`src-tauri/src/input/mod.rs`: it converts nothing to text. Code signing is
planned before public release.

**Sounds are delayed on Bluetooth headphones.**
Bluetooth audio adds 100–200 ms you cannot fix. Use speakers or a wired
connection for the thock feel; a "Bluetooth detected" warning is planned.

**10 keys/second — does it stutter?**
No: all samples are pre-decoded into memory, the mixer is a fixed 32-voice
lock-free pool, and the audio callback never allocates or locks. Latency
percentiles (hook → first rendered sample) print in debug builds every 100
keypresses.

## Repo layout

```
thockly/
├─ docs/           PRIVACY.md, SOUNDPACK_SPEC.md, ARCHITECTURE.md
├─ src-tauri/      Rust: input/ audio/ packs/ context/ + commands, settings
├─ ui/             React + TypeScript + Tailwind (cartoony UI)
├─ packs/          built-in sound packs (generated)
└─ tools/          generate_packs.py (demo packs) + make_icons.py (app icons)
```

## Roadmap

Phase 2 (stats + overlay companion), Phase 3 (keyboard builder + adaptive ML
sound), Phase 4 (community marketplace) — see the project build plan.
