//! Пометки поверх снимка: рисуются одинаково на экране и в готовом файле.
use crate::gfx::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::{DWRITE_HIT_TEST_METRICS, IDWriteTextLayout};
use windows::core::Result;

pub enum Item {
    Stroke { pts: Vec<P>, col: Col, w: f32 },
    Arrow { a: P, b: P, col: Col, w: f32 },
    Rect { r: R, col: Col, w: f32 },
    Blur { r: R },
    Text { at: P, s: String, col: Col, size: f32 },
    Num { at: P, n: usize, col: Col, rad: f32 },
}

impl Item {
    /// Случайный клик не должен оставлять невидимую пометку.
    pub fn is_empty(&self) -> bool {
        match self {
            Item::Stroke { pts, .. } => pts.is_empty(),
            Item::Arrow { a, b, .. } => (b.x - a.x).hypot(b.y - a.y) < 6.0,
            Item::Rect { r, .. } | Item::Blur { r } => r.w() < 4.0 || r.h() < 4.0,
            Item::Text { s, .. } => s.trim().is_empty(),
            Item::Num { .. } => false,
        }
    }

    pub fn draw(&self, p: &Painter, blur: &windows::Win32::Graphics::Direct2D::ID2D1Bitmap1) -> Result<()> {
        match self {
            Item::Stroke { pts, col, w } => stroke(p, pts, *col, *w),
            Item::Arrow { a, b, col, w } => arrow(p, *a, *b, *col, *w),
            Item::Rect { r, col, w } => {
                p.outline(*r, 5.0f32.min(r.w() / 2.0).min(r.h() / 2.0), *w, *col);
                Ok(())
            }
            Item::Blur { r } => {
                p.image(blur, *r, Some(*r));
                Ok(())
            }
            Item::Text { at, s, col, size } => {
                let l = note(p, s, *size)?;
                let shade = if col.is_light() { INK.a(0.55) } else { PAPER.a(0.45) };
                p.layout(&l, crate::gfx::p(at.x + 1.0, at.y + 1.5), shade);
                p.layout(&l, *at, *col);
                Ok(())
            }
            Item::Num { at, n, col, rad } => {
                p.disc(crate::gfx::p(at.x, at.y + 1.5), rad + 1.5, INK.a(0.35));
                p.disc(*at, *rad, *col);
                let ink = if col.is_light() { INK } else { PAPER };
                let r = R::new(at.x, at.y, at.x, at.y);
                p.center(&n.to_string(), rad * 1.15, 700, r, ink)
            }
        }
    }
}

pub fn note(p: &Painter, s: &str, size: f32) -> Result<IDWriteTextLayout> {
    p.g.layout(s, size, 600, Font::Note)
}

/// Где стоит курсор в конце набираемого текста: x, y и высота.
pub fn caret(l: &IDWriteTextLayout, s: &str) -> (f32, f32, f32) {
    let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
    let _ = unsafe { l.HitTestTextPosition(s.encode_utf16().count() as u32, false, &mut x, &mut y, &mut m) };
    (x, y, m.height)
}

fn stroke(p: &Painter, pts: &[P], col: Col, w: f32) -> Result<()> {
    if let [only] = pts {
        p.disc(*only, w / 2.0, col);
        return Ok(());
    }
    // Ведём кривую через середины отрезков, тогда линия мыши не выглядит ломаной.
    let geo = p.shape(|s| unsafe {
        s.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_HOLLOW);
        for q in pts.windows(2).skip(1) {
            let mid = crate::gfx::p((q[0].x + q[1].x) / 2.0, (q[0].y + q[1].y) / 2.0);
            s.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT { point1: q[0], point2: mid });
        }
        s.AddLine(pts[pts.len() - 1]);
        s.EndFigure(D2D1_FIGURE_END_OPEN);
    })?;
    p.stroke(&geo, w, col);
    Ok(())
}

/// Стрелка с хвостом, который сужается к началу.
fn arrow(p: &Painter, a: P, b: P, col: Col, w: f32) -> Result<()> {
    let len = (b.x - a.x).hypot(b.y - a.y);
    if len < 1.0 {
        return Ok(());
    }
    let (ux, uy) = ((b.x - a.x) / len, (b.y - a.y) / len);
    let head = (w * 4.0 + 11.0).min(len * 0.7);
    let at = |along: f32, side: f32| crate::gfx::p(a.x + ux * along - uy * side, a.y + uy * along + ux * side);
    let (tail, neck, barb) = (w * 0.18, w * 0.55, head * 0.52);
    let geo = p.shape(|s| unsafe {
        s.BeginFigure(at(0.0, tail), D2D1_FIGURE_BEGIN_FILLED);
        for q in [
            at(len - head * 0.82, neck),
            at(len - head, barb),
            at(len, 0.0),
            at(len - head, -barb),
            at(len - head * 0.82, -neck),
            at(0.0, -tail),
        ] {
            s.AddLine(q);
        }
        s.EndFigure(D2D1_FIGURE_END_CLOSED);
    })?;
    p.fill(&geo, col);
    p.stroke(&geo, w * 0.45, col);
    Ok(())
}
