//! Окно «нажми клавишу». Показывает, что именно видит Windows, в том числе от Fn.
use crate::capture;
use crate::gfx::*;
use crate::hook::Hotkey;
use crate::lang::{is_ru, tr};
use crate::win::{DIALOG, Ev, Win, set_cursor};
use std::time::Instant;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

const W: f32 = 460.0;
const H: f32 = 336.0;
const M: f32 = 28.0;

pub struct Bind {
    surf: Surface,
    pub win: Win,
    key: Hotkey,
    /// Клавиша, которую назначить нельзя.
    bad: Option<String>,
    set: bool,
    s: f32,
    press: Anim,
    shake: f32,
    glow: Anim,
    down: bool,
    open: Anim,
    clock: Instant,
}

impl Bind {
    pub fn new(g: &Gfx, key: Hotkey) -> Result<Self> {
        let (a, s) = capture::work_area(capture::cursor())?;
        let (w, h) = (((W + M * 2.0) * s) as i32, ((H + M * 2.0) * s) as i32);
        let (x, y) = ((a.left + a.right - w) / 2, (a.top + a.bottom - h) / 2);
        let win = Win::class(DIALOG, WS_EX_TOPMOST | WS_EX_APPWINDOW, x, y, w, h)?;
        let surf = Surface::new(g, win.0, w as u32, h as u32)?;
        let mut b = Bind {
            surf,
            win,
            key,
            bad: None,
            set: false,
            s,
            press: Anim::default(),
            shake: 0.0,
            glow: Anim::default(),
            down: false,
            open: Anim { v: 0.0, to: 1.0 },
            clock: Instant::now(),
        };
        b.render(g)?;
        set_cursor(IDC_ARROW);
        b.win.show(true);
        Ok(b)
    }

    /// Возвращает клавишу, если её можно назначить.
    pub fn learn(&mut self, key: Hotkey) -> Option<Hotkey> {
        if key.is_safe() {
            self.key = key;
            self.bad = None;
            self.set = true;
            self.press.set(1.0);
            self.press.to = 0.0;
            Some(key)
        } else {
            self.bad = Some(key.name());
            self.shake = 1.0;
            None
        }
    }

    fn panel(&self) -> R {
        R::xywh(M * self.s, M * self.s, W * self.s, H * self.s)
    }

    fn button(&self) -> R {
        let r = self.panel();
        let s = self.s;
        R::xywh(r.mid().x - 70.0 * s, r.y1 - 62.0 * s, 140.0 * s, 40.0 * s)
    }

    /// `true`, когда окно пора закрыть.
    pub fn event(&mut self, e: &Ev) -> bool {
        let at = p((e.l & 0xFFFF) as u16 as i16 as f32, (e.l >> 16 & 0xFFFF) as u16 as i16 as f32);
        let on = self.button().has(at);
        match e.msg {
            WM_MOUSEMOVE => {
                self.glow.to = on as u8 as f32;
                set_cursor(if on { IDC_HAND } else { IDC_ARROW });
            }
            WM_LBUTTONDOWN if on => self.down = true,
            WM_LBUTTONDOWN => unsafe {
                // Тащим окно за любое свободное место.
                self.win.release();
                SendMessageW(self.win.0, WM_NCLBUTTONDOWN, Some(windows::Win32::Foundation::WPARAM(HTCAPTION as usize)), None);
            },
            WM_LBUTTONUP => return std::mem::take(&mut self.down) && on,
            WM_CLOSE => return true,
            _ => {}
        }
        false
    }

    pub fn render(&mut self, g: &Gfx) -> Result<bool> {
        let dt = self.clock.elapsed().as_secs_f32().min(1.0 / 30.0);
        self.clock = Instant::now();
        let mut busy = self.open.step(dt, 14.0);
        busy |= self.press.step(dt, 9.0);
        busy |= self.glow.step(dt, 24.0);
        if self.shake > 0.0 {
            self.shake = (self.shake - dt * 2.6).max(0.0);
            busy = true;
        }
        self.surf.paint(g, |p| self.paint(p))?;
        Ok(busy)
    }

    fn paint(&self, p: &Painter) -> Result<()> {
        let s = self.s;
        p.fade.set(self.open.v);
        let r = self.panel().shift(0.0, (1.0 - self.open.v) * 12.0 * s);
        p.shadow(r, 22.0 * s, 20.0 * s, 0.45);
        p.round(r, 22.0 * s, INK);
        p.outline(r.grow(-0.5), 22.0 * s, 1.0, PAPER.a(0.12));

        let line = |y: f32| R::new(r.x0, r.y0 + y * s, r.x1, r.y0 + y * s);
        p.center(tr("Клавиша для скриншота", "Screenshot key"), 21.0 * s, 600, line(38.0), PAPER)?;

        // Клавиша: толстая нижняя грань, при нажатии проседает.
        let name = self.key.name();
        let w = (p.width(&name, 30.0 * s, 600)? + 56.0 * s).max(96.0 * s);
        let dx = (self.shake * 26.0).sin() * self.shake * 9.0 * s;
        let base = R::xywh(r.mid().x - w / 2.0 + dx, r.y0 + 76.0 * s, w, 84.0 * s);
        let edge = 9.0 * s;
        let sink = self.press.v * (edge - 2.0 * s);
        p.round(base, 16.0 * s, if self.set { LIME.mix(INK, 0.42) } else { rgb(0x2A2E39) });
        let top = R::new(base.x0, base.y0 + sink, base.x1, base.y1 - edge + sink);
        p.round(top, 15.0 * s, if self.set { LIME } else { rgb(0x3A404E) });
        p.center(&name, 30.0 * s, 600, top, if self.set { INK } else { PAPER })?;

        let (a, b) = match &self.bad {
            Some(k) => (
                if is_ru() {
                    format!("Клавиша «{k}» нужна для набора текста.")
                } else {
                    format!("You need “{k}” for typing.")
                },
                tr("Добавь к ней Ctrl, Alt или Win, либо возьми F1–F12.", "Add Ctrl, Alt or Win to it, or pick F1–F12.")
                    .to_string(),
            ),
            None if self.set => (
                tr("Готово, запомнил.", "Done, got it.").into(),
                if is_ru() {
                    format!("Жми {name} где угодно, и начнётся съёмка.")
                } else {
                    format!("Press {name} anywhere to take a screenshot.")
                },
            ),
            None => (
                tr("Нажми Fn или любую другую клавишу.", "Press Fn or any other key.").into(),
                tr(
                    "Если на Fn тишина, клавиатура не передаёт её в Windows.",
                    "If Fn does nothing, your keyboard hides it from Windows.",
                )
                .into(),
            ),
        };
        let tone = if self.bad.is_some() { rgb(0xFFB82E) } else { PAPER };
        p.center(&a, 15.5 * s, 600, line(194.0), tone)?;
        p.center(&b, 13.5 * s, 400, line(218.0), MUTED)?;

        let btn = self.button().shift(0.0, r.y0 - self.panel().y0);
        p.round(btn, 12.0 * s, PAPER.a(0.10 + 0.10 * self.glow.v));
        p.center(tr("Закрыть", "Close"), 15.0 * s, 600, btn, PAPER)
    }
}
