//! Готовый снимок: чтение с видеокарты, буфер обмена, PNG-файл.
use crate::gfx::{Gfx, pcw, wide};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{Result, w};

pub struct Image {
    pub w: u32,
    pub h: u32,
    /// BGRA, строки сверху вниз.
    px: Vec<u8>,
    /// Та же картинка на видеокарте, для миниатюры в уведомлении.
    pub bmp: ID2D1Bitmap1,
}

impl Image {
    pub fn read(g: &Gfx, dc: &ID2D1DeviceContext, bmp: ID2D1Bitmap1, w: u32, h: u32) -> Result<Self> {
        unsafe {
            let cpu = g.bitmap(dc, w, h, D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW, None)?;
            cpu.CopyFromBitmap(None, &bmp, None)?;
            let map = cpu.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut px = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h as usize {
                let row = map.bits.add(y * map.pitch as usize);
                px.extend_from_slice(std::slice::from_raw_parts(row, w as usize * 4));
            }
            cpu.Unmap()?;
            Ok(Image { w, h, px, bmp })
        }
    }

    fn png(&self) -> std::result::Result<Vec<u8>, png::EncodingError> {
        let rgb: Vec<u8> = self.px.as_chunks::<4>().0.iter().flat_map(|c| [c[2], c[1], c[0]]).collect();
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, self.w, self.h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut w = enc.write_header()?;
        w.write_image_data(&rgb)?;
        w.finish()?;
        Ok(out)
    }

    pub fn copy(&self, owner: HWND) -> std::result::Result<(), String> {
        let head = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: self.w as i32,
            biHeight: self.h as i32,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: self.w * self.h * 4,
            ..Default::default()
        };
        let mut dib = Vec::with_capacity(self.px.len() + head.biSize as usize);
        dib.extend_from_slice(unsafe {
            std::slice::from_raw_parts(&head as *const _ as *const u8, size_of_val(&head))
        });
        // В DIB строки идут снизу вверх.
        self.px.chunks_exact(self.w as usize * 4).rev().for_each(|r| dib.extend_from_slice(r));
        let png = self.png().map_err(|e| e.to_string())?;
        let png_id = unsafe { RegisterClipboardFormatW(w!("PNG")) };
        put(owner, &[(png_id, &png), (CF_DIB.0 as u32, &dib)]).map_err(|e| e.message())
    }

    pub fn save(&self) -> std::result::Result<PathBuf, String> {
        let dir = folder()?;
        let t = unsafe { GetLocalTime() };
        let name = format!(
            "fnshot_{}-{:02}-{:02}_{:02}-{:02}-{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        );
        let path = (1..)
            .map(|i| dir.join(if i == 1 { format!("{name}.png") } else { format!("{name}_{i}.png") }))
            .find(|p| !p.exists())
            .unwrap();
        fs::write(&path, self.png().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        Ok(path)
    }
}

pub fn copy_text(owner: HWND, s: &str) -> Result<()> {
    let bytes: Vec<u8> = wide(s).iter().flat_map(|c| c.to_le_bytes()).collect();
    put(owner, &[(CF_UNICODETEXT.0 as u32, &bytes)])
}

fn put(owner: HWND, items: &[(u32, &[u8])]) -> Result<()> {
    unsafe {
        // Буфер бывает занят другой программой, ждём его до 200 мс.
        let mut tries = 0;
        while let Err(e) = OpenClipboard(Some(owner)) {
            tries += 1;
            if tries > 20 {
                return Err(e);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let done = (|| {
            EmptyClipboard()?;
            for (format, data) in items {
                let mem = GlobalAlloc(GMEM_MOVEABLE, data.len())?;
                let to = GlobalLock(mem) as *mut u8;
                if to.is_null() {
                    let _ = GlobalFree(Some(mem));
                    return Err(windows::core::Error::from_thread());
                }
                std::ptr::copy_nonoverlapping(data.as_ptr(), to, data.len());
                let _ = GlobalUnlock(mem);
                if let Err(e) = SetClipboardData(*format, Some(HANDLE(mem.0))) {
                    let _ = GlobalFree(Some(mem));
                    return Err(e);
                }
            }
            Ok(())
        })();
        let _ = CloseClipboard();
        done
    }
}

/// Папка «Изображения\Fnshot», создаётся при первом сохранении.
pub fn folder() -> std::result::Result<PathBuf, String> {
    let dir = unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None).map_err(|e| e.message())?;
        let s = p.to_string();
        CoTaskMemFree(Some(p.0 as _));
        PathBuf::from(s.map_err(|e| e.to_string())?).join("Fnshot")
    };
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

pub fn open_folder(select: Option<&Path>) {
    let args = match (select, folder()) {
        (Some(f), _) => format!("/select,\"{}\"", f.display()),
        (None, Ok(d)) => format!("\"{}\"", d.display()),
        _ => return,
    };
    unsafe { ShellExecuteW(None, w!("open"), w!("explorer.exe"), pcw(&wide(&args)), None, SW_SHOWNORMAL) };
}
