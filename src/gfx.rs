//! Direct2D поверх DirectComposition: прозрачные окна, матовое стекло, текст и иконки.
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, hash_map::Entry};
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::{
    Direct2D::Common::*, Direct2D::*, Direct3D::*, Direct3D11::*, DirectComposition::*,
    DirectWrite::*, Dxgi::Common::*, Dxgi::*,
};
use windows::core::{Interface, PCWSTR, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

pub type P = Vector2;
pub const fn p(x: f32, y: f32) -> P {
    Vector2 { x, y }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct R {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl R {
    pub const fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        R { x0, y0, x1, y1 }
    }
    pub const fn xywh(x: f32, y: f32, w: f32, h: f32) -> Self {
        R { x0: x, y0: y, x1: x + w, y1: y + h }
    }
    pub fn span(a: P, b: P) -> Self {
        R::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y))
    }
    pub fn w(&self) -> f32 {
        self.x1 - self.x0
    }
    pub fn h(&self) -> f32 {
        self.y1 - self.y0
    }
    pub fn mid(&self) -> P {
        p((self.x0 + self.x1) / 2.0, (self.y0 + self.y1) / 2.0)
    }
    pub fn has(&self, q: P) -> bool {
        q.x >= self.x0 && q.x < self.x1 && q.y >= self.y0 && q.y < self.y1
    }
    pub fn grow(&self, d: f32) -> Self {
        R::new(self.x0 - d, self.y0 - d, self.x1 + d, self.y1 + d)
    }
    pub fn shift(&self, x: f32, y: f32) -> Self {
        R::new(self.x0 + x, self.y0 + y, self.x1 + x, self.y1 + y)
    }
    pub fn clip(&self, o: &R) -> Self {
        R::new(self.x0.max(o.x0), self.y0.max(o.y0), self.x1.min(o.x1), self.y1.min(o.y1))
    }
    /// Сдвигает прямоугольник так, чтобы он целиком лежал внутри `o`.
    pub fn inside(&self, o: &R) -> Self {
        let x = self.x0.min(o.x1 - self.w()).max(o.x0);
        let y = self.y0.min(o.y1 - self.h()).max(o.y0);
        R::xywh(x, y, self.w(), self.h())
    }
    pub fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x0, top: self.y0, right: self.x1, bottom: self.y1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Col(pub f32, pub f32, pub f32, pub f32);

pub const fn rgb(hex: u32) -> Col {
    Col(
        ((hex >> 16) & 255) as f32 / 255.0,
        ((hex >> 8) & 255) as f32 / 255.0,
        (hex & 255) as f32 / 255.0,
        1.0,
    )
}

impl Col {
    pub fn a(self, a: f32) -> Col {
        Col(self.0, self.1, self.2, self.3 * a)
    }
    pub fn mix(self, o: Col, t: f32) -> Col {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Col(m(self.0, o.0), m(self.1, o.1), m(self.2, o.2), m(self.3, o.3))
    }
    pub fn is_light(self) -> bool {
        self.0 * 0.299 + self.1 * 0.587 + self.2 * 0.114 > 0.6
    }
}

pub const INK: Col = rgb(0x12141A);
pub const PAPER: Col = rgb(0xF3F5F8);
pub const MUTED: Col = rgb(0xA3AAB8);
pub const LIME: Col = rgb(0xC8FF3E);

/// Значение, которое плавно догоняет цель.
#[derive(Clone, Copy, Default)]
pub struct Anim {
    pub v: f32,
    pub to: f32,
}

impl Anim {
    pub fn at(v: f32) -> Self {
        Anim { v, to: v }
    }
    pub fn set(&mut self, v: f32) {
        *self = Anim::at(v);
    }
    /// Возвращает `true`, пока движение не закончено.
    pub fn step(&mut self, dt: f32, rate: f32) -> bool {
        let d = self.to - self.v;
        if d.abs() < 0.004 {
            self.v = self.to;
            return false;
        }
        self.v += d * (1.0 - (-rate * dt).exp());
        true
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Font {
    Ui,
    Note,
}

pub struct Gfx {
    d3d: ID3D11Device,
    dxgi: IDXGIFactory2,
    pub d2d: ID2D1Device,
    pub factory: ID2D1Factory1,
    dwrite: IDWriteFactory,
    dcomp: IDCompositionDevice,
    pub round: ID2D1StrokeStyle1,
    dash: ID2D1StrokeStyle1,
    formats: RefCell<HashMap<(u32, i32, Font), IDWriteTextFormat>>,
}

impl Gfx {
    pub fn new() -> Result<Self> {
        unsafe {
            let make = |kind| {
                let mut dev = None;
                D3D11CreateDevice(
                    None,
                    kind,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut dev),
                    None,
                    None,
                )
                .map(|_| dev.unwrap())
            };
            let d3d: ID3D11Device =
                make(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| make(D3D_DRIVER_TYPE_WARP))?;
            let dxdev: IDXGIDevice = d3d.cast()?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let style = |dash| D2D1_STROKE_STYLE_PROPERTIES1 {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 10.0,
                dashStyle: dash,
                ..Default::default()
            };
            Ok(Gfx {
                dxgi: dxdev.GetAdapter()?.GetParent()?,
                d2d: factory.CreateDevice(&dxdev)?,
                round: factory.CreateStrokeStyle(&style(D2D1_DASH_STYLE_SOLID), None)?,
                dash: factory.CreateStrokeStyle(&style(D2D1_DASH_STYLE_CUSTOM), Some(&[3.0, 4.0]))?,
                factory,
                dwrite: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                dcomp: DCompositionCreateDevice(&dxdev)?,
                d3d,
                formats: Default::default(),
            })
        }
    }

    /// Видеокарта могла пропасть: сон, обновление драйвера.
    pub fn alive(&self) -> bool {
        unsafe { self.d3d.GetDeviceRemovedReason().is_ok() }
    }

    pub fn context(&self) -> Result<ID2D1DeviceContext> {
        unsafe {
            let dc = self.d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            Ok(dc)
        }
    }

    pub fn layout(&self, s: &str, size: f32, weight: i32, font: Font) -> Result<IDWriteTextLayout> {
        let key = (size.to_bits(), weight, font);
        let mut cache = self.formats.borrow_mut();
        if let Entry::Vacant(slot) = cache.entry(key) {
            let family = match font {
                Font::Ui => w!("Bahnschrift"),
                Font::Note => w!("Segoe UI"),
            };
            let f = unsafe {
                self.dwrite.CreateTextFormat(
                    family,
                    None,
                    DWRITE_FONT_WEIGHT(weight),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("ru-ru"),
                )?
            };
            slot.insert(f);
        }
        let text: Vec<u16> = s.encode_utf16().collect();
        unsafe { self.dwrite.CreateTextLayout(&text, &cache[&key], 8192.0, 8192.0) }
    }

    pub fn bitmap(&self, dc: &ID2D1DeviceContext, w: u32, h: u32, opt: D2D1_BITMAP_OPTIONS, data: Option<&[u8]>) -> Result<ID2D1Bitmap1> {
        unsafe {
            dc.CreateBitmap(
                D2D_SIZE_U { width: w, height: h },
                data.map(|d| d.as_ptr() as _),
                w * 4,
                &props(opt),
            )
        }
    }
}

fn props(opt: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: opt,
        ..Default::default()
    }
}

/// Поверхность окна. Окно должно быть создано с WS_EX_NOREDIRECTIONBITMAP.
pub struct Surface {
    pub dc: ID2D1DeviceContext,
    swap: IDXGISwapChain1,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
}

impl Surface {
    pub fn new(g: &Gfx, hwnd: HWND, w: u32, h: u32) -> Result<Self> {
        unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let swap = g.dxgi.CreateSwapChainForComposition(&g.d3d, &desc, None)?;
            let dc = g.context()?;
            let back: IDXGISurface = swap.GetBuffer(0)?;
            let opt = D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
            dc.SetTarget(&dc.CreateBitmapFromDxgiSurface(&back, Some(&props(opt)))?);
            let target = g.dcomp.CreateTargetForHwnd(hwnd, true)?;
            let visual = g.dcomp.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            g.dcomp.Commit()?;
            Ok(Surface { dc, swap, _target: target, _visual: visual })
        }
    }

    pub fn paint(&self, g: &Gfx, f: impl FnOnce(&Painter) -> Result<()>) -> Result<()> {
        unsafe {
            self.dc.BeginDraw();
            self.dc.Clear(None);
            let drawn = Painter::new(g, &self.dc).and_then(|p| f(&p));
            self.dc.EndDraw(None, None)?;
            drawn?;
            self.swap.Present(1, DXGI_PRESENT(0)).ok()
        }
    }
}

pub struct Painter<'a> {
    pub g: &'a Gfx,
    pub dc: &'a ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
    /// Общая непрозрачность всего, что рисуется дальше.
    pub fade: Cell<f32>,
}

impl<'a> Painter<'a> {
    pub fn new(g: &'a Gfx, dc: &'a ID2D1DeviceContext) -> Result<Self> {
        let brush = unsafe { dc.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)? };
        Ok(Painter { g, dc, brush, fade: Cell::new(1.0) })
    }

    fn b(&self, c: Col) -> &ID2D1SolidColorBrush {
        let c = D2D1_COLOR_F { r: c.0, g: c.1, b: c.2, a: c.3 * self.fade.get() };
        unsafe { self.brush.SetColor(&c) };
        &self.brush
    }

    pub fn rect(&self, r: R, c: Col) {
        if r.w() > 0.0 && r.h() > 0.0 {
            unsafe { self.dc.FillRectangle(&r.d2d(), self.b(c)) }
        }
    }

    pub fn round(&self, r: R, rad: f32, c: Col) {
        unsafe { self.dc.FillRoundedRectangle(&rr(r, rad), self.b(c)) }
    }

    pub fn outline(&self, r: R, rad: f32, width: f32, c: Col) {
        unsafe { self.dc.DrawRoundedRectangle(&rr(r, rad), self.b(c), width, None) }
    }

    pub fn dashed(&self, r: R, rad: f32, width: f32, c: Col) {
        unsafe { self.dc.DrawRoundedRectangle(&rr(r, rad), self.b(c), width, &self.g.dash) }
    }

    pub fn disc(&self, at: P, rad: f32, c: Col) {
        let e = D2D1_ELLIPSE { point: at, radiusX: rad, radiusY: rad };
        unsafe { self.dc.FillEllipse(&e, self.b(c)) }
    }

    pub fn ring(&self, at: P, rad: f32, width: f32, c: Col) {
        let e = D2D1_ELLIPSE { point: at, radiusX: rad, radiusY: rad };
        unsafe { self.dc.DrawEllipse(&e, self.b(c), width, None) }
    }

    /// Мягкая тень под скруглённой панелью.
    pub fn shadow(&self, r: R, rad: f32, size: f32, strength: f32) {
        const N: i32 = 16;
        for i in 0..N {
            // Слои плотнее к центру, поэтому у тени нет заметного внешнего края.
            let d = size * (1.0 - i as f32 / N as f32);
            let c = Col(0.0, 0.0, 0.0, strength * 2.0 * (i + 1) as f32 / (N * (N + 1)) as f32);
            self.round(r.grow(d).shift(0.0, size * 0.35), rad + d, c);
        }
    }

    /// Матовое стекло: `blur` это кисть с размытым снимком экрана.
    pub fn glass(&self, r: R, rad: f32, blur: &ID2D1BitmapBrush1) {
        self.shadow(r, rad, 16.0, 0.30);
        unsafe {
            blur.SetOpacity(self.fade.get());
            self.dc.FillRoundedRectangle(&rr(r, rad), blur);
        }
        self.round(r, rad, INK.a(0.86));
        self.outline(r.grow(-0.5), rad - 0.5, 1.0, PAPER.a(0.14));
    }

    pub fn measure(&self, l: &IDWriteTextLayout) -> (f32, f32) {
        let mut m = DWRITE_TEXT_METRICS::default();
        let _ = unsafe { l.GetMetrics(&mut m) };
        (m.widthIncludingTrailingWhitespace, m.height)
    }

    pub fn layout(&self, l: &IDWriteTextLayout, at: P, c: Col) {
        unsafe { self.dc.DrawTextLayout(at, l, self.b(c), D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT) }
    }

    pub fn width(&self, s: &str, size: f32, weight: i32) -> Result<f32> {
        Ok(self.measure(&self.g.layout(s, size, weight, Font::Ui)?).0)
    }

    /// Текст по центру прямоугольника.
    pub fn center(&self, s: &str, size: f32, weight: i32, r: R, c: Col) -> Result<()> {
        let l = self.g.layout(s, size, weight, Font::Ui)?;
        let (w, h) = self.measure(&l);
        self.layout(&l, p((r.mid().x - w / 2.0).round(), (r.mid().y - h / 2.0).round()), c);
        Ok(())
    }

    /// Текст от левого края, по центру по высоте.
    pub fn left(&self, s: &str, size: f32, weight: i32, x: f32, y: f32, c: Col) -> Result<()> {
        let l = self.g.layout(s, size, weight, Font::Ui)?;
        let h = self.measure(&l).1;
        self.layout(&l, p(x.round(), (y - h / 2.0).round()), c);
        Ok(())
    }

    /// Иконка из мини-SVG (команды M, L, C, Z в сетке 24×24).
    pub fn icon(&self, d: &str, at: P, size: f32, c: Col) -> Result<()> {
        let k = size / 24.0;
        let map = |x: f32, y: f32| p(at.x + (x - 12.0) * k, at.y + (y - 12.0) * k);
        let geo = self.shape(|s| unsafe {
            let mut open = false;
            let mut t = d.split_ascii_whitespace();
            let end = |open: &mut bool, how| {
                if std::mem::take(open) {
                    s.EndFigure(how);
                }
            };
            while let Some(cmd) = t.next() {
                let mut pt = || {
                    let mut n = || t.next().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                    let (x, y) = (n(), n());
                    map(x, y)
                };
                match cmd {
                    "M" => {
                        end(&mut open, D2D1_FIGURE_END_OPEN);
                        s.BeginFigure(pt(), D2D1_FIGURE_BEGIN_HOLLOW);
                        open = true;
                    }
                    "L" => s.AddLine(pt()),
                    "C" => s.AddBezier(&D2D1_BEZIER_SEGMENT { point1: pt(), point2: pt(), point3: pt() }),
                    "Z" => end(&mut open, D2D1_FIGURE_END_CLOSED),
                    _ => {}
                }
            }
            end(&mut open, D2D1_FIGURE_END_OPEN);
        })?;
        self.stroke(&geo, 1.8 * k, c);
        Ok(())
    }

    pub fn shape(&self, f: impl FnOnce(&ID2D1GeometrySink)) -> Result<ID2D1PathGeometry1> {
        unsafe {
            let geo = self.g.factory.CreatePathGeometry()?;
            let sink = geo.Open()?;
            sink.SetFillMode(D2D1_FILL_MODE_WINDING);
            f(&sink);
            sink.Close()?;
            Ok(geo)
        }
    }

    pub fn stroke(&self, geo: &ID2D1PathGeometry1, width: f32, c: Col) {
        unsafe { self.dc.DrawGeometry(geo, self.b(c), width, &self.g.round) }
    }

    pub fn fill(&self, geo: &ID2D1PathGeometry1, c: Col) {
        unsafe { self.dc.FillGeometry(geo, self.b(c), None) }
    }

    pub fn image(&self, bmp: &ID2D1Bitmap1, to: R, from: Option<R>) {
        let src = from.map(|r| r.d2d());
        unsafe {
            self.dc.DrawBitmap(
                bmp,
                Some(&to.d2d()),
                self.fade.get(),
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                src.as_ref().map(|r| r as *const _),
                None,
            )
        }
    }

    pub fn clipped(&self, r: R, f: impl FnOnce() -> Result<()>) -> Result<()> {
        unsafe {
            self.dc.PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_ALIASED);
            let done = f();
            self.dc.PopAxisAlignedClip();
            done
        }
    }
}

pub fn rr(r: R, rad: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: rad, radiusY: rad }
}

/// Кисть, которая красит картинкой, привязанной к координатам окна.
pub fn picture_brush(dc: &ID2D1DeviceContext, bmp: &ID2D1Bitmap1, crisp: bool) -> Result<ID2D1BitmapBrush1> {
    let prop = D2D1_BITMAP_BRUSH_PROPERTIES1 {
        extendModeX: D2D1_EXTEND_MODE_CLAMP,
        extendModeY: D2D1_EXTEND_MODE_CLAMP,
        interpolationMode: if crisp {
            D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR
        } else {
            D2D1_INTERPOLATION_MODE_LINEAR
        },
    };
    unsafe { dc.CreateBitmapBrush(bmp, Some(&prop), None) }
}

/// Размытая копия картинки: для стекла и для инструмента «размыть».
pub fn blurred(g: &Gfx, bmp: &ID2D1Bitmap1, w: u32, h: u32, sigma: f32) -> Result<ID2D1Bitmap1> {
    unsafe {
        let dc = g.context()?;
        let out = g.bitmap(&dc, w, h, D2D1_BITMAP_OPTIONS_TARGET, None)?;
        let fx = dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;
        fx.SetInput(0, bmp, true);
        fx.SetValue(
            D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
            D2D1_PROPERTY_TYPE_FLOAT,
            &sigma.to_ne_bytes(),
        )?;
        fx.SetValue(
            D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32,
            D2D1_PROPERTY_TYPE_ENUM,
            &D2D1_BORDER_MODE_HARD.0.to_ne_bytes(),
        )?;
        dc.SetTarget(&out);
        dc.BeginDraw();
        dc.DrawImage(
            &fx.GetOutput()?,
            None,
            None,
            D2D1_INTERPOLATION_MODE_LINEAR,
            D2D1_COMPOSITE_MODE_SOURCE_COPY,
        );
        dc.EndDraw(None, None)?;
        Ok(out)
    }
}

pub fn moved(x: f32, y: f32) -> Matrix3x2 {
    Matrix3x2 { m11: 1.0, m12: 0.0, m21: 0.0, m22: 1.0, m31: x, m32: y }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn pcw(v: &[u16]) -> PCWSTR {
    PCWSTR(v.as_ptr())
}
