# Thockly Sound Pack Spec — v1

A sound pack is a **folder** (later also a zipped `.thockpack`) containing a
`pack.json` manifest and audio files.

## Layout

```
my-pack/
├─ pack.json
├─ a1.wav  a2.wav  a3.wav   (alpha round-robin, key-down)
├─ au1.wav                  (alpha key-up)
├─ space_d.wav  space_u.wav
├─ enter_d.wav  enter_u.wav
├─ bksp_d.wav   bksp_u.wav
└─ mod_d.wav    mod_u.wav
```

## pack.json

```json
{
  "spec_version": 1,
  "id": "my-pack",
  "name": "My Pack",
  "author": "You",
  "license": "CC0",
  "description": "One line shown in the gallery.",
  "sample_rate": 48000,
  "defaults": {
    "volume": 0.9,
    "pitch_jitter_cents": 15,
    "volume_jitter": 0.06
  },
  "groups": {
    "alpha":     { "down": ["a1.wav", "a2.wav", "a3.wav"], "up": ["au1.wav"] },
    "space":     { "down": ["space_d.wav"], "up": ["space_u.wav"] },
    "enter":     { "down": ["enter_d.wav"], "up": ["enter_u.wav"] },
    "backspace": { "down": ["bksp_d.wav"], "up": ["bksp_u.wav"] },
    "modifier":  { "down": ["mod_d.wav"], "up": ["mod_u.wav"] }
  },
  "key_map": {
    "KeyA": "alpha",
    "Space": "space",
    "Enter": "enter",
    "Backspace": "backspace",
    "ShiftLeft": "modifier"
  },
  "fallback_group": "alpha"
}
```

## Field reference

| Field | Required | Rules |
|---|---|---|
| `spec_version` | yes | must be `1` |
| `id` | yes | stable identifier, unique in a marketplace |
| `name`, `author`, `license`, `description` | yes | shown in the UI; only CC0 / owned-rights packs may be redistributed |
| `sample_rate` | yes | `44100` or `48000`; every WAV must match it |
| `defaults.volume` | yes | 0.0–1.0 master scale |
| `defaults.pitch_jitter_cents` | yes | per-press random pitch in ±cents (anti "machine gun") |
| `defaults.volume_jitter` | yes | per-press random gain 0.0–0.5 |
| `groups` | yes | map of group name → `{down: [...], up: [...]}` sample lists |
| `key_map` | recommended | logical key (Tauri-style `KeyA`, `Digit1`, `Space`…) → group |
| `fallback_group` | yes | group used when a key is unmapped; must exist in `groups` |

Group names can be anything, but the UI special-cases `alpha`, `space`,
`enter`, `backspace`, `modifier` (and `numpad` if present).

## Audio files

- **WAV only in v1** (16-bit or 24-bit PCM, mono or stereo — stereo is mixed
  to mono). OGG support arrives with `symphonia` in a later phase.
- Each file ≤ **500 KB**; whole pack ≤ **10 MB**.
- Keep key-down samples ≤ ~120 ms so voices recycle cleanly.
- Multiple samples per group are chosen **round-robin** to avoid the
  machine-gun effect — provide 2–4 subtly different down samples for alpha.
- `up` is optional per group; when missing, the down samples play at ~45%
  gain (this matches real keyboards where the upstroke is quieter).

## Key mapping defaults

If a logical key is absent from `key_map`, Thockly applies these built-in
rules: `Space→space`, `Enter→enter`, `Backspace→backspace`, letters, digits,
numpad and punctuation (`Comma`, `Period`, `Semicolon`, …) → `alpha`,
everything else (`Shift`, `Ctrl`, `Tab`, …) → `modifier`. Keys without a
logical name (F-keys, arrows, navigation keys) are silent. An empty
group (no samples) falls through to `fallback_group`.

## Anti-machine-gun rules (for creators)

1. Never ship a single alpha down sample if you can help it.
2. Vary attack ±1 ms, pitch ±20 cents, brightness subtly between variants.
3. Real "thock" = short noise transient (2–5 ms) + low body (90–180 Hz) +
   optional high ping (1.5–3.5 kHz) at low level.
4. The demo generator (`tools/generate_packs.py`) implements this recipe —
   steal its parameters.
