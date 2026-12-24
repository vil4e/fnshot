//! Уведомление в углу с миниатюрой снимка.
use crate::capture;
use crate::gfx::*;
use crate::win::{Ev, Win};
use std::path::PathBuf;
use std::time::Instant;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

const LIFE: f32 = 2.8;
const W: f32 = 330.0;
const H: f32 = 84.0;
const M: f32 = 22.0;

pub enum Art {
    Shot(ID2D1Bitmap1, u32, u32),
    Color(Col),
    Fail,
}

pub struct Toast {
    surf: Surface,
    pub win: Win,
    art: Art,
    title: String,
    text: String,
    /// Файл, который покажем в проводнике по клику.
    pub file: Option<PathBuf>,
    s: f32,
    slide: Anim,
    age: f32,
    clock: Instant,
}

impl Toast {
    pub fn new(g: &Gfx, near: (i32, i32), art: Art, title: &str, text: String, file: Option<PathBuf>) -> Result<Self> {
        let (area, s) = capture::work_area(POINT { x: near.0, y: near.1 })?;
        let (w, h) = (((W + M * 2.0) * s) as i32, ((H + M * 2.0) * s) as i32);
        let win = Win::new(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            area.right - w,
            area.bottom - h,
            w,
            h,
        )?;
        let surf = Surface::new(g, win.0, w as u32, h as u32)?;
        let mut t = Toast {
            surf,
            win,
            art,
            title: title.into(),
            text,
            file,
            s,
            slide: Anim { v: 0.0, to: 1.0 },
            age: 0.0,
            clock: Instant::now(),
        };
        t.render(g)?;
        t.win.show(false);
        Ok(t)
    }

    pub fn done(&self) -> bool {
        self.slide.to == 0.0 && self.slide.v == 0.0
    }

    /// `true`, если по уведомлению кликнули.
    pub fn event(&mut self, e: &Ev) -> bool {
        let hit = e.msg == WM_LBUTTONUP && self.slide.to > 0.0;
        if hit {
            self.slide.to = 0.0;
        }
        hit
    }

    pub fn render(&mut self, g: &Gfx) -> Result<()> {
        let dt = self.clock.elapsed().as_secs_f32().min(1.0 / 20.0);
        self.clock = Instant::now();
        self.age += dt;
        if self.age > LIFE {
            self.slide.to = 0.0;
        }
        self.slide.step(dt, 13.0);
        self.surf.paint(g, |p| self.paint(p))
    }

    fn paint(&self, p: &Painter) -> Result<()> {
        let s = self.s;
        p.fade.set(self.slide.v);
        let r = R::xywh(M * s + (1.0 - self.slide.v) * 26.0 * s, M * s, W * s, H * s);
        p.shadow(r, 16.0 * s, 14.0 * s, 0.38);
        p.round(r, 16.0 * s, INK.a(0.97));
        p.outline(r.grow(-0.5), 16.0 * s, 1.0, PAPER.a(0.12));

        let slot = R::xywh(r.x0 + 12.0 * s, r.y0 + 12.0 * s, 84.0 * s, 60.0 * s);
        match &self.art {
            Art::Shot(bmp, w, h) => {
                // Миниатюра заполняет рамку целиком, лишнее обрезаем по центру.
                let (w, h) = (*w as f32, *h as f32);
                let k = (slot.w() / w).max(slot.h() / h);
                let (sw, sh) = (slot.w() / k, slot.h() / k);
                p.image(bmp, slot, Some(R::xywh((w - sw) / 2.0, (h - sh) / 2.0, sw, sh)));
                p.outline(slot.grow(-0.5), 0.0, 1.0, PAPER.a(0.2));
            }
            Art::Color(c) => {
                p.round(slot, 8.0 * s, *c);
                p.outline(slot.grow(-0.5), 8.0 * s, 1.0, PAPER.a(0.2));
            }
            Art::Fail => {
                p.round(slot, 8.0 * s, rgb(0xFF3B4E).a(0.18));
                p.center("!", 30.0 * s, 700, slot, rgb(0xFF3B4E))?;
            }
        }
        // Те же уголки видоискателя, что и на экране съёмки.
        let (t, l) = (2.5 * s, 11.0 * s);
        let o = slot.grow(t);
        for (x, y, w, h) in [
            (o.x0, o.y0, l, t),
            (o.x0, o.y0, t, l),
            (o.x1 - l, o.y1 - t, l, t),
            (o.x1 - t, o.y1 - l, t, l),
        ] {
            p.rect(R::xywh(x, y, w, h), LIME);
        }

        let x = slot.x1 + 16.0 * s;
        p.clipped(R::new(x, r.y0, r.x1 - 10.0 * s, r.y1), || {
            p.left(&self.title, 16.5 * s, 600, x, r.y0 + 31.0 * s, PAPER)?;
            p.left(&self.text, 13.0 * s, 400, x, r.y0 + 54.0 * s, MUTED)
        })
    }
}
