//! Полноэкранный режим съёмки: выбор области, панель, пометки.
use crate::capture::{self, Shot};
use crate::draw::{Item, caret, note};
use crate::export::Image;
use crate::gfx::*;
use crate::lang::{is_ru, tr};
use crate::win::{Ev, Win, set_cursor};
use std::time::Instant;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result};
use windows_numerics::Matrix3x2;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tool {
    Pen,
    Marker,
    Arrow,
    Rect,
    Blur,
    Text,
    Num,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Id {
    Tool(Tool),
    Undo,
    Save,
    Close,
    Copy,
    Color(usize),
    Size(usize),
}

const TOOLS: [(Tool, [&str; 2], &str); 7] = [
    (Tool::Pen, ["Карандаш", "Pencil"], "M 4 20 L 5 16 L 16 5 L 19 8 L 8 19 Z M 13.5 7.5 L 16.5 10.5"),
    (Tool::Marker, ["Маркер", "Marker"], "M 9 11 L 3.5 16.5 L 3.5 20 L 11.5 20 L 14.5 17 M 21 12 L 17 16 C 16.2 16.8 14.8 16.8 14 16 L 9.6 11.6 C 8.8 10.8 8.8 9.4 9.6 8.6 L 13.8 4.4"),
    (Tool::Arrow, ["Стрелка", "Arrow"], "M 5.5 18.5 L 18.5 5.5 M 9 5.5 L 18.5 5.5 L 18.5 15"),
    (Tool::Rect, ["Рамка", "Box"], "M 6.5 5 L 17.5 5 C 19 5 20 6 20 7.5 L 20 16.5 C 20 18 19 19 17.5 19 L 6.5 19 C 5 19 4 18 4 16.5 L 4 7.5 C 4 6 5 5 6.5 5 Z"),
    (Tool::Blur, ["Размыть", "Blur"], "M 12 3.5 C 12 3.5 5.8 9.8 5.8 14.4 C 5.8 17.9 8.5 20.5 12 20.5 C 15.5 20.5 18.2 17.9 18.2 14.4 C 18.2 9.8 12 3.5 12 3.5 Z M 9 14.6 C 9 16.3 10.2 17.5 11.8 17.6"),
    (Tool::Text, ["Текст", "Text"], "M 5 7.5 L 5 5 L 19 5 L 19 7.5 M 12 5 L 12 19 M 9.5 19 L 14.5 19"),
    (Tool::Num, ["Номер шага", "Step number"], "M 20.5 12 C 20.5 16.7 16.7 20.5 12 20.5 C 7.3 20.5 3.5 16.7 3.5 12 C 3.5 7.3 7.3 3.5 12 3.5 C 16.7 3.5 20.5 7.3 20.5 12 Z M 10.3 9.6 L 12.6 8 L 12.6 16"),
];
const I_UNDO: &str = "M 8 5 L 4 9 L 8 13 M 4 9 L 14.5 9 C 17.6 9 20 11.4 20 14.5 C 20 17.6 17.6 20 14.5 20 L 10 20";
const I_SAVE: &str = "M 12 4 L 12 15 M 7.5 10.8 L 12 15.3 L 16.5 10.8 M 5 19.5 L 19 19.5";
const I_CLOSE: &str = "M 6.5 6.5 L 17.5 17.5 M 17.5 6.5 L 6.5 17.5";
const I_COPY: &str = "M 10.5 8.5 L 18 8.5 C 19.2 8.5 20 9.3 20 10.5 L 20 18 C 20 19.2 19.2 20 18 20 L 10.5 20 C 9.3 20 8.5 19.2 8.5 18 L 8.5 10.5 C 8.5 9.3 9.3 8.5 10.5 8.5 Z M 5.5 15.5 C 4.6 15.5 4 14.8 4 14 L 4 6 C 4 4.8 4.8 4 6 4 L 14 4 C 14.8 4 15.5 4.6 15.5 5.5";

const COLORS: [Col; 6] =
    [rgb(0xFF3B4E), rgb(0xFFB82E), rgb(0x2FD66F), rgb(0x2E8BFF), rgb(0xFFFFFF), rgb(0x14161C)];
const WIDTHS: [f32; 3] = [3.0, 5.0, 9.0];

const L: u8 = 1;
const T: u8 = 2;
const RT: u8 = 4;
const B: u8 = 8;

enum Drag {
    None,
    New { from: P, back: Option<R> },
    Move { grab: P, orig: R },
    Size { side: u8, orig: R, grab: P },
    Draw,
}

/// Чем закончилось действие пользователя.
pub enum Out {
    None,
    Cancel,
    Copy,
    Save,
    Hex(String, Col),
}

struct Bars {
    main: R,
    sub: Option<R>,
    btns: Vec<(Id, R)>,
    seps: Vec<(R, f32)>,
    below: bool,
}

pub struct Overlay {
    surf: Surface,
    pub win: Win,
    shot: Shot,
    bmp: ID2D1Bitmap1,
    blur: ID2D1Bitmap1,
    glass: ID2D1BitmapBrush1,
    loupe: ID2D1BitmapBrush1,
    wins: Vec<R>,
    mons: Vec<R>,
    s: f32,
    mouse: P,
    sel: Option<R>,
    drag: Drag,
    tool: Option<Tool>,
    pub color: usize,
    pub size: usize,
    items: Vec<Item>,
    redo: Vec<Item>,
    /// Рисуемая прямо сейчас фигура или набираемый текст.
    cur: Option<Item>,
    typing: bool,
    /// Где начали рисовать фигуру.
    start: P,
    /// Первая половина суррогатной пары (эмодзи).
    high: Option<u16>,
    hot: Option<Id>,
    // Анимации.
    frame: [Anim; 4],
    snap: bool,
    dim: Anim,
    bars: Anim,
    sub: Anim,
    hint: Anim,
    glow: [Anim; 20],
    flash: f32,
    closing: bool,
    clock: Instant,
    born: Instant,
}

fn slot(id: Id) -> usize {
    match id {
        Id::Tool(t) => t as usize,
        Id::Undo => 7,
        Id::Save => 8,
        Id::Close => 9,
        Id::Copy => 10,
        Id::Color(i) => 11 + i,
        Id::Size(i) => 17 + i,
    }
}

impl Overlay {
    pub fn new(g: &Gfx, color: usize, size: usize) -> Result<Self> {
        let wins = capture::windows();
        let shot = capture::grab()?;
        let at = capture::cursor();
        let s = capture::work_area(at)?.1;
        let (w, h) = (shot.w as u32, shot.h as u32);
        let screen = R::xywh(0.0, 0.0, shot.w as f32, shot.h as f32);
        let local = |r: &RECT| {
            R::new(
                (r.left - shot.x) as f32,
                (r.top - shot.y) as f32,
                (r.right - shot.x) as f32,
                (r.bottom - shot.y) as f32,
            )
            .clip(&screen)
        };
        let win = Win::new(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, shot.x, shot.y, shot.w, shot.h)?;
        let surf = Surface::new(g, win.0, w, h)?;
        let bmp = g.bitmap(&surf.dc, w, h, D2D1_BITMAP_OPTIONS_NONE, Some(&shot.px))?;
        let blur = blurred(g, &bmp, w, h, 18.0 * s)?;
        let mut o = Overlay {
            glass: picture_brush(&surf.dc, &blur, false)?,
            loupe: picture_brush(&surf.dc, &bmp, true)?,
            wins: wins.iter().map(local).filter(|r| r.w() > 0.0 && r.h() > 0.0).collect(),
            mons: capture::monitors().iter().map(local).collect(),
            mouse: p((at.x - shot.x) as f32, (at.y - shot.y) as f32),
            surf,
            win,
            shot,
            bmp,
            blur,
            s,
            sel: None,
            drag: Drag::None,
            tool: None,
            color: color.min(COLORS.len() - 1),
            size: size.min(WIDTHS.len() - 1),
            items: vec![],
            redo: vec![],
            cur: None,
            typing: false,
            start: P::default(),
            high: None,
            hot: None,
            frame: Default::default(),
            snap: true,
            dim: Anim { v: 0.0, to: 1.0 },
            bars: Anim::default(),
            sub: Anim::default(),
            hint: Anim { v: 0.0, to: 1.0 },
            glow: Default::default(),
            flash: 0.0,
            closing: false,
            clock: Instant::now(),
            born: Instant::now(),
        };
        let r = o.under_mouse();
        o.aim(r, false);
        o.update_cursor();
        Ok(o)
    }

    fn screen(&self) -> R {
        R::xywh(0.0, 0.0, self.shot.w as f32, self.shot.h as f32)
    }

    fn monitor(&self, at: P) -> R {
        self.mons.iter().find(|m| m.has(at)).copied().unwrap_or(self.screen())
    }

    /// Окно под курсором, а если его нет, весь монитор.
    fn under_mouse(&self) -> R {
        let q = self.mouse;
        self.wins.iter().find(|r| r.has(q)).copied().unwrap_or_else(|| self.monitor(q))
    }

    fn aim(&mut self, r: R, smooth: bool) {
        for (a, v) in self.frame.iter_mut().zip([r.x0, r.y0, r.x1, r.y1]) {
            a.to = v;
            if !smooth {
                a.v = v;
            }
        }
    }

    fn shown(&self) -> R {
        let [a, b, c, d] = self.frame;
        R::new(a.v, b.v, c.v, d.v)
    }

    fn set_sel(&mut self, r: R) {
        self.sel = Some(r);
        self.snap = false;
        self.aim(r, false);
    }

    fn col(&self) -> Col {
        COLORS[self.color]
    }

    fn width(&self) -> f32 {
        WIDTHS[self.size] * self.s
    }

    pub fn is_closed(&self) -> bool {
        self.closing && self.dim.v <= 0.0
    }

    /// Плавно убирает оверлей; после съёмки ещё и мигает, как затвор.
    pub fn close(&mut self, shutter: bool) {
        self.closing = true;
        self.flash = if shutter { 0.55 } else { 0.0 };
        self.dim.to = 0.0;
        self.bars.to = 0.0;
        self.sub.to = 0.0;
        self.hint.to = 0.0;
        self.typing = false;
        self.cur = None;
    }

    // ───────── Раскладка ─────────

    fn layout(&self) -> Option<Bars> {
        let sel = self.sel?;
        let s = self.s;
        let (btn, pad, gap, sep) = (36.0 * s, 6.0 * s, 2.0 * s, 15.0 * s);
        let copy = if is_ru() { 132.0 } else { 88.0 } * s;
        let h = btn + pad * 2.0;
        let w = pad * 2.0 + btn * 10.0 + gap * 10.0 + sep * 2.0 + copy;
        let sub_h = 40.0 * s;
        let off = 14.0 * s;
        let full = h + 8.0 * s + sub_h;
        let mon = self.monitor(p(sel.mid().x, sel.y1.min(self.screen().y1) - 1.0));
        let area = mon.grow(-10.0 * s);

        let below = sel.y1 + off + full <= area.y1;
        let above = !below && sel.y0 - off - full >= area.y0;
        let y = if below {
            sel.y1 + off
        } else if above {
            sel.y0 - off - h
        } else {
            sel.y1.min(area.y1) - off - h
        };
        let main = R::xywh(sel.mid().x - w / 2.0, y, w, h).inside(&area);
        let main = R::xywh(main.x0.round(), main.y0.round(), w, h);

        let mut b = Bars { main, sub: None, btns: vec![], seps: vec![], below };
        let mut x = main.x0 + pad;
        let y = main.y0 + pad;
        let mut put = |b: &mut Bars, id, w: f32| {
            b.btns.push((id, R::xywh(x, y, w, btn)));
            x += w + gap;
            if matches!(id, Id::Tool(Tool::Num) | Id::Undo) {
                b.seps.push((main, x + (sep - gap) / 2.0));
                x += sep;
            }
        };
        TOOLS.iter().for_each(|t| put(&mut b, Id::Tool(t.0), btn));
        for id in [Id::Undo, Id::Save, Id::Close] {
            put(&mut b, id, btn);
        }
        put(&mut b, Id::Copy, copy);

        if let Some(tool) = self.tool.filter(|t| *t != Tool::Blur) {
            let anchor = b.btns[tool as usize].1.mid().x;
            let cell = 28.0 * s;
            let w = pad * 2.0 + cell * 9.0 + sep;
            let y = if below { main.y1 + 8.0 * s } else { main.y0 - 8.0 * s - sub_h };
            let sub = R::xywh((anchor - w / 2.0).round(), y, w, sub_h).inside(&area);
            let mut x = sub.x0 + pad;
            for i in 0..9 {
                let id = if i < 6 { Id::Color(i) } else { Id::Size(i - 6) };
                b.btns.push((id, R::xywh(x, sub.y0 + (sub_h - cell) / 2.0, cell, cell)));
                x += cell;
                if i == 5 {
                    b.seps.push((sub, x + sep / 2.0));
                    x += sep;
                }
            }
            b.sub = Some(sub);
        }
        Some(b)
    }

    fn button_at(&self, q: P) -> Option<Id> {
        if !matches!(self.drag, Drag::None) {
            return None;
        }
        self.layout()?.btns.iter().find(|(_, r)| r.has(q)).map(|b| b.0)
    }

    fn on_panel(&self, q: P) -> bool {
        self.layout().is_some_and(|b| b.main.has(q) || b.sub.is_some_and(|r| r.has(q)))
    }

    /// Какие стороны рамки схвачены курсором.
    fn side_at(&self, q: P) -> u8 {
        let Some(r) = self.sel else { return 0 };
        let d = 7.0 * self.s;
        if !r.grow(d).has(q) {
            return 0;
        }
        let near = |a: f32, b: f32| (a - b).abs() <= d;
        let mut m = 0;
        if near(q.x, r.x0) {
            m |= L
        } else if near(q.x, r.x1) {
            m |= RT
        }
        if near(q.y, r.y0) {
            m |= T
        } else if near(q.y, r.y1) {
            m |= B
        }
        m
    }

    fn update_cursor(&self) {
        let shape = |side: u8| match side {
            s if s == L | T || s == RT | B => IDC_SIZENWSE,
            s if s == RT | T || s == L | B => IDC_SIZENESW,
            s if s & (L | RT) != 0 => IDC_SIZEWE,
            _ => IDC_SIZENS,
        };
        let q = self.mouse;
        let c: PCWSTR = match self.drag {
            Drag::New { .. } | Drag::Draw => IDC_CROSS,
            Drag::Move { .. } => IDC_SIZEALL,
            Drag::Size { side, .. } => shape(side),
            Drag::None if self.button_at(q).is_some() => IDC_HAND,
            Drag::None if self.on_panel(q) => IDC_ARROW,
            Drag::None if self.side_at(q) != 0 => shape(self.side_at(q)),
            Drag::None => match (self.sel, self.tool) {
                (Some(r), Some(Tool::Text)) if r.has(q) => IDC_IBEAM,
                (Some(r), None) if r.has(q) => IDC_SIZEALL,
                _ => IDC_CROSS,
            },
        };
        set_cursor(c);
    }

    // ───────── Ввод ─────────

    pub fn event(&mut self, e: &Ev) -> Out {
        if self.closing {
            return Out::None;
        }
        let at = p((e.l & 0xFFFF) as u16 as i16 as f32, (e.l >> 16 & 0xFFFF) as u16 as i16 as f32);
        let out = match e.msg {
            WM_MOUSEMOVE => {
                self.on_move(at);
                Out::None
            }
            WM_LBUTTONDOWN => {
                self.mouse = at;
                self.on_down(at)
            }
            WM_LBUTTONDBLCLK => {
                self.mouse = at;
                let inside = self.sel.is_some_and(|r| r.has(at));
                if inside && self.tool.is_none() && !self.on_panel(at) { Out::Copy } else { self.on_down(at) }
            }
            WM_LBUTTONUP => {
                self.on_move(at);
                self.on_up();
                Out::None
            }
            WM_RBUTTONUP => {
                // Правая кнопка отменяет по шагу: текст, инструмент, область, съёмку.
                if self.typing {
                    self.commit();
                } else if self.tool.is_some() {
                    self.tool = None;
                } else if self.sel.is_some() {
                    self.sel = None;
                    self.items.clear();
                    self.redo.clear();
                    self.snap = true;
                } else {
                    return Out::Cancel;
                }
                Out::None
            }
            WM_MOUSEWHEEL => {
                if self.tool.is_some() {
                    let up = (e.w >> 16) as u16 as i16 > 0;
                    let i = if up { (self.size + 1).min(2) } else { self.size.saturating_sub(1) };
                    self.press(Id::Size(i));
                }
                Out::None
            }
            WM_KEYDOWN => self.on_key(e.w as u16, e.ctrl, e.shift),
            WM_CHAR => {
                self.on_char(e.w as u16, e.shift);
                Out::None
            }
            _ => Out::None,
        };
        self.hot = self.button_at(self.mouse);
        if self.snap && matches!(self.drag, Drag::None) {
            let r = self.under_mouse();
            self.aim(r, true);
        }
        self.update_cursor();
        out
    }

    fn on_move(&mut self, at: P) {
        self.mouse = at;
        let lim = self.screen();
        match self.drag {
            Drag::New { from, .. } => {
                if self.sel.is_some() || (at.x - from.x).abs().max((at.y - from.y).abs()) > 4.0 * self.s {
                    let r = R::span(from, at);
                    self.set_sel(R::new(r.x0, r.y0, r.x1 + 1.0, r.y1 + 1.0).clip(&lim));
                }
            }
            Drag::Move { grab, orig } => {
                self.set_sel(orig.shift(at.x - grab.x, at.y - grab.y).inside(&lim));
            }
            Drag::Size { side, orig, grab } => {
                let (dx, dy) = (at.x - grab.x, at.y - grab.y);
                let mut r = orig;
                if side & L != 0 {
                    r.x0 += dx
                }
                if side & RT != 0 {
                    r.x1 += dx
                }
                if side & T != 0 {
                    r.y0 += dy
                }
                if side & B != 0 {
                    r.y1 += dy
                }
                let r = R::span(p(r.x0, r.y0), p(r.x1, r.y1));
                self.set_sel(R::new(r.x0, r.y0, r.x1.max(r.x0 + 1.0), r.y1.max(r.y0 + 1.0)).clip(&lim));
            }
            Drag::Draw => match &mut self.cur {
                Some(Item::Stroke { pts, .. }) => {
                    let l = pts[pts.len() - 1];
                    if (l.x - at.x).hypot(l.y - at.y) >= 2.0 {
                        pts.push(at);
                    }
                }
                Some(Item::Arrow { b, .. }) => *b = at,
                Some(Item::Rect { r, .. } | Item::Blur { r }) => {
                    *r = R::span(self.start, at);
                }
                _ => {}
            },
            Drag::None => {}
        }
    }

    fn on_down(&mut self, at: P) -> Out {
        if let Some(id) = self.button_at(at) {
            return self.press(id);
        }
        if self.on_panel(at) {
            return Out::None;
        }
        if self.typing {
            self.commit();
        }
        self.win.capture();
        let side = self.side_at(at);
        match self.sel {
            Some(orig) if side != 0 => self.drag = Drag::Size { side, orig, grab: at },
            Some(orig) if orig.has(at) => match self.tool {
                None => self.drag = Drag::Move { grab: at, orig },
                Some(t) => self.begin(t, at),
            },
            back => {
                self.sel = None;
                self.drag = Drag::New { from: at, back };
            }
        }
        Out::None
    }

    fn begin(&mut self, t: Tool, at: P) {
        let (col, w, s) = (self.col(), self.width(), self.s);
        self.start = at;
        self.drag = Drag::Draw;
        self.cur = Some(match t {
            Tool::Pen => Item::Stroke { pts: vec![at], col, w },
            Tool::Marker => Item::Stroke { pts: vec![at], col: col.a(0.42), w: w * 3.6 },
            Tool::Arrow => Item::Arrow { a: at, b: at, col, w },
            Tool::Rect => Item::Rect { r: R::span(at, at), col, w },
            Tool::Blur => Item::Blur { r: R::span(at, at) },
            Tool::Text => {
                let size = text_size(self.size) * s;
                self.drag = Drag::None;
                self.typing = true;
                Item::Text { at: p(at.x, at.y - size * 0.7), s: String::new(), col, size }
            }
            Tool::Num => {
                let n = 1 + self.items.iter().filter(|i| matches!(i, Item::Num { .. })).count();
                Item::Num { at, n, col, rad: num_rad(self.size) * s }
            }
        });
    }

    fn on_up(&mut self) {
        self.win.release();
        match std::mem::replace(&mut self.drag, Drag::None) {
            // Клик без протяжки: берём окно под курсором или возвращаем прежнюю область.
            Drag::New { back, .. } if self.sel.is_none() => {
                let r = back.unwrap_or_else(|| self.under_mouse());
                self.set_sel(r);
            }
            Drag::Draw => self.commit(),
            _ => {}
        }
    }

    fn commit(&mut self) {
        self.typing = false;
        if let Some(i) = self.cur.take().filter(|i| !i.is_empty()) {
            self.items.push(i);
            self.redo.clear();
        }
    }

    fn press(&mut self, id: Id) -> Out {
        match id {
            Id::Tool(t) => {
                self.commit();
                self.tool = if self.tool == Some(t) { None } else { Some(t) };
            }
            Id::Undo => self.undo(),
            Id::Color(i) => {
                self.color = i;
                let c = self.col();
                if let Some(Item::Text { col, .. }) = &mut self.cur {
                    *col = c;
                }
            }
            Id::Size(i) => {
                self.size = i;
                let v = text_size(i) * self.s;
                if let Some(Item::Text { size, .. }) = &mut self.cur {
                    *size = v;
                }
            }
            Id::Save => return self.finish(Out::Save),
            Id::Copy => return self.finish(Out::Copy),
            Id::Close => return Out::Cancel,
        }
        Out::None
    }

    fn finish(&mut self, out: Out) -> Out {
        if self.typing {
            self.commit();
        }
        if self.sel.is_none() {
            let r = self.under_mouse();
            self.set_sel(r);
        }
        out
    }

    fn undo(&mut self) {
        if self.typing {
            self.typing = false;
            self.cur = None;
        } else if let Some(i) = self.items.pop() {
            self.redo.push(i);
        }
    }

    fn on_key(&mut self, vk: u16, ctrl: bool, shift: bool) -> Out {
        let vk = VIRTUAL_KEY(vk);
        if vk == VK_ESCAPE {
            if self.typing {
                self.commit();
                return Out::None;
            }
            return Out::Cancel;
        }
        match vk {
            VK_C if ctrl => return self.finish(Out::Copy),
            VK_S if ctrl => return self.finish(Out::Save),
            VK_Z if ctrl && shift => self.do_redo(),
            VK_Y if ctrl => self.do_redo(),
            VK_Z if ctrl => self.undo(),
            _ if self.typing => {}
            VK_RETURN => return self.finish(Out::Copy),
            VK_A if ctrl => {
                let r = self.monitor(self.mouse);
                self.set_sel(r);
            }
            VK_C if self.sel.is_none() => {
                let (hex, col) = self.pixel(self.mouse);
                return Out::Hex(hex, col);
            }
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => {
                if let Some(r) = self.sel {
                    let (dx, dy) = match vk {
                        VK_LEFT => (-1.0, 0.0),
                        VK_RIGHT => (1.0, 0.0),
                        VK_UP => (0.0, -1.0),
                        _ => (0.0, 1.0),
                    };
                    let lim = self.screen();
                    self.set_sel(if shift {
                        R::new(r.x0, r.y0, (r.x1 + dx).max(r.x0 + 1.0), (r.y1 + dy).max(r.y0 + 1.0)).clip(&lim)
                    } else {
                        r.shift(dx, dy).inside(&lim)
                    });
                }
            }
            k if (VK_1.0..=VK_7.0).contains(&k.0) && self.sel.is_some() => {
                return self.press(Id::Tool(TOOLS[(k.0 - VK_1.0) as usize].0));
            }
            _ => {}
        }
        Out::None
    }

    fn do_redo(&mut self) {
        if let Some(i) = self.redo.pop().filter(|_| !self.typing) {
            self.items.push(i);
        }
    }

    fn on_char(&mut self, c: u16, shift: bool) {
        if !self.typing {
            return;
        }
        if c == 13 && !shift {
            self.commit();
            return;
        }
        let Some(Item::Text { s, .. }) = &mut self.cur else { return };
        match c {
            8 => {
                s.pop();
            }
            13 => s.push('\n'),
            0xD800..=0xDBFF => self.high = Some(c),
            0xDC00..=0xDFFF => {
                if let Some(h) = self.high.take() {
                    s.extend(char::decode_utf16([h, c]).flatten());
                }
            }
            32.. => s.extend(char::from_u32(c as u32)),
            _ => {}
        }
    }

    fn pixel(&self, at: P) -> (String, Col) {
        let x = (at.x as i32).clamp(0, self.shot.w - 1);
        let y = (at.y as i32).clamp(0, self.shot.h - 1);
        let i = ((y * self.shot.w + x) * 4) as usize;
        let [b, g, r] = [self.shot.px[i], self.shot.px[i + 1], self.shot.px[i + 2]];
        (format!("#{r:02X}{g:02X}{b:02X}"), rgb((r as u32) << 16 | (g as u32) << 8 | b as u32))
    }

    // ───────── Готовая картинка ─────────

    pub fn image(&self, g: &Gfx) -> Result<Image> {
        let r = self.sel.unwrap_or(self.screen());
        let (w, h) = (r.w() as u32, r.h() as u32);
        unsafe {
            let dc = g.context()?;
            let out = g.bitmap(&dc, w, h, D2D1_BITMAP_OPTIONS_TARGET, None)?;
            dc.SetTarget(&out);
            dc.BeginDraw();
            dc.SetTransform(&moved(-r.x0, -r.y0));
            let done = Painter::new(g, &dc).and_then(|p| {
                p.image(&self.bmp, r, Some(r));
                self.items.iter().try_for_each(|i| i.draw(&p, &self.blur))
            });
            dc.EndDraw(None, None)?;
            done?;
            Image::read(g, &dc, out, w, h)
        }
    }

    /// Прямоугольник монитора со снимком, чтобы показать уведомление там же.
    pub fn place(&self) -> (i32, i32) {
        let m = self.sel.unwrap_or(self.screen()).mid();
        (m.x as i32 + self.shot.x, m.y as i32 + self.shot.y)
    }

    // ───────── Отрисовка ─────────

    /// Рисует кадр. `true` значит, что нужен следующий.
    pub fn render(&mut self, g: &Gfx) -> Result<bool> {
        let dt = self.clock.elapsed().as_secs_f32().min(1.0 / 30.0);
        self.clock = Instant::now();
        let idle = matches!(self.drag, Drag::None | Drag::Draw);
        if !self.closing {
            self.bars.to = (self.sel.is_some() && idle) as u8 as f32;
            self.sub.to = self.tool.is_some_and(|t| t != Tool::Blur) as u8 as f32 * self.bars.to;
            self.hint.to = (self.sel.is_none() && idle) as u8 as f32;
        }
        let mut busy = self.typing;
        busy |= self.dim.step(dt, if self.closing { 22.0 } else { 16.0 });
        busy |= self.bars.step(dt, 20.0);
        busy |= self.sub.step(dt, 20.0);
        busy |= self.hint.step(dt, 14.0);
        for a in &mut self.frame {
            busy |= a.step(dt, 26.0);
        }
        for i in 0..self.glow.len() {
            self.glow[i].to = self.hot.is_some_and(|h| slot(h) == i) as u8 as f32;
            busy |= self.glow[i].step(dt, 24.0);
        }
        if self.flash > 0.0 {
            self.flash = (self.flash - dt * 3.6).max(0.0);
            busy = true;
        }
        self.surf.paint(g, |p| self.paint(p))?;
        Ok(busy)
    }

    fn paint(&self, p: &Painter) -> Result<()> {
        let all = self.screen();
        let s = self.s;
        p.image(&self.bmp, all, None);

        let r = self.sel.unwrap_or_else(|| self.shown());
        // Затемнение вокруг области.
        let c = rgb(0x07080C).a(0.56 * self.dim.v);
        p.rect(R::new(all.x0, all.y0, all.x1, r.y0), c);
        p.rect(R::new(all.x0, r.y1, all.x1, all.y1), c);
        p.rect(R::new(all.x0, r.y0, r.x0, r.y1), c);
        p.rect(R::new(r.x1, r.y0, all.x1, r.y1), c);

        p.clipped(r, || {
            self.items.iter().chain(&self.cur).try_for_each(|i| i.draw(p, &self.blur))
        })?;
        if let (true, Some(Item::Text { at, s: text, col, size })) = (self.typing, &self.cur) {
            let l = note(p, text, *size)?;
            let (w, h) = p.measure(&l);
            let (cx, cy, ch) = caret(&l, text);
            let frame = R::xywh(at.x, at.y, w.max(size * 0.5), h).grow(6.0 * s);
            p.dashed(frame, 6.0 * s, 1.0, PAPER.a(0.8));
            if self.born.elapsed().as_millis() % 1000 < 560 {
                p.rect(R::xywh(at.x + cx, at.y + cy + ch * 0.12, 2.0 * s, ch * 0.76), *col);
            }
        }

        p.fade.set(self.dim.v);
        self.paint_frame(p, r);
        if self.flash > 0.0 {
            p.fade.set(1.0);
            p.rect(r, PAPER.a(self.flash));
            p.fade.set(self.dim.v);
        }
        let bars = self.layout();
        self.paint_size(p, r, bars.as_ref().is_none_or(|b| b.below))?;

        let aiming = self.sel.is_none() || matches!(self.drag, Drag::New { .. } | Drag::Size { .. });
        if aiming && !self.closing {
            self.paint_loupe(p)?;
        }
        p.fade.set(self.hint.v * self.dim.v);
        self.paint_hint(p)?;
        if let Some(b) = bars {
            self.paint_bars(p, &b)?;
        }
        p.fade.set(1.0);
        Ok(())
    }

    /// Рамка видоискателя: тонкая линия и яркие уголки.
    fn paint_frame(&self, p: &Painter, r: R) {
        let s = self.s;
        p.outline(r.grow(1.5), 0.0, 1.0, INK.a(0.45));
        p.outline(r.grow(0.5), 0.0, 1.0, PAPER.a(0.85));
        let t = 3.0 * s;
        let lx = (22.0 * s).min(r.w() / 2.0) + t;
        let ly = (22.0 * s).min(r.h() / 2.0) + t;
        let o = r.grow(t).clip(&self.screen());
        for (left, top) in [(true, true), (false, true), (true, false), (false, false)] {
            let x = if left { o.x0 } else { o.x1 - lx };
            let y = if top { o.y0 } else { o.y1 - t };
            p.rect(R::xywh(x, y, lx, t), LIME);
            let x = if left { o.x0 } else { o.x1 - t };
            let y = if top { o.y0 } else { o.y1 - ly };
            p.rect(R::xywh(x, y, t, ly), LIME);
        }
        if self.sel.is_some() && r.w() > 110.0 * s && r.h() > 110.0 * s {
            let (m, k) = (r.mid(), 9.0 * s);
            for x in [o.x0, o.x1 - t] {
                p.rect(R::xywh(x, m.y - k, t, k * 2.0), LIME);
            }
            for y in [o.y0, o.y1 - t] {
                p.rect(R::xywh(m.x - k, y, k * 2.0, t), LIME);
            }
        }
    }

    fn paint_size(&self, p: &Painter, r: R, outside: bool) -> Result<()> {
        let s = self.s;
        let text = format!("{} × {}", r.w().round(), r.h().round());
        let w = p.width(&text, 14.0 * s, 600)? + 20.0 * s;
        let h = 26.0 * s;
        let mon = self.monitor(crate::gfx::p(r.x0.max(0.0), r.y0.max(0.0)));
        let fits = outside && r.y0 - h - 10.0 * s >= mon.y0 + 4.0 * s;
        let y = if fits { r.y0 - h - 10.0 * s } else { r.y0 + 12.0 * s };
        let x = if fits { r.x0 } else { r.x0 + 12.0 * s };
        let pill = R::xywh(x, y, w, h).inside(&mon);
        p.glass(pill, h / 2.0, &self.glass);
        p.center(&text, 14.0 * s, 600, pill, PAPER)
    }

    fn paint_loupe(&self, p: &Painter) -> Result<()> {
        const N: f32 = 15.0;
        let s = self.s;
        let q = self.mouse;
        let mon = self.monitor(q);
        if self.sel.is_none() && matches!(self.drag, Drag::None) {
            // Две линии рядом, чтобы прицел был виден и на белом, и на чёрном.
            for (d, c) in [(0.0, PAPER.a(0.45)), (1.0, INK.a(0.35))] {
                p.rect(R::xywh(mon.x0, q.y + d, mon.w(), 1.0), c);
                p.rect(R::xywh(q.x + d, mon.y0, 1.0, mon.h()), c);
            }
        }
        let cell = (8.0 * s).round();
        let lens = cell * N;
        let pad = 6.0 * s;
        let (w, h) = (lens + pad * 2.0, lens + pad * 2.0 + 44.0 * s);
        let gap = 22.0 * s;
        let x = if q.x + gap + w < mon.x1 { q.x + gap } else { q.x - gap - w };
        let y = if q.y + gap + h < mon.y1 { q.y + gap } else { q.y - gap - h };
        let panel = R::xywh(x, y, w, h);
        p.glass(panel, 16.0 * s, &self.glass);

        let view = R::xywh(x + pad, y + pad, lens, lens);
        let half = (N - 1.0) / 2.0;
        unsafe {
            self.loupe.SetTransform(&Matrix3x2 {
                m11: cell,
                m12: 0.0,
                m21: 0.0,
                m22: cell,
                m31: view.x0 - (q.x - half) * cell,
                m32: view.y0 - (q.y - half) * cell,
            });
            self.loupe.SetOpacity(p.fade.get());
            p.dc.FillRoundedRectangle(&rr(view, 11.0 * s), &self.loupe);
        }
        p.outline(view.grow(-0.5), 11.0 * s, 1.0, PAPER.a(0.18));
        let dot = R::xywh(view.x0 + half * cell, view.y0 + half * cell, cell, cell);
        p.outline(dot.grow(1.5), 1.0, 1.0, INK.a(0.8));
        p.outline(dot.grow(0.5), 1.0, 1.5, LIME);

        let (hex, col) = self.pixel(q);
        let line = view.y1 + 15.0 * s;
        let chip = R::xywh(view.x0 + 4.0 * s, line - 6.0 * s, 12.0 * s, 12.0 * s);
        p.round(chip, 3.5 * s, col);
        p.outline(chip, 3.5 * s, 1.0, PAPER.a(0.35));
        p.left(&hex, 14.0 * s, 600, chip.x1 + 7.0 * s, line, PAPER)?;
        let pos = format!("{}, {}", q.x as i32 + self.shot.x, q.y as i32 + self.shot.y);
        p.left(&pos, 12.0 * s, 400, chip.x0, line + 18.0 * s, MUTED)
    }

    fn paint_hint(&self, p: &Painter) -> Result<()> {
        if self.hint.v <= 0.0 {
            return Ok(());
        }
        let s = self.s;
        let parts = [
            (tr("Тяни", "Drag"), tr("область", "area")),
            (tr("Клик", "Click"), tr("окно", "window")),
            ("C", tr("цвет", "color")),
            ("Esc", tr("выход", "exit")),
        ];
        let (pad, gap, inner) = (18.0 * s, 20.0 * s, 7.0 * s);
        let mut w = pad * 2.0 - gap;
        for (k, v) in parts {
            w += p.width(k, 14.0 * s, 600)? + inner + p.width(v, 14.0 * s, 400)? + gap;
        }
        let mon = self.monitor(self.mouse);
        let h = 38.0 * s;
        // Уезжает от курсора вниз, чтобы не закрывать то, что снимают.
        let top = self.mouse.y > mon.y0 + 150.0 * s;
        let y = if top { mon.y0 + 26.0 * s } else { mon.y1 - 90.0 * s };
        let slide = (1.0 - self.hint.v) * 10.0 * s * if top { -1.0 } else { 1.0 };
        let r = R::xywh((mon.mid().x - w / 2.0).round(), y + slide, w, h);
        p.glass(r, h / 2.0, &self.glass);
        let mut x = r.x0 + pad;
        for (k, v) in parts {
            p.left(k, 14.0 * s, 600, x, r.mid().y, LIME)?;
            x += p.width(k, 14.0 * s, 600)? + inner;
            p.left(v, 14.0 * s, 400, x, r.mid().y, PAPER)?;
            x += p.width(v, 14.0 * s, 400)? + gap;
        }
        Ok(())
    }

    fn paint_bars(&self, p: &Painter, b: &Bars) -> Result<()> {
        if self.bars.v <= 0.0 {
            return Ok(());
        }
        let s = self.s;
        let dir = if b.below { 1.0 } else { -1.0 };
        let base = self.bars.v * self.dim.v;
        let main_dy = (1.0 - self.bars.v) * 12.0 * s * dir;
        let sub_dy = (1.0 - self.sub.v) * 8.0 * s * -dir + main_dy;

        p.fade.set(base);
        p.glass(b.main.shift(0.0, main_dy), 15.0 * s, &self.glass);
        if let Some(sub) = b.sub {
            p.fade.set(base * self.sub.v);
            p.glass(sub.shift(0.0, sub_dy), 14.0 * s, &self.glass);
        }
        for (owner, x) in &b.seps {
            let (dy, f) = if *owner == b.main { (main_dy, 1.0) } else { (sub_dy, self.sub.v) };
            p.fade.set(base * f);
            let m = owner.mid().y + dy;
            p.rect(R::new(x.round(), m - 10.0 * s, x.round() + 1.0, m + 10.0 * s), PAPER.a(0.16));
        }

        for (id, r) in &b.btns {
            let glow = self.glow[slot(*id)].v;
            let is_sub = matches!(id, Id::Color(_) | Id::Size(_));
            p.fade.set(if is_sub { base * self.sub.v } else { base });
            let r = r.shift(0.0, if is_sub { sub_dy } else { main_dy });
            let m = r.mid();
            let rad = 10.0 * s;
            let plain = |on: bool| if on { INK } else { PAPER.a(0.86 + 0.14 * glow) };
            match *id {
                Id::Tool(t) => {
                    let on = self.tool == Some(t);
                    p.round(r, rad, if on { LIME } else { PAPER.a(0.13 * glow) });
                    p.icon(TOOLS[t as usize].2, m, 21.0 * s, plain(on))?;
                }
                Id::Undo => {
                    let live = !self.items.is_empty() || self.typing;
                    p.round(r, rad, PAPER.a(if live { 0.13 * glow } else { 0.0 }));
                    p.icon(I_UNDO, m, 21.0 * s, if live { plain(false) } else { PAPER.a(0.28) })?;
                }
                Id::Save | Id::Close => {
                    p.round(r, rad, PAPER.a(0.13 * glow));
                    p.icon(if *id == Id::Save { I_SAVE } else { I_CLOSE }, m, 21.0 * s, plain(false))?;
                }
                Id::Copy => {
                    p.round(r, rad, LIME.mix(PAPER, 0.35 * glow));
                    p.icon(I_COPY, crate::gfx::p(r.x0 + 21.0 * s, m.y), 19.0 * s, INK)?;
                    p.left(tr("Копировать", "Copy"), 14.5 * s, 600, r.x0 + 37.0 * s, m.y, INK)?;
                }
                Id::Color(i) => {
                    let on = self.color == i;
                    p.disc(m, (8.0 + glow) * s, COLORS[i]);
                    p.ring(m, (8.0 + glow) * s, 1.0, PAPER.a(0.22));
                    if on {
                        p.ring(m, 11.5 * s, 1.8 * s, PAPER);
                    }
                }
                Id::Size(i) => {
                    let on = self.size == i;
                    let c = if on { LIME } else { PAPER.a(0.5 + 0.4 * glow) };
                    p.disc(m, [2.5, 4.5, 7.0][i] * s, c);
                }
            }
        }

        // Подсказка к кнопке, на которую навели.
        if let Some((id, r)) = self.hot.and_then(|h| b.btns.iter().find(|x| x.0 == h)) {
            let (name, key) = match *id {
                Id::Tool(t) => {
                    let [ru, en] = TOOLS[t as usize].1;
                    (tr(ru, en), (t as usize + 1).to_string())
                },
                Id::Undo => (tr("Отменить", "Undo"), "Ctrl Z".into()),
                Id::Save => (tr("Сохранить файл", "Save file"), "Ctrl S".into()),
                Id::Close => (tr("Закрыть", "Close"), "Esc".into()),
                Id::Copy => (tr("В буфер обмена", "To clipboard"), "Enter".into()),
                _ => return Ok(()),
            };
            p.fade.set(base * self.glow[slot(*id)].v);
            let (tw, kw) = (p.width(name, 13.0 * s, 400)?, p.width(&key, 13.0 * s, 600)?);
            let (w, h) = (tw + kw + 28.0 * s, 28.0 * s);
            let y = if b.below { b.main.y0 - h - 8.0 * s } else { b.main.y1 + 8.0 * s };
            let tip = R::xywh((r.mid().x - w / 2.0).round(), y, w, h).inside(&self.monitor(b.main.mid()));
            p.glass(tip, 9.0 * s, &self.glass);
            p.left(name, 13.0 * s, 400, tip.x0 + 10.0 * s, tip.mid().y, PAPER)?;
            p.left(&key, 13.0 * s, 600, tip.x0 + 18.0 * s + tw, tip.mid().y, LIME)?;
        }
        Ok(())
    }
}

fn text_size(i: usize) -> f32 {
    [18.0, 26.0, 42.0][i]
}

fn num_rad(i: usize) -> f32 {
    [13.0, 17.0, 24.0][i]
}
