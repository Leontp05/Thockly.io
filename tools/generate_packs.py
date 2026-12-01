#!/usr/bin/env python3
"""
Thockly built-in sound pack generator.

Synthesizes mechanical-keyboard style samples (no recordings needed) and writes
packs that conform to docs/SOUNDPACK_SPEC.md v1:

    packs/<pack-id>/pack.json
    packs/<pack-id>/*.wav   (16-bit PCM, 48 kHz, mono)

Each pack ships: alpha (3 round-robin down + 1 up), space, enter, backspace,
modifier (down + up). Every sample is well under the 500 KB per-file limit and
the whole pack is under 10 MB.

Usage:
    python tools/generate_packs.py            # writes to packs/
    python tools/generate_packs.py --out DIR  # custom output root

Requires: numpy
"""

import argparse
import json
import wave
from pathlib import Path

import numpy as np

SR = 48000
rng = np.random.default_rng(42)


def _write_wav(path: Path, data: np.ndarray) -> None:
    """Write mono f32 [-1, 1] samples as 16-bit PCM WAV."""
    data = np.clip(data, -1.0, 1.0)
    pcm = (data * 32767.0).astype(np.int16)
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes(pcm.tobytes())


def _env(n: int, attack_ms: float, decay_ms: float) -> np.ndarray:
    """Fast attack + exponential-ish decay envelope."""
    t = np.arange(n) / SR
    a = max(int(attack_ms * 1e-3 * SR), 1)
    env = np.exp(-t / (decay_ms * 1e-3 / 4.0))
    env[:a] *= np.linspace(0.0, 1.0, a)
    return env


def _thump(freqs, decay_ms, gain=1.0):
    """Body of the keypress: a few decaying sine partials, slightly detuned."""
    n = int(SR * decay_ms / 1000.0 * 1.8)
    t = np.arange(n) / SR
    out = np.zeros(n)
    for f, g in freqs:
        detune = 1.0 + rng.uniform(-0.02, 0.02)  # tiny per-sample variation
        phase = rng.uniform(0, 2 * np.pi)
        out += g * np.sin(2 * np.pi * f * detune * t + phase)
    out *= _env(n, attack_ms=0.4, decay_ms=decay_ms) * gain
    return out


def _click(brightness, decay_ms, gain=1.0):
    """Transient: a short burst of high-passed noise (the 'tick')."""
    n = int(SR * decay_ms / 1000.0)
    noise = rng.standard_normal(n)
    # crude one-pole high-pass: subtract a moving average
    k = max(int(SR * 0.0002 * (2.0 - brightness)), 1)
    kernel = np.ones(k) / k
    hp = noise - np.convolve(noise, kernel, mode="same")
    return hp * _env(n, attack_ms=0.1, decay_ms=decay_ms) * gain * brightness


def _case_ping(freq, decay_ms, gain):
    """Optional metallic ping (case/plate resonance)."""
    n = int(SR * decay_ms / 1000.0)
    t = np.arange(n) / SR
    f = freq * (1.0 + rng.uniform(-0.01, 0.01))
    return gain * np.sin(2 * np.pi * f * t) * _env(n, 0.2, decay_ms)


def make_sample(profile, kind, variant_seed):
    """
    Build one down/up sample.

    kind: 'down' | 'up'
    profile dict keys: body_freqs, body_decay, click_gain, click_decay,
                       ping_freq, ping_gain, bottom_out (extra thump on down),
                       up_gain (relative level of up samples)
    """
    global rng
    rng = np.random.default_rng(variant_seed)

    is_down = kind == "down"
    n = int(SR * 0.09)  # 90 ms canvas, plenty for a keypress
    buf = np.zeros(n)

    # 1) Transient click (slightly duller on the up-stroke)
    buf += _place(buf, _click(profile["click_gain"] * (1.0 if is_down else 0.6),
                              profile["click_decay"]))

    # 2) Body thump
    body = _thump(profile["body_freqs"], profile["body_decay"],
                  gain=1.0 if is_down else profile["up_gain"])
    buf += _place(buf, body)

    # 3) Bottom-out thump only on down (the deep 'thock')
    if is_down and profile.get("bottom_out"):
        deep = _thump([(f * 0.6, g) for f, g in profile["body_freqs"]],
                      profile["body_decay"] * 0.7, gain=profile["bottom_out"])
        buf += _place(buf, deep, delay_ms=3.0)

    # 4) Case ping
    if profile["ping_gain"] > 0:
        buf += _place(buf, _case_ping(profile["ping_freq"], 18.0,
                                      profile["ping_gain"] * (1.0 if is_down else 0.5)))

    # Normalize to a comfortable peak, leave headroom for the mixer
    peak = np.max(np.abs(buf)) or 1.0
    buf = buf / peak * (0.85 if is_down else 0.85 * profile["up_gain"])
    # fade tail to zero to avoid clicks at sample end
    fade = int(SR * 0.004)
    buf[-fade:] *= np.linspace(1.0, 0.0, fade)
    return buf


def _place(canvas, chunk, delay_ms=0.0):
    """Place a chunk into the canvas buffer at delay_ms, trimmed to fit."""
    start = int(delay_ms * 1e-3 * SR)
    end = min(start + len(chunk), len(canvas))
    if end <= start:
        return np.zeros_like(canvas)
    out = np.zeros_like(canvas)
    out[start:end] = chunk[: end - start]
    return out


# ---------------------------------------------------------------------------
# Pack definitions. These are deliberately "in the style of" — synthesized
# impressions, not recordings of any specific switch.
# ---------------------------------------------------------------------------

PROFILES = {
    "cloudy-tactile": {
        "name": "Cloudy Tactile (demo)",
        "author": "Thockly built-in (synthesized)",
        "description": "Tactile, mid-pitched with a soft bottom-out and a light case ping.",
        "params": {
            "body_freqs": [(140, 1.0), (260, 0.6), (950, 0.18)],
            "body_decay": 26.0,
            "click_gain": 0.55,
            "click_decay": 4.0,
            "ping_freq": 2100.0,
            "ping_gain": 0.10,
            "bottom_out": 0.7,
            "up_gain": 0.55,
        },
        "defaults": {"volume": 0.9, "pitch_jitter_cents": 15, "volume_jitter": 0.06},
    },
    "clacky-clickies": {
        "name": "Clacky Clickies (demo)",
        "author": "Thockly built-in (synthesized)",
        "description": "Bright, clicky and snappy. A higher tick with a crisp top end.",
        "params": {
            "body_freqs": [(190, 0.9), (420, 0.55), (1500, 0.28)],
            "body_decay": 16.0,
            "click_gain": 1.15,
            "click_decay": 5.5,
            "ping_freq": 3400.0,
            "ping_gain": 0.22,
            "bottom_out": 0.35,
            "up_gain": 0.65,
        },
        "defaults": {"volume": 0.8, "pitch_jitter_cents": 25, "volume_jitter": 0.08},
    },
    "deep-abyss": {
        "name": "Deep Abyss (demo)",
        "author": "Thockly built-in (synthesized)",
        "description": "Deep, damped thock. Low end heavy with almost no ping \u2014 foam-modded vibes.",
        "params": {
            "body_freqs": [(95, 1.0), (170, 0.7), (620, 0.10)],
            "body_decay": 34.0,
            "click_gain": 0.35,
            "click_decay": 3.0,
            "ping_freq": 1600.0,
            "ping_gain": 0.03,
            "bottom_out": 0.9,
            "up_gain": 0.5,
        },
        "defaults": {"volume": 0.95, "pitch_jitter_cents": 10, "volume_jitter": 0.05},
    },
}

# Which physical groups get which character. Space/Enter/Backspace are the big
# stabilised keys: deeper body, slower decay, less click.
KEY_OVERRIDES = {
    "space":     {"body_decay_mult": 1.5, "freq_mult": 0.72, "click_mult": 0.7},
    "enter":     {"body_decay_mult": 1.3, "freq_mult": 0.8,  "click_mult": 0.8},
    "backspace": {"body_decay_mult": 1.3, "freq_mult": 0.85, "click_mult": 0.8},
    "modifier":  {"body_decay_mult": 1.1, "freq_mult": 0.9,  "click_mult": 0.9},
}


def build_pack(out_root: Path, pack_id: str, spec: dict) -> None:
    pdir = out_root / pack_id
    pdir.mkdir(parents=True, exist_ok=True)
    rng = np.random.default_rng(hash(pack_id) % (2**32))

    groups = {}
    key_map = {
        "Space": "space", "Enter": "enter", "Backspace": "backspace",
        "ShiftLeft": "modifier", "ShiftRight": "modifier",
        "ControlLeft": "modifier", "ControlRight": "modifier",
        "AltLeft": "modifier", "AltRight": "modifier",
        "MetaLeft": "modifier", "MetaRight": "modifier",
        "Tab": "modifier", "CapsLock": "modifier",
    }

    def param_set(group_key):
        ov = KEY_OVERRIDES.get(group_key, {})
        base = dict(spec["params"])
        base["body_decay"] = base["body_decay"] * ov.get("body_decay_mult", 1.0)
        base["body_freqs"] = [(f * ov.get("freq_mult", 1.0), g) for f, g in base["body_freqs"]]
        base["click_gain"] = base["click_gain"] * ov.get("click_mult", 1.0)
        return base

    seed_counter = 0
    # alpha: 3 round-robin down samples + 1 up
    alpha_down = []
    for i in range(3):
        seed_counter += 1
        fname = f"alpha_d{i + 1}.wav"
        _write_wav(pdir / fname, make_sample(param_set("alpha"), "down",
                                            variant_seed=seed_counter * 7919))
        alpha_down.append(fname)
    seed_counter += 1
    _write_wav(pdir / "alpha_u1.wav",
               make_sample(param_set("alpha"), "up", variant_seed=seed_counter * 7919))
    groups["alpha"] = {"down": alpha_down, "up": ["alpha_u1.wav"]}

    # other groups: 2 down variants + 1 up
    for gname in ("space", "enter", "backspace", "modifier"):
        downs = []
        for i in range(2):
            seed_counter += 1
            fname = f"{gname}_d{i + 1}.wav"
            _write_wav(pdir / fname, make_sample(param_set(gname), "down",
                                                variant_seed=seed_counter * 7919))
            downs.append(fname)
        seed_counter += 1
        upname = f"{gname}_u1.wav"
        _write_wav(pdir / upname, make_sample(param_set(gname), "up",
                                             variant_seed=seed_counter * 7919))
        groups[gname] = {"down": downs, "up": [upname]}

    # letters/digits all map to the alpha group
    for c in "abcdefghijklmnopqrstuvwxyz":
        key_map[f"Key{c.upper()}"] = "alpha"
    for d in range(10):
        key_map[f"Digit{d}"] = "alpha"

    manifest = {
        "spec_version": 1,
        "id": pack_id,
        "name": spec["name"],
        "author": spec["author"],
        "license": "CC0",
        "description": spec["description"],
        "sample_rate": SR,
        "defaults": spec["defaults"],
        "groups": groups,
        "key_map": key_map,
        "fallback_group": "alpha",
    }
    with open(pdir / "pack.json", "w", encoding="utf-8") as f:
        json.dump(manifest, f, indent=2)
        f.write("\n")
    print(f"[ok] {pack_id}: {len(groups)} groups, "
          f"{sum(len(g['down']) + len(g['up']) for g in groups.values())} samples")


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--out", default=str(Path(__file__).resolve().parent.parent / "packs"))
    args = ap.parse_args()
    root = Path(args.out)
    for pack_id, spec in PROFILES.items():
        build_pack(root, pack_id, spec)
    print("Done. Packs written to", root)


if __name__ == "__main__":
    main()
