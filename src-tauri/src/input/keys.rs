//! Logical key naming and physical-position tables.
//!
//! PRIVACY: these tables map *virtual key codes* to *logical names* and
//! *physical X positions* on a QWERTY layout. No character is ever produced,
//! stored or logged — only codes and positions, in memory.

/// A key event as produced by the low-level hook.
#[derive(Debug, Clone, Copy)]
pub struct KeyEvent {
    /// Win32 virtual-key code (e.g. 0x41 = 'A').
    pub vk: u32,
    /// Scan code from KBDLLHOOKSTRUCT.
    pub scan: u32,
    /// true = key down, false = key up.
    pub is_down: bool,
    /// High-resolution timestamp in microseconds (QPC-derived).
    pub t_us: u64,
}

/// Map a virtual-key code to a Thockly logical key name (Tauri-style, e.g. "KeyA").
pub fn logical_key(vk: u32) -> Option<&'static str> {
    Some(match vk {
        // Letters 0x41..=0x5A -> KeyA..KeyZ
        0x41..=0x5A => return Some(VK_LETTERS[(vk - 0x41) as usize]),
        // Digits 0x30..=0x39 -> Digit0..Digit9
        0x30..=0x39 => return Some(VK_DIGITS[(vk - 0x30) as usize]),
        // Numpad digits
        0x60..=0x69 => return Some(VK_NUMDIGITS[(vk - 0x60) as usize]),

        0x20 => "Space",
        0x0D => "Enter",
        0x08 => "Backspace",
        0x09 => "Tab",
        0x14 => "CapsLock",
        0x1B => "Escape",

        0x10 => "ShiftLeft",  // LL hook reports generic VK_SHIFT; disambiguation is not needed
        0xA0 => "ShiftLeft",  // for audio grouping, both shifts are "modifier".
        0xA1 => "ShiftRight",
        0x11 => "ControlLeft",
        0xA2 => "ControlLeft",
        0xA3 => "ControlRight",
        0x12 => "AltLeft",
        0xA4 => "AltLeft",
        0xA5 => "AltRight",
        0x5B => "MetaLeft",
        0x5C => "MetaRight",

        0xBA => "Semicolon",
        0xBB => "Equal",
        0xBC => "Comma",
        0xBD => "Minus",
        0xBE => "Period",
        0xBF => "Slash",
        0xC0 => "Backquote",
        0xDB => "BracketLeft",
        0xDC => "Backslash",
        0xDD => "BracketRight",
        0xDE => "Quote",

        0x6A => "NumpadMultiply",
        0x6B => "NumpadAdd",
        0x6D => "NumpadSubtract",
        0x6F => "NumpadDivide",
        0x6C => "NumpadDecimal",
        0x6E => "NumpadDecimal",
        _ => return None,
    })
}

const VK_LETTERS: [&str; 26] = [
    "KeyA", "KeyB", "KeyC", "KeyD", "KeyE", "KeyF", "KeyG", "KeyH", "KeyI", "KeyJ",
    "KeyK", "KeyL", "KeyM", "KeyN", "KeyO", "KeyP", "KeyQ", "KeyR", "KeyS", "KeyT",
    "KeyU", "KeyV", "KeyW", "KeyX", "KeyY", "KeyZ",
];
const VK_DIGITS: [&str; 10] = [
    "Digit0", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7",
    "Digit8", "Digit9",
];
const VK_NUMDIGITS: [&str; 10] = [
    "Numpad0", "Numpad1", "Numpad2", "Numpad3", "Numpad4", "Numpad5", "Numpad6",
    "Numpad7", "Numpad8", "Numpad9",
];

/// Physical X position of a key on a full-size QWERTY board, normalized to
/// 0.0 (far left) .. 1.0 (far right). Used to derive the stereo pan.
/// Keys not listed fall back to the center (0.5).
pub fn physical_x(logical: &str) -> f32 {
    // Rows (approximate key centers on a 15-unit row).
    const ROW_NUM: &[(&str, f32)] = &[
        ("Backquote", 0.01), ("Digit1", 0.09), ("Digit2", 0.17), ("Digit3", 0.25),
        ("Digit4", 0.33), ("Digit5", 0.41), ("Digit6", 0.52), ("Digit7", 0.60),
        ("Digit8", 0.68), ("Digit9", 0.76), ("Digit0", 0.84), ("Minus", 0.92),
        ("Equal", 0.99),
    ];
    const ROW_TOP: &[(&str, f32)] = &[
        ("Tab", 0.05), ("KeyQ", 0.11), ("KeyW", 0.19), ("KeyE", 0.27), ("KeyR", 0.35),
        ("KeyT", 0.43), ("KeyY", 0.55), ("KeyU", 0.63), ("KeyI", 0.71), ("KeyO", 0.79),
        ("KeyP", 0.87), ("BracketLeft", 0.95), ("BracketRight", 1.0), ("Backslash", 1.0),
    ];
    const ROW_HOME: &[(&str, f32)] = &[
        ("CapsLock", 0.04), ("KeyA", 0.13), ("KeyS", 0.21), ("KeyD", 0.29),
        ("KeyF", 0.37), ("KeyG", 0.45), ("KeyH", 0.56), ("KeyJ", 0.64), ("KeyK", 0.72),
        ("KeyL", 0.80), ("Semicolon", 0.88), ("Quote", 0.96),
    ];
    const ROW_BOTTOM: &[(&str, f32)] = &[
        ("ShiftLeft", 0.05), ("KeyZ", 0.15), ("KeyX", 0.23), ("KeyC", 0.31),
        ("KeyV", 0.39), ("KeyB", 0.47), ("KeyN", 0.58), ("KeyM", 0.66), ("Comma", 0.74),
        ("Period", 0.82), ("Slash", 0.90), ("ShiftRight", 0.97),
    ];
    const MISC: &[(&str, f32)] = &[
        ("Space", 0.50), ("Enter", 0.96), ("Backspace", 0.97), ("Escape", 0.01),
        ("ControlLeft", 0.03), ("MetaLeft", 0.10), ("AltLeft", 0.17),
        ("AltRight", 0.87), ("MetaRight", 0.94), ("ControlRight", 0.99),
        ("NumpadDivide", 0.90), ("NumpadMultiply", 0.95), ("NumpadSubtract", 0.99),
        ("NumpadAdd", 0.97), ("NumpadDecimal", 0.94),
        ("Numpad0", 0.92), ("Numpad1", 0.87), ("Numpad2", 0.92), ("Numpad3", 0.97),
        ("Numpad4", 0.87), ("Numpad5", 0.92), ("Numpad6", 0.97),
        ("Numpad7", 0.87), ("Numpad8", 0.92), ("Numpad9", 0.97),
    ];

    let table = [
        ROW_NUM, ROW_TOP, ROW_HOME, ROW_BOTTOM, MISC,
    ];
    for row in table {
        for (name, x) in row {
            if *name == logical {
                return *x;
            }
        }
    }
    0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_map_to_logical_names() {
        assert_eq!(logical_key(0x41), Some("KeyA"));
        assert_eq!(logical_key(0x5A), Some("KeyZ"));
        assert_eq!(logical_key(0x20), Some("Space"));
        assert_eq!(logical_key(0x0D), Some("Enter"));
        assert_eq!(logical_key(0x08), Some("Backspace"));
        assert_eq!(logical_key(0xFF), None);
    }

    #[test]
    fn pan_positions_are_sane() {
        assert!(physical_x("KeyA") < 0.2, "A must sit on the left");
        assert!(physical_x("KeyL") > 0.7, "L must sit on the right");
        assert!((physical_x("Space") - 0.5).abs() < 0.01);
        assert_eq!(physical_x("UnknownKey"), 0.5);
    }
}
