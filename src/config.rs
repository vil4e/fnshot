//! Настройки в fnshot.ini рядом с программой и автозапуск.
use crate::gfx::{pcw, wide};
use crate::hook::Hotkey;
use std::path::PathBuf;
use std::{env, fs};
use windows::Win32::System::Registry::*;
use windows::core::{PCWSTR, w};

pub struct Config {
    pub key: Hotkey,
    pub color: usize,
    pub size: usize,
    /// Язык: `auto`, `ru` или `en`.
    pub lang: String,
    /// Файла ещё нет, значит программу запустили впервые.
    pub fresh: bool,
}

/// Сначала рядом с exe, а если туда нельзя писать, в папке пользователя.
fn places() -> Vec<PathBuf> {
    let near = env::current_exe().ok().map(|p| p.with_file_name("fnshot.ini"));
    let home = env::var_os("APPDATA").map(|p| PathBuf::from(p).join("fnshot.ini"));
    near.into_iter().chain(home).collect()
}

impl Config {
    pub fn load() -> Self {
        let mut c = Config { key: Hotkey::default(), color: 0, size: 1, lang: "auto".into(), fresh: true };
        let Some(text) = places().iter().find_map(|p| fs::read_to_string(p).ok()) else { return c };
        c.fresh = false;
        for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
            let v = v.trim();
            match k.trim() {
                "key" => {
                    if let Ok(n) = u64::from_str_radix(v, 16) {
                        c.key = Hotkey::unpack(n);
                    }
                }
                "lang" => c.lang = v.to_lowercase(),
                "color" => c.color = v.parse().unwrap_or(c.color),
                "size" => c.size = v.parse().unwrap_or(c.size),
                _ => {}
            }
        }
        c
    }

    pub fn save(&self) {
        let text = format!(
            "; {}\r\nkey = {:x}\r\ncolor = {}\r\nsize = {}\r\nlang = {}\r\n",
            self.key.name(),
            self.key.pack(),
            self.color,
            self.size,
            self.lang
        );
        let _ = places().iter().any(|p| fs::write(p, &text).is_ok());
    }
}

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("Fnshot");

pub fn autostart() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, None).is_ok() }
}

pub fn set_autostart(on: bool) {
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME);
        } else if let Ok(exe) = env::current_exe() {
            let v = wide(&format!("\"{}\"", exe.display()));
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ.0, Some(pcw(&v).0 as _), v.len() as u32 * 2);
        }
    }
}
