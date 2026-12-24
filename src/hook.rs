//! Глобальная клавиша. Хук живёт в своём потоке, чтобы не тормозить ввод.
use crate::lang::tr;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering::Relaxed};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_SNAP: u32 = WM_APP + 1;
pub const WM_LEARNED: u32 = WM_APP + 2;

pub const CTRL: u8 = 1;
pub const ALT: u8 = 2;
pub const SHIFT: u8 = 4;
pub const WIN: u8 = 8;

static KEY: AtomicU64 = AtomicU64::new(0);
static OWNER: AtomicIsize = AtomicIsize::new(0);
static HELD: AtomicBool = AtomicBool::new(false);
/// Пока открыто окно выбора клавиши, все нажатия уходят туда.
pub static LEARNING: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Hotkey {
    pub vk: u16,
    pub scan: u16,
    pub ext: bool,
    pub mods: u8,
}

impl Default for Hotkey {
    fn default() -> Self {
        Hotkey { vk: VK_SNAPSHOT.0, scan: 0x37, ext: true, mods: 0 }
    }
}

impl Hotkey {
    pub fn pack(self) -> u64 {
        self.vk as u64 | (self.scan as u64) << 16 | (self.ext as u64) << 32 | (self.mods as u64) << 40
    }

    pub fn unpack(v: u64) -> Self {
        Hotkey { vk: v as u16, scan: (v >> 16) as u16, ext: v >> 32 & 1 == 1, mods: (v >> 40) as u8 }
    }

    /// Клавиши без своего кода (так иногда приходит Fn) различаем по скан-коду.
    fn same_key(&self, o: &Hotkey) -> bool {
        if matches!(self.vk, 0 | 0xFF) {
            self.vk == o.vk && self.scan == o.scan && self.ext == o.ext
        } else {
            self.vk == o.vk
        }
    }

    /// Можно ли забрать клавишу себе, не сломав набор текста и навигацию.
    pub fn is_safe(&self) -> bool {
        if self.mods & (CTRL | ALT | WIN) != 0 {
            return true;
        }
        let typing = matches!(self.vk,
            0x08 | 0x09 | 0x0D | 0x1B | 0x20 | 0x21..=0x28 | 0x2E | 0x30..=0x39 | 0x41..=0x5A
            | 0x60..=0x6F | 0xBA..=0xC0 | 0xDB..=0xDF | 0xE2);
        !typing
    }

    pub fn name(&self) -> String {
        let mut s = String::new();
        for (bit, label) in [(CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift"), (WIN, "Win")] {
            if self.mods & bit != 0 {
                s += label;
                s += " + ";
            }
        }
        s + &self.key_name()
    }

    fn key_name(&self) -> String {
        let fixed = match self.vk {
            0x2C => "PrtScn",
            0x91 => "ScrLk",
            0x13 => "Pause",
            0x2D => "Insert",
            0x2E => "Delete",
            0x24 => "Home",
            0x23 => "End",
            0x21 => "PgUp",
            0x22 => "PgDn",
            0x25 => "←",
            0x26 => "↑",
            0x27 => "→",
            0x28 => "↓",
            0x5D => "Menu",
            0x20 => tr("Пробел", "Space"),
            0x0D => "Enter",
            0x09 => "Tab",
            0x08 => "Backspace",
            0x14 => "Caps Lock",
            0x90 => "Num Lock",
            0xAD => "Mute",
            0xAE => "Vol −",
            0xAF => "Vol +",
            0xB0 => "Next",
            0xB1 => "Prev",
            0xB3 => "Play",
            // Lenovo, Dell и ещё часть ноутбуков шлют Fn как E0 63.
            0 | 0xFF if self.scan & 0x7F == 0x63 => "Fn",
            _ => "",
        };
        if !fixed.is_empty() {
            return fixed.into();
        }
        match self.vk {
            0x70..=0x87 => return format!("F{}", self.vk - 0x6F),
            0x30..=0x39 | 0x41..=0x5A => return (self.vk as u8 as char).to_string(),
            _ => {}
        }
        let mut buf = [0u16; 48];
        let lp = (self.scan as i32) << 16 | (self.ext as i32) << 24;
        match unsafe { GetKeyNameTextW(lp, &mut buf) } {
            n if n > 0 && !matches!(self.vk, 0 | 0xFF) => String::from_utf16_lossy(&buf[..n as usize]),
            _ => format!("{} {:02X}", tr("Кнопка", "Key"), if self.scan != 0 { self.scan } else { self.vk }),
        }
    }
}

pub fn set(key: Hotkey) {
    KEY.store(key.pack(), Relaxed);
}

pub fn mods() -> u8 {
    let down = |vk: VIRTUAL_KEY| unsafe { GetAsyncKeyState(vk.0 as i32) } < 0;
    let mut m = 0;
    for (bit, on) in [
        (CTRL, down(VK_CONTROL)),
        (ALT, down(VK_MENU)),
        (SHIFT, down(VK_SHIFT)),
        (WIN, down(VK_LWIN) || down(VK_RWIN)),
    ] {
        if on {
            m |= bit;
        }
    }
    m
}

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
        let up = k.flags.contains(LLKHF_UP);
        let is_mod = matches!(k.vkCode, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C);
        let now = Hotkey {
            vk: k.vkCode as u16,
            scan: k.scanCode as u16,
            ext: k.flags.contains(LLKHF_EXTENDED),
            mods: 0,
        };
        let post = |msg, v: u64| unsafe {
            let _ = PostMessageW(Some(HWND(OWNER.load(Relaxed) as _)), msg, WPARAM(v as usize), LPARAM(0));
        };
        if !is_mod {
            if LEARNING.load(Relaxed) {
                if !up {
                    post(WM_LEARNED, Hotkey { mods: mods(), ..now }.pack());
                }
                return LRESULT(1);
            }
            let want = Hotkey::unpack(KEY.load(Relaxed));
            if want.same_key(&now) {
                if up && HELD.swap(false, Relaxed) {
                    return LRESULT(1);
                }
                if !up && mods() == want.mods {
                    if !HELD.swap(true, Relaxed) {
                        post(WM_SNAP, 0);
                    }
                    return LRESULT(1);
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}

/// Запускает хук. Ошибку вернёт, если Windows отказала в установке.
pub fn start(owner: HWND) -> windows::core::Result<()> {
    OWNER.store(owner.0 as isize, Relaxed);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0);
        let ok = hook.is_ok();
        let _ = tx.send(hook.map(|_| ()));
        if ok {
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {}
        }
    });
    rx.recv().unwrap_or(Ok(()))
}
