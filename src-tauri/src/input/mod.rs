//! Global low-level keyboard capture (Windows).
//!
//! ARCHITECTURE (hook thread):
//!
//! ```text
//!  [OS] --(WH_KEYBOARD_LL)--> hook_proc (OS calls it on our hook thread)
//!                                   |  ~1us work: read KBDLLHOOKSTRUCT,
//!                                   |  QPC timestamp, drop auto-repeats,
//!                                   |  push KeyEvent into crossbeam channel
//!                                   v
//!                          crossbeam::channel (bounded, lock-free)
//!                                   v
//!                          consumer thread (see main.rs / audio engine)
//! ```
//!
//! SAFETY NOTES:
//! * The hook callback runs on the thread that installed it and MUST return
//!   fast (< 1 ms) or Windows removes the hook / the system stutters. It does
//!   no allocation, no I/O and no locking — only an atomic array write and a
//!   channel `try_send`.
//! * `unsafe` is used only for the raw Win32 calls; all fields we touch
//!   (`vkCode`, `scanCode`, `flags`) are plain integers copied by value.

pub mod keys;

use crossbeam_channel::Sender;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use windows::core::Result;
use windows::Win32::Foundation::{HINSTANCE, HHOOK, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, SetWindowsHookExW, UnhookWindowsHookEx, KBDLLHOOKSTRUCT,
    MSG, WH_KEYBOARD_LL,
};

/// Raw message IDs for low-level keyboard events (stable Win32 values).
const WM_KEYDOWN: usize = 0x0100;
const WM_KEYUP: usize = 0x0101;
const WM_SYSKEYDOWN: usize = 0x0104;
const WM_SYSKEYUP: usize = 0x0105;

/// KBDLLHOOKSTRUCT flag: event was injected (SendInput / remote desktop).
const LLKHF_INJECTED: u32 = 0x10;

/// Channel capacity. Generous: even a 20-keys/second masher produces a trickle.
const CHANNEL_CAP: usize = 512;

static EVENT_TX: OnceLock<Sender<keys::KeyEvent>> = OnceLock::new();
/// Per-VK "currently held" table used to swallow auto-repeat key-down events.
static HELD: [AtomicBool; 256] = [const AtomicBool::new(false); 256];

/// Handle that lets the app stop the hook thread cleanly.
pub struct KeyboardHook {
    thread: std::thread::JoinHandle<()>,
    thread_id: u32,
    receiver: crossbeam_channel::Receiver<keys::KeyEvent>,
}

impl KeyboardHook {
    /// Channel on which key events arrive. The consumer thread owns this end.
    pub fn receiver(&self) -> &crossbeam_channel::Receiver<keys::KeyEvent> {
        &self.receiver
    }

    /// Post WM_QUIT to the hook thread's message loop and join it.
    pub fn stop(self) {
        unsafe {
            // WM_QUIT = 0x0012
            let _ = PostThreadMessageW(self.thread_id, 0x0012, WPARAM(0), LPARAM(0));
        }
        let _ = self.thread.join();
    }
}

// windows crate helper used only for the shutdown message.
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW;

/// Install the global low-level keyboard hook on a dedicated thread.
///
/// Errors if the channel is already installed (single instance enforced by
/// `OnceLock`).
pub fn install() -> Result<KeyboardHook> {
    let (tx, rx) = crossbeam_channel::bounded::<keys::KeyEvent>(CHANNEL_CAP);
    EVENT_TX
        .set(tx)
        .map_err(|_| {
            windows::core::Error::new(
                windows::core::HRESULT(-1),
                windows::core::HSTRING::from("keyboard hook already installed"),
            )
        })?;

    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<u32>>();
    let thread = std::thread::Builder::new()
        .name("thockly-keyhook".into())
        .spawn(move || {
            let tid = unsafe { GetCurrentThreadId() };
            let _ = ready_tx.send(Ok(tid));

            // SAFETY: standard Win32 hook installation. The hook MUST be
            // installed on the same thread that pumps messages below; Windows
            // delivers hook callbacks there.
            unsafe {
                let hook: Result<HHOOK> = SetWindowsHookExW(
                    WH_KEYBOARD_LL,
                    Some(hook_proc),
                    // hmod: for WH_KEYBOARD_LL Windows ignores the module, but
                    // passing our own image handle is the documented practice.
                    HINSTANCE(GetModuleHandleW(None).unwrap_or_default().0),
                    0, // all threads / desktop-wide
                );
                let hook = match hook {
                    Ok(h) => h,
                    Err(e) => {
                        eprintln!("[thockly] SetWindowsHookExW failed: {e}");
                        return;
                    }
                };

                // Message loop: keeps the hook thread alive. GetMessageW
                // returns -1/0 on error/WM_QUIT.
                let mut msg = MSG::default();
                loop {
                    let r = GetMessageW(&mut msg, None, 0, 0);
                    if r.0 <= 0 {
                        break;
                    }
                    // No TranslateMessage/DispatchMessage needed: we only care
                    // about WM_QUIT, and we never create windows here.
                }

                let _ = UnhookWindowsHookEx(hook);
            }
        })?;

    let thread_id = ready_rx.recv().expect("hook thread crashed before start")?;
    Ok(KeyboardHook { thread, thread_id, receiver: rx })
}

/// Monotonic timestamp in microseconds since some arbitrary start (QPC).
/// We only ever subtract two of these, so the epoch does not matter.
pub fn now_us() -> u64 {
    unsafe {
        let mut freq = 0i64;
        let mut counter = 0i64;
        // Cache frequency: it is constant per boot. Querying it per event is
        // cheap, but the first call could page in; do it once statically.
        static FREQ: OnceLock<i64> = OnceLock::new();
        let f = *FREQ.get_or_init(|| {
            let _ = QueryPerformanceFrequency(&mut freq);
            freq
        });
        let _ = QueryPerformanceCounter(&mut counter);
        if f == 0 {
            return 0;
        }
        // Scale to microseconds.
        ((counter as u128 * 1_000_000u128) / f as u128) as u64
    }
}

/// The hook procedure. HOT PATH — must stay < 1us of real work.
unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let msg = wparam.0;
        let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

        if is_down || is_up {
            let vk = (kb.vkCode & 0xFF) as usize;

            // Auto-repeat suppression: while a key is held, Windows keeps
            // sending WM_KEYDOWN. We play exactly one sound per physical press.
            if is_down {
                if HELD[vk].swap(true, Ordering::Relaxed) {
                    // Repeat: swallow immediately.
                    return CallNextHookEx(None, code, wparam, lparam);
                }
            } else {
                HELD[vk].store(false, Ordering::Relaxed);
            }

            // Injected events (AHK scripts, remote desktop) also get sounds so
            // the experience stays consistent; flip this if you prefer silence.
            let _injected = kb.flags.0 & LLKHF_INJECTED != 0;

            if let Some(tx) = EVENT_TX.get() {
                // try_send: if the queue is somehow full, drop the event rather
                // than ever blocking the hook.
                let _ = tx.try_send(keys::KeyEvent {
                    vk: kb.vkCode,
                    scan: kb.scanCode,
                    is_down,
                    t_us: now_us(),
                });
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}
