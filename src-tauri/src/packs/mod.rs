//! Sound pack loading, validation and selection.
//!
//! A pack is a folder with `pack.json` + WAV files, per docs/SOUNDPACK_SPEC.md.
//! Loading is strictly validated and fully "baked": decode -> mono ->
//! resample to the device rate -> optional room convolution -> normalize.
//! After that the real-time path only ever reads finished PCM.

use crate::audio::{dsp, PcmSample, RoomPreset};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const MAX_SAMPLE_BYTES: u64 = 500 * 1024;
const MAX_PACK_BYTES: u64 = 10 * 1024 * 1024;
const SUPPORTED_BIT_DEPTHS: [u16; 2] = [16, 24];

#[derive(Debug, Deserialize)]
pub struct PackManifest {
    pub spec_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub description: String,
    pub sample_rate: u32,
    pub defaults: PackDefaults,
    pub groups: HashMap<String, GroupDef>,
    pub key_map: HashMap<String, String>,
    pub fallback_group: String,
}

#[derive(Debug, Deserialize, Clone)]
pub struct PackDefaults {
    pub volume: f32,
    pub pitch_jitter_cents: f32,
    pub volume_jitter: f32,
}

#[derive(Debug, Deserialize)]
pub struct GroupDef {
    pub down: Vec<String>,
    #[serde(default)]
    pub up: Vec<String>,
}

/// Runtime references into the engine sample table.
#[derive(Debug, Clone)]
pub struct GroupSamples {
    pub down: Vec<usize>,
    pub up: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct LoadedPack {
    pub id: String,
    pub name: String,
    pub author: String,
    pub license: String,
    pub description: String,
    pub defaults: PackDefaults,
    pub groups: HashMap<String, GroupSamples>,
    pub key_map: HashMap<String, String>,
    pub fallback_group: String,
}

impl LoadedPack {
    /// Empty placeholder used before the first pack is installed.
    pub fn empty() -> Self {
        Self {
            id: String::new(),
            name: "No pack loaded".into(),
            author: String::new(),
            license: String::new(),
            description: String::new(),
            defaults: PackDefaults {
                volume: 0.8,
                pitch_jitter_cents: 0.0,
                volume_jitter: 0.0,
            },
            groups: HashMap::new(),
            key_map: HashMap::new(),
            fallback_group: String::new(),
        }
    }

    /// Resolve a logical key ("KeyA", "Space", ...) to a group, honoring the
    /// fallback chain. Returns None when the pack has no usable group.
    pub fn group_for_key(&self, logical: &str) -> Option<&str> {
        let name = self.key_map.get(logical).map(String::as_str);
        let name = name.or_else(|| {
            // Sensible built-in defaults for unmapped keys.
            match logical {
                "Space" => Some("space"),
                "Enter" => Some("enter"),
                "Backspace" => Some("backspace"),
                l if l.starts_with("Key")
                    || l.starts_with("Digit")
                    || l.starts_with("Numpad")
                    || PUNCTUATION.contains(&l) =>
                {
                    Some("alpha")
                }
                _ => Some("modifier"),
            }
        });
        name.filter(|n| self.groups.contains_key(*n))
            .or_else(|| Some(self.fallback_group.as_str()))
            .filter(|n| self.groups.contains_key(*n))
    }
}

/// Punctuation keys are ordinary switches: they take the `alpha` group, not
/// `modifier` (otherwise every `.` and `,` sounds like a Shift press).
const PUNCTUATION: [&str; 11] = [
    "Semicolon",
    "Equal",
    "Comma",
    "Minus",
    "Period",
    "Slash",
    "Backquote",
    "BracketLeft",
    "Backslash",
    "BracketRight",
    "Quote",
];

/// Round-robin per group with immediate-repeat avoidance.
pub struct SamplePicker {
    counters: HashMap<(String, bool), usize>,
}

impl SamplePicker {
    pub fn new() -> Self {
        Self { counters: HashMap::new() }
    }

    pub fn pick(
        &mut self,
        pack: &LoadedPack,
        group: &str,
        is_down: bool,
    ) -> Option<usize> {
        let list = pack.groups.get(group)?;
        let candidates = if is_down { &list.down } else { &list.up };
        // Packs without up samples fall back to their down samples at low gain
        // (the consumer applies the quieter gain).
        let candidates = if candidates.is_empty() { &list.down } else { candidates };
        if candidates.is_empty() {
            return None;
        }
        let key = (group.to_string(), is_down);
        let counter = self.counters.entry(key).or_insert(0);
        let idx = *counter % candidates.len();
        *counter = counter.wrapping_add(1);
        Some(candidates[idx])
    }
}

/// Lightweight manifest-only read for the pack gallery.
pub fn read_manifest(dir: &Path) -> Result<PackManifest, String> {
    let path = dir.join("pack.json");
    let raw = std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let manifest: PackManifest = serde_json::from_slice(&raw)
        .map_err(|e| format!("invalid pack.json in {}: {e}", dir.display()))?;
    Ok(manifest)
}

/// Scan a packs directory and return (dir, manifest) for every valid pack.
pub fn list_installed(packs_root: &Path) -> Vec<(PathBuf, PackManifest)> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(packs_root) else {
        return out;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() && p.join("pack.json").exists() {
            if let Ok(m) = read_manifest(&p) {
                out.push((p, m));
            }
        }
    }
    out.sort_by(|a, b| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()));
    out
}

/// Full load + bake. Returns the sample table and pack metadata with indices
/// into that table.
pub fn load_pack(
    dir: &Path,
    target_rate: u32,
    room: RoomPreset,
) -> Result<(Vec<PcmSample>, LoadedPack), String> {
    let manifest = read_manifest(dir)?;
    validate_manifest(&manifest)?;

    // Enforce pack total size.
    let total: u64 = std::fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.metadata().map(|m| m.len()).unwrap_or(0))
        .sum();
    if total > MAX_PACK_BYTES {
        return Err(format!("pack exceeds {} MB limit", MAX_PACK_BYTES / 1024 / 1024));
    }

    let mut table: Vec<PcmSample> = Vec::new();
    let mut name_to_idx: HashMap<String, usize> = HashMap::new();

    // Collect all referenced file names first so indices stay stable.
    let mut referenced: Vec<&String> = Vec::new();
    for g in manifest.groups.values() {
        referenced.extend(g.down.iter().chain(g.up.iter()));
    }
    referenced.sort();
    referenced.dedup();

    for fname in &referenced {
        let idx = decode_and_bake(dir, fname, manifest.sample_rate, target_rate, room, &mut table)?;
        name_to_idx.insert((*fname).clone(), idx);
    }

    let mut groups = HashMap::new();
    for (gname, gdef) in &manifest.groups {
        let down = resolve_list(&gdef.down, &name_to_idx, dir)?;
        let up = resolve_list(&gdef.up, &name_to_idx, dir)?;
        groups.insert(gname.clone(), GroupSamples { down, up });
    }
    if !groups.contains_key(&manifest.fallback_group) {
        return Err(format!("fallback_group '{}' not defined in groups", manifest.fallback_group));
    }

    let pack = LoadedPack {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        author: manifest.author.clone(),
        license: manifest.license.clone(),
        description: manifest.description.clone(),
        defaults: manifest.defaults.clone(),
        groups,
        key_map: manifest.key_map.clone(),
        fallback_group: manifest.fallback_group.clone(),
    };
    Ok((table, pack))
}

fn resolve_list(
    names: &[String],
    name_to_idx: &HashMap<String, usize>,
    dir: &Path,
) -> Result<Vec<usize>, String> {
    names
        .iter()
        .map(|n| {
            name_to_idx
                .get(n)
                .copied()
                .ok_or_else(|| format!("missing sample '{}' in {}", n, dir.display()))
        })
        .collect()
}

fn validate_manifest(m: &PackManifest) -> Result<(), String> {
    if m.spec_version != 1 {
        return Err(format!("unsupported spec_version {}", m.spec_version));
    }
    if m.sample_rate != 44_100 && m.sample_rate != 48_000 {
        return Err(format!("sample_rate {} must be 44100 or 48000", m.sample_rate));
    }
    if m.groups.is_empty() {
        return Err("pack defines no groups".into());
    }
    if m.defaults.volume < 0.0 || m.defaults.volume > 1.0 {
        return Err("defaults.volume must be within 0.0..1.0".into());
    }
    Ok(())
}

/// Decode one WAV -> mono f32 -> resample -> room bake -> normalize.
fn decode_and_bake(
    dir: &Path,
    fname: &str,
    pack_rate: u32,
    target_rate: u32,
    room: RoomPreset,
    table: &mut Vec<PcmSample>,
) -> Result<usize, String> {
    let path = dir.join(fname);
    // Safety: reject path traversal ("../../etc/passwd") and non-audio names.
    if fname.contains("..") || !fname.ends_with(".wav") {
        return Err(format!("illegal sample file name '{}'", fname));
    }
    let meta = std::fs::metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > MAX_SAMPLE_BYTES {
        return Err(format!("sample '{}' exceeds 500 KB", fname));
    }

    let mut reader = hound::WavReader::open(&path)
        .map_err(|e| format!("cannot open '{}': {e}", path.display()))?;
    let spec = reader.spec();
    if !SUPPORTED_BIT_DEPTHS.contains(&spec.bits_per_sample) {
        return Err(format!(
            "'{}': unsupported bit depth {} (use 16 or 24)",
            fname, spec.bits_per_sample
        ));
    }
    if spec.sample_rate != pack_rate {
        return Err(format!(
            "'{}': file rate {} != pack.json sample_rate {}",
            fname, spec.sample_rate, pack_rate
        ));
    }

    // Decode to mono f32 (stereo averaged), normalized to the file's bit depth.
    let max_val = (1u64 << (spec.bits_per_sample - 1)) as f32;
    let channels = spec.channels as usize;
    let mut mono: Vec<f32> = Vec::with_capacity(reader.duration() as usize);
    let mut acc = 0.0f32;
    let mut n = 0usize;
    let read_sample = |s: Result<i32, hound::Error>| -> Result<f32, String> {
        s.map(|v| v as f32 / max_val).map_err(|e| format!("decode '{}': {e}", fname))
    };
    for s in reader.samples::<i32>() {
        acc += read_sample(s)?;
        n += 1;
        if n == channels {
            mono.push(acc / channels as f32);
            acc = 0.0;
            n = 0;
        }
    }

    // Bake: resample to the device rate, optional room, renormalize.
    let mut baked = dsp::resample_linear(&mono, pack_rate, target_rate);
    let pre_peak = baked.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
    if room != RoomPreset::Desk {
        let ir = dsp::room_impulse(room, target_rate);
        baked = dsp::convolve(&baked, &ir);
        // Keep the perceived level comparable to the dry sound.
        dsp::normalize_and_limit(&mut baked, pre_peak.min(0.95));
    } else {
        dsp::normalize_and_limit(&mut baked, 0.95);
    }

    let idx = table.len();
    table.push(PcmSample { data: baked });
    Ok(idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_pack_has_no_groups() {
        let p = LoadedPack::empty();
        assert!(p.group_for_key("KeyA").is_none());
    }

    #[test]
    fn manifest_validation() {
        let m = PackManifest {
            spec_version: 2,
            id: "x".into(),
            name: "x".into(),
            author: String::new(),
            license: String::new(),
            description: String::new(),
            sample_rate: 48_000,
            defaults: PackDefaults { volume: 0.9, pitch_jitter_cents: 10.0, volume_jitter: 0.05 },
            groups: HashMap::new(),
            key_map: HashMap::new(),
            fallback_group: "alpha".into(),
        };
        assert!(validate_manifest(&m).is_err());
    }

    /// A pack with the five standard groups and an EMPTY key_map, so the
    /// built-in defaults in `group_for_key` decide everything.
    fn pack_with_standard_groups() -> LoadedPack {
        let groups = ["alpha", "space", "enter", "backspace", "modifier"]
            .into_iter()
            .map(|g| (g.to_string(), GroupSamples { down: vec![0], up: vec![0] }))
            .collect();
        LoadedPack {
            id: "t".into(),
            name: "t".into(),
            author: String::new(),
            license: String::new(),
            description: String::new(),
            defaults: PackDefaults { volume: 1.0, pitch_jitter_cents: 0.0, volume_jitter: 0.0 },
            groups,
            key_map: HashMap::new(),
            fallback_group: "alpha".into(),
        }
    }

    /// Regression: punctuation used to fall into the `modifier` default.
    #[test]
    fn punctuation_is_alpha_not_modifier() {
        let p = pack_with_standard_groups();
        for vk in [0xBAu32, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xC0, 0xDB, 0xDC, 0xDD, 0xDE] {
            let logical = crate::input::keys::logical_key(vk).expect("punctuation has a logical name");
            assert_eq!(p.group_for_key(logical), Some("alpha"), "{logical} must not sound like a modifier");
        }
        assert_eq!(p.group_for_key("ShiftLeft"), Some("modifier"));
        assert_eq!(p.group_for_key("KeyA"), Some("alpha"));
        assert_eq!(p.group_for_key("Space"), Some("space"));
    }

    /// End-to-end load of the generated demo packs (decode -> resample ->
    /// bake) for every room preset. Skips when the WAVs have not been
    /// generated. `cargo test loads_generated_packs -- --nocapture` prints
    /// per-pack bake timings.
    #[test]
    fn loads_generated_packs() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../packs");
        let installed = list_installed(&root);
        if installed.is_empty() {
            eprintln!("skipping: no packs under {} (run tools/generate_packs.py)", root.display());
            return;
        }
        assert!(installed.len() >= 3, "Phase 1 ships at least 3 built-in packs");
        for (dir, manifest) in &installed {
            for room in [RoomPreset::Desk, RoomPreset::SmallRoom, RoomPreset::Studio] {
                let t = std::time::Instant::now();
                let (samples, pack) =
                    load_pack(dir, 48_000, room).unwrap_or_else(|e| panic!("{}: {e}", manifest.id));
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                assert_eq!(samples.len(), 16, "{}: every manifest sample decoded once", manifest.id);
                for (name, g) in &pack.groups {
                    for idx in g.down.iter().chain(g.up.iter()) {
                        assert!(*idx < samples.len(), "{}/{name}: sample index out of range", manifest.id);
                        assert!(samples[*idx].data.len() > 1000, "{}/{name}: suspiciously short sample", manifest.id);
                    }
                }
                eprintln!("{:<15} {:<11} {:>7.1} ms", manifest.id, format!("{room:?}"), ms);
            }
        }
    }
}
