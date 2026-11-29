# Thockly Privacy Statement

**TL;DR: Thockly never records, stores, logs, or transmits what you type.
Ever.**

## What the keyboard hook sees

Thockly installs a Windows low-level keyboard hook
(`SetWindowsHookEx(WH_KEYBOARD_LL)`). For every key event it reads exactly
three integers plus a timestamp:

| Field | Example | Used for |
|---|---|---|
| virtual-key code | `0x41` (KeyA) | choosing the sound group |
| scan code | `0x1E` | (reserved; not used in v1) |
| down/up flag | `true/false` | down vs. up sounds |
| timestamp | QPC microseconds | latency stats, jitter cadence |

There is **no code path** that converts key events into characters, captures
window text, reads the clipboard, or writes key data to disk or network. You
can verify this in `src-tauri/src/input/` — it is the smallest module in the
project on purpose.

## What is stored

- `%APPDATA%/Thockly/config.json` — your settings and rules (volume, pack id,
  rule list). Contains no key data.
- Phase 2 stats will store **timing aggregates only** (WPM, backspace ratio),
  never text, with a "delete all stats" button.

## Foreground app detection

To support rules like "use the typewriter pack in Word", Thockly reads the
foreground **process name** (e.g. `winword.exe`) every 500 ms. Window titles,
document contents and browsing history are never read or stored.

## Microphone detection

To mute itself during calls, Thockly reads Windows' CapabilityAccessManager
consent store (a registry flag) to learn *whether* any app currently uses the
microphone. Thockly itself never opens the microphone and never listens.

## Network

None in Phases 0–1. The app makes no network requests. (The Phase 4
marketplace will be opt-in and documented separately.)

## Open source

The core is intended to be MIT/Apache-2.0 licensed precisely so this
statement can be audited rather than trusted.
