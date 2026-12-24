//! Рисует иконку программы и вшивает её вместе с манифестом в exe.
use std::{env, fs, path::Path};

const INK: [f32; 3] = [18.0, 20.0, 26.0];
const LIME: [f32; 3] = [200.0, 255.0, 62.0];

/// Расстояние до скруглённого квадрата с центром в нуле.
fn rounded(x: f32, y: f32, half: f32, rad: f32) -> f32 {
    let (qx, qy) = (x.abs() - half + rad, y.abs() - half + rad);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad
}

fn sample(x: f32, y: f32) -> Option<[f32; 3]> {
    if rounded(x, y, 0.5, 0.125) > 0.0 {
        return None;
    }
    let ring = rounded(x, y, 0.335, 0.09) <= 0.0 && rounded(x, y, 0.235, 0.03) > 0.0;
    let corner = x.abs() > 0.125 && y.abs() > 0.125;
    let dot = x.hypot(y) < 0.09;
    Some(if (ring && corner) || dot { LIME } else { INK })
}

fn draw(size: u32) -> Vec<u8> {
    const SS: u32 = 8;
    let mut px = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for pxl in 0..size {
            let (mut c, mut hit) = ([0f32; 3], 0f32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let u = (pxl as f32 + (sx as f32 + 0.5) / SS as f32) / size as f32 - 0.5;
                    let v = (py as f32 + (sy as f32 + 0.5) / SS as f32) / size as f32 - 0.5;
                    if let Some(s) = sample(u, v) {
                        (0..3).for_each(|i| c[i] += s[i]);
                        hit += 1.0;
                    }
                }
            }
            let n = hit.max(1.0);
            px.extend([(c[0] / n) as u8, (c[1] / n) as u8, (c[2] / n) as u8]);
            px.push((hit / (SS * SS) as f32 * 255.0) as u8);
        }
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, size, size);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().unwrap();
    w.write_image_data(&px).unwrap();
    w.finish().unwrap();
    out
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let sizes = [16u32, 20, 24, 32, 48, 64, 256];
    let images: Vec<_> = sizes.iter().map(|s| draw(*s)).collect();

    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (size, img) in sizes.iter().zip(&images) {
        let b = if *size == 256 { 0 } else { *size as u8 };
        ico.extend([b, b, 0, 0, 1, 0, 32, 0]);
        ico.extend((img.len() as u32).to_le_bytes());
        ico.extend(offset.to_le_bytes());
        offset += img.len() as u32;
    }
    images.iter().for_each(|i| ico.extend(i));

    let path = Path::new(&env::var("OUT_DIR").unwrap()).join("fnshot.ico");
    fs::write(&path, ico).unwrap();

    winresource::WindowsResource::new()
        .set_icon(path.to_str().unwrap())
        .set("ProductName", "Fnshot")
        .set("FileDescription", "Fnshot")
        .set_manifest(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
    <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
  </application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
  </windowsSettings></application>
</assembly>"#,
        )
        .compile()
        .unwrap();
}
