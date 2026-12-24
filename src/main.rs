//! Fnshot: скриншот по одной клавише. Живёт в трее, рисует через Direct2D.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bind;
mod capture;
mod config;
mod draw;
mod export;
mod gfx;
mod hook;
mod lang;
mod overlay;
mod toast;
mod tray;
mod win;

use bind::Bind;
use config::Config;
use gfx::Gfx;
use lang::tr;
use hook::{Hotkey, WM_LEARNED, WM_SNAP};
use overlay::{Out, Overlay};
use std::time::{Duration, Instant};
use toast::{Art, Toast};
use tray::Cmd;
use win::{Ev, WM_TASKBAR, WM_TRAY};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

struct App {
    main: HWND,
    cfg: Config,
    gfx: Option<Gfx>,
    overlay: Option<Overlay>,
    toast: Option<Toast>,
    bind: Option<Bind>,
    dirty: bool,
    busy: bool,
}

impl App {
    /// Графика создаётся при первом использовании и заново, если видеокарта отвалилась.
    fn gfx(&mut self) -> Result<&Gfx> {
        if self.gfx.as_ref().is_some_and(|g| !g.alive()) {
            self.toast = None;
            self.bind = None;
            self.gfx = None;
        }
        if self.gfx.is_none() {
            self.gfx = Some(Gfx::new()?);
        }
        Ok(self.gfx.as_ref().unwrap())
    }

    fn snap(&mut self) {
        if self.overlay.is_some() {
            return;
        }
        // Своё уведомление в кадр попасть не должно.
        if self.toast.take().is_some() || self.bind.take().is_some() {
            let _ = unsafe { DwmFlush() };
        }
        let (color, size) = (self.cfg.color, self.cfg.size);
        let made = self.gfx().and_then(|g| {
            let mut o = Overlay::new(g, color, size)?;
            // Первый кадр рисуем до показа, иначе экран мигнёт.
            o.render(g)?;
            Ok(o)
        });
        match made {
            Ok(o) => {
                o.win.show(true);
                self.overlay = Some(o);
                self.busy = true;
            }
            Err(e) => {
                self.gfx = None;
                tray::complain(self.main, &format!("{}: {}", tr("Не получилось снять экран", "Could not capture the screen"), e.message()));
            }
        }
    }

    fn open_bind(&mut self) {
        let key = self.cfg.key;
        match self.gfx().and_then(|g| Bind::new(g, key)) {
            Ok(b) => {
                self.bind = Some(b);
                self.busy = true;
            }
            Err(e) => tray::complain(self.main, &e.message()),
        }
    }

    fn notify(&mut self, near: (i32, i32), art: Art, title: &str, text: String, file: Option<std::path::PathBuf>) {
        let made = self.gfx().and_then(|g| Toast::new(g, near, art, title, text, file));
        self.toast = made.ok();
        self.busy = true;
    }

    fn finish(&mut self, out: Out) {
        let (Some(o), Some(g)) = (&mut self.overlay, &self.gfx) else { return };
        if (self.cfg.color, self.cfg.size) != (o.color, o.size) {
            (self.cfg.color, self.cfg.size) = (o.color, o.size);
            self.cfg.save();
        }
        let near = o.place();
        match out {
            Out::None => {}
            Out::Cancel => o.close(false),
            Out::Hex(hex, col) => {
                o.close(false);
                match export::copy_text(self.main, &hex) {
                    Ok(()) => self.notify(near, Art::Color(col), &hex, tr("Цвет скопирован", "Color copied").into(), None),
                    Err(e) => self.notify(near, Art::Fail, tr("Буфер обмена занят", "Clipboard is busy"), e.message(), None),
                }
            }
            Out::Copy | Out::Save => {
                let img = match o.image(g) {
                    Ok(i) => i,
                    Err(e) => {
                        o.close(false);
                        return self.notify(near, Art::Fail, tr("Снимок не получился", "Screenshot failed"), e.message(), None);
                    }
                };
                let art = Art::Shot(img.bmp.clone(), img.w, img.h);
                let size = format!("{} × {}", img.w, img.h);
                let done = if matches!(out, Out::Copy) {
                    img.copy(self.main).map(|_| (tr("Скопировано", "Copied"), format!("{size}, {}", tr("вставляй Ctrl + V", "paste with Ctrl + V")), None))
                } else {
                    img.save().map(|f| (tr("Сохранено", "Saved"), format!("{size}, {}", tr("клик откроет папку", "click to open folder")), Some(f)))
                };
                match done {
                    Ok((title, text, file)) => {
                        o.close(true);
                        self.notify(near, art, title, text, file);
                    }
                    // Оверлей не закрываем: пометки не пропадут, можно попробовать ещё раз.
                    Err(e) => self.notify(near, Art::Fail, tr("Не получилось", "Something went wrong"), e, None),
                }
            }
        }
    }

    fn handle(&mut self, e: Ev) {
        self.dirty = true;
        if e.hwnd == self.main {
            match e.msg {
                WM_SNAP => self.snap(),
                WM_LEARNED => self.learned(Hotkey::unpack(e.w as u64)),
                WM_TASKBAR => tray::add(self.main, &self.cfg.key.name()),
                WM_TRAY => match e.l as u32 {
                    WM_LBUTTONUP => self.snap(),
                    WM_RBUTTONUP => self.menu(),
                    _ => {}
                },
                WM_CLOSE => unsafe { PostQuitMessage(0) },
                _ => {}
            }
        } else if self.overlay.as_ref().is_some_and(|o| o.win.0 == e.hwnd) {
            let out = if e.msg == WM_CLOSE {
                Out::Cancel
            } else {
                self.overlay.as_mut().unwrap().event(&e)
            };
            self.finish(out);
        } else if let Some(t) = self.toast.as_mut().filter(|t| t.win.0 == e.hwnd) {
            if t.event(&e)
                && let Some(f) = t.file.take()
            {
                export::open_folder(Some(&f));
            }
        } else if self.bind.as_mut().is_some_and(|b| b.win.0 == e.hwnd && b.event(&e)) {
            self.bind = None;
        }
    }

    fn learned(&mut self, key: Hotkey) {
        let Some(b) = &mut self.bind else { return };
        // Esc и Enter без модификаторов просто закрывают окно.
        if key.mods == 0 && matches!(key.vk, 0x1B | 0x0D) {
            self.bind = None;
        } else if let Some(k) = b.learn(key) {
            self.cfg.key = k;
            self.cfg.save();
            hook::set(k);
            tray::rename(self.main, &k.name());
        }
    }

    fn menu(&mut self) {
        match tray::menu(self.main, &self.cfg.key.name()) {
            Some(Cmd::Snap) => {
                // Даём меню погаснуть, чтобы оно не попало в кадр.
                std::thread::sleep(Duration::from_millis(180));
                self.snap()
            }
            Some(Cmd::Bind) => self.open_bind(),
            Some(Cmd::Folder) => export::open_folder(None),
            Some(Cmd::Autostart) => config::set_autostart(!config::autostart()),
            Some(Cmd::Quit) => unsafe { PostQuitMessage(0) },
            None => {}
        }
    }

    fn frame(&mut self) {
        let Some(g) = &self.gfx else {
            self.busy = false;
            return;
        };
        let began = Instant::now();
        let mut busy = false;
        let mut lost = false;
        if let Some(o) = &mut self.overlay {
            match o.render(g) {
                Ok(b) => busy |= b,
                Err(_) => lost = true,
            }
        }
        if let Some(t) = &mut self.toast {
            lost |= t.render(g).is_err();
            busy = true;
        }
        if let Some(b) = &mut self.bind {
            match b.render(g) {
                Ok(b) => busy |= b,
                Err(_) => lost = true,
            }
        }
        if lost || self.overlay.as_ref().is_some_and(|o| o.is_closed()) {
            self.overlay = None;
            // Фокус вернулся прежнему окну, и оно могло накрыть уведомление.
            if let Some(t) = &self.toast {
                t.win.raise();
            }
        }
        if lost || self.toast.as_ref().is_some_and(|t| t.done()) {
            self.toast = None;
        }
        if lost {
            self.bind = None;
            self.gfx = None;
        }
        // Если Windows не держит нас на частоте монитора, не жжём процессор.
        if busy && began.elapsed() < Duration::from_millis(2) {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.busy = busy;
        self.dirty = false;
    }

    fn run(&mut self) {
        let mut m = MSG::default();
        loop {
            // Есть анимация: не ждём сообщений. Нет: спим, пока не придёт новое.
            let mut have = if self.busy || self.dirty {
                unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool()
            } else {
                let _ = unsafe { GetMessageW(&mut m, None, 0, 0) };
                true
            };
            while have {
                if m.message == WM_QUIT {
                    return;
                }
                unsafe {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                    have = PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool();
                }
            }
            while let Some(e) = win::next() {
                self.handle(e);
            }
            if self.busy || self.dirty {
                self.frame();
            }
        }
    }
}

fn main() -> Result<()> {
    unsafe {
        // Вторая копия просит первую сделать снимок и выходит. Так exe можно
        // повесить на кнопку в программе от клавиатуры или мыши.
        let _lock = CreateMutexW(None, true, w!("Local\\Fnshot"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(h) = FindWindowW(win::MAIN, None) {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                PostMessageW(Some(h), WM_SNAP, WPARAM(0), LPARAM(0))?;
            }
            return Ok(());
        }
        tray::follow_theme();
        win::register()?;
        let main = win::main_window()?;
        let cfg = Config::load();
        lang::init(&cfg.lang);
        hook::set(cfg.key);
        tray::add(main, &cfg.key.name());
        if let Err(e) = hook::start(main) {
            tray::complain(main, &format!("{}: {}", tr("Клавиша не заработает", "The key will not work"), e.message()));
        }
        if config::autostart() {
            config::set_autostart(true); // программу могли перенести в другую папку
        }
        let fresh = cfg.fresh;
        let mut app =
            App { main, cfg, gfx: None, overlay: None, toast: None, bind: None, dirty: false, busy: false };
        if fresh {
            app.cfg.save();
            app.open_bind();
        }
        // Прогреваем графику заранее, чтобы первый снимок открылся без задержки.
        let _ = app.gfx();
        app.run();
        tray::remove(main);
    }
    Ok(())
}
