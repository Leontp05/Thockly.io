# Thockly Architecture (Phase 0 + 1)

## Thread map

```
                 +---------------------------+
                 | hook thread (own msg loop)|
                 | SetWindowsHookExW(LL)     |
                 | ~1us callback:            |
                 |  vk/scan/flag/QPC-time    |
                 +------------+--------------+
                              | crossbeam bounded(512) try_send
                              v
                 +---------------------------+
   500 ms cadence| consumer thread           |
 +-----------+   |  - drop if muted/off      |
 | context   |   |  - pack + group lookup    |
 | poller    |   |  - jitter, pan, pitch     |
 | (process, |   |  - engine.trigger()       |
 | mic, rules)|  +------------+--------------+
 +-----+-----+                | lock-free atomics (voice pool)
       |                      v
       |           +---------------------------+
       |           | audio callback (WASAPI)   |
       |           | no alloc, no lock         |
       |           | ArcSwap state snapshot    |
       |           | 32 voices, equal-power pan|
       |           | pushes latency -> rtrb    |
       |           +---------------------------+
       v
   rules -> resolved (mute / pack override), engine.all_off() when muted
```

Other threads: Tauri main/event loop (UI + tray + commands), latency-stats
drainer, hotkey listener. Pack loading happens on the thread that asked
(command handler or context poller), never on the audio path.

## Key design decisions

1. **Never block the hook.** The hook callback does an atomic table write and
   a `try_send` into a bounded channel. Full queue = dropped event, never a
   blocked hook. Auto-repeat is swallowed in the hook via a 256-slot atomic
   "held" table.

2. **Latency is the product.** Samples are decoded, resampled to the device
   rate, room-processed ("baked") and normalized at pack load. The audio
   callback only mixes pre-baked PCM. Debug builds print p50/p95/p99 of
   hook→first-render every 100 presses (rtrb SPSC ring from the callback).
   Target: < 10 ms on typical hardware; WASAPI shared mode usually lands
   ~5-15 ms depending on the device buffer. Exclusive mode is a later option.

3. **Lock-free audio callback.** `EngineState` (sample table + pack metadata)
   lives behind `arc_swap::ArcSwap`: pack switching is one atomic pointer
   store, zero glitch. Voices are pure atomics (`active` published with
   Release, consumed with Acquire, so a voice is never half-initialized).
   Voice stealing is round-robin when all 32 voices are busy.

4. **UI off the hot path.** React talks to Tauri commands only. Key events
   never touch the UI thread. Lock discipline: `settings -> engine` order
   everywhere; the consumer never holds a lock while the context poller wants
   it in the opposite order.

5. **Privacy by construction.** The input module produces only
   `{vk, scan, is_down, t_us}`. No string conversion exists anywhere in the
   event path. See docs/PRIVACY.md.

## Module guide (src-tauri/src/)

| Module | Role |
|---|---|
| `input/` | hook install, KeyEvent, auto-repeat suppression, VK→logical-name map, QWERTY pan table |
| `audio/` | cpal stream, 32-voice mixer, equal-power pan, linear-interp pitch, room DSP (`dsp.rs`), latency stats |
| `packs/` | manifest parse + strict validation, decode→bake pipeline, round-robin `SamplePicker` |
| `context/` | foreground process, mic-in-use (ConsentStore registry), rules engine (`Condition`/`Action`), 500 ms poller decisions |
| `settings.rs` | `%APPDATA%/Thockly/config.json` persistence |
| `commands.rs` | `AppState` + all `#[tauri::command]`s |
| `main.rs` | startup ordering, tray, Ctrl+Alt+K hotkey, consumer/poller threads |

## Known limitations (Phase 1)

- Headphone detection is best-effort: the default render endpoint's
  FormFactor property (Headphones/Headset vs Speakers); drivers that omit it
  yield "unknown" and `no_headphones` rules stay skipped.
- Room reverb is baked per sample, so tails do not overlap between presses
  (per-press send FX comes in Phase 3's builder DSP chain).
- OGG packs not yet supported (WAV only); spec reserves the extension.
- Up-stroke sounds reuse down samples at 45% gain when a pack omits `up`.
- Rule-driven pack installs never overwrite the user's saved pack choice;
  two overlapping installs (UI click + rule flip in the same instant) resolve
  last-write-wins.
