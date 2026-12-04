//! BMTH fork: Ctrl+Alt+Space, Ctrl+Alt+Right and Ctrl+Alt+Left from any
//! window, through Windows' own hot keys on a thread of their own.

use std::sync::mpsc;

use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_LEFT, VK_RIGHT, VK_SPACE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, PostThreadMessageW, WM_HOTKEY, WM_QUIT};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    PlayPause,
    Next,
    Previous,
}

const KEYS: [(Press, u16); 3] = [(Press::PlayPause, VK_SPACE), (Press::Next, VK_RIGHT), (Press::Previous, VK_LEFT)];

/// The hot keys while held; dropping them gives the keys back.
pub struct Hotkeys {
    presses: mpsc::Receiver<Press>,
    thread: u32,
}

impl Hotkeys {
    /// Claims the keys; `wake` runs after each press. A key another app
    /// holds is skipped, and logged.
    pub fn start(wake: impl Fn() + Send + 'static) -> Option<Self> {
        let (sender, presses) = mpsc::channel();
        let (started, thread) = mpsc::channel();
        std::thread::Builder::new()
            .name("bmth-hotkeys".into())
            .spawn(move || {
                // SAFETY: plain Win32 calls on this thread's own queue.
                unsafe {
                    let _ = started.send(GetCurrentThreadId());
                    for (index, (press, key)) in KEYS.iter().enumerate() {
                        if RegisterHotKey(std::ptr::null_mut(), index as i32 + 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, u32::from(*key)) == 0 {
                            log::info!("hot key {press:?} is taken by another app");
                        }
                    }
                    let mut message: MSG = std::mem::zeroed();
                    while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                        if message.message == WM_HOTKEY
                            && let Some((press, _)) = KEYS.get(message.wParam.wrapping_sub(1))
                        {
                            if sender.send(*press).is_err() {
                                break;
                            }
                            wake();
                        }
                    }
                    for index in 0..KEYS.len() {
                        UnregisterHotKey(std::ptr::null_mut(), index as i32 + 1);
                    }
                }
            })
            .ok()?;
        Some(Self { presses, thread: thread.recv().ok()? })
    }

    pub fn pressed(&self) -> Vec<Press> {
        self.presses.try_iter().collect()
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        // SAFETY: posting to a thread id this struct started.
        unsafe {
            PostThreadMessageW(self.thread, WM_QUIT, 0, 0);
        }
    }
}
