use crate::coords::ViewportState;
use crate::uia::UiElement;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::imageops::FilterType;
use image::{ImageEncoder, Rgba, RgbaImage};
use std::io::Cursor;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetWindowDC,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsWindow};

const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);

pub fn capture_rect_bgra(left: i32, top: i32, width: i32, height: i32) -> Result<RgbaImage, String> {
    if width <= 0 || height <= 0 {
        return Err(format!("Invalid capture dimensions: {width}x{height}"));
    }
    unsafe {
        let hdc_screen = GetDC(HWND::default());
        let hdc_mem = CreateCompatibleDC(hdc_screen);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbmp = CreateDIBSection(hdc_mem, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
            .map_err(|e| format!("CreateDIBSection failed: {e}"))?;
        let old = SelectObject(hdc_mem, hbmp);
        let ok = BitBlt(hdc_mem, 0, 0, width, height, hdc_screen, left, top, SRCCOPY);
        let mut rgba = vec![0u8; (width * height * 4) as usize];
        if ok.is_ok() && !bits_ptr.is_null() {
            let src = std::slice::from_raw_parts(bits_ptr as *const u8, rgba.len());
            for (dst_px, src_px) in rgba.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                dst_px[0] = src_px[2];
                dst_px[1] = src_px[1];
                dst_px[2] = src_px[0];
                dst_px[3] = 255;
            }
        }
        SelectObject(hdc_mem, old);
        let _ = DeleteObject(hbmp);
        let _ = DeleteDC(hdc_mem);
        ReleaseDC(HWND::default(), hdc_screen);

        ok.map_err(|e| format!("BitBlt failed: {e}"))?;
        RgbaImage::from_raw(width as u32, height as u32, rgba)
            .ok_or_else(|| "Failed to build RgbaImage".to_string())
    }
}

pub fn capture_window_bg(hwnd: isize) -> Result<(RgbaImage, (i32, i32, i32, i32)), String> {
    unsafe {
        let h = HWND(hwnd as _);
        if !IsWindow(h).as_bool() {
            return Err(format!("Invalid window handle: {hwnd}"));
        }
        if IsIconic(h).as_bool() {
            return Err(format!("Window {hwnd} is minimized; restore it first"));
        }
        let mut rect = RECT::default();
        GetWindowRect(h, &mut rect).map_err(|e| format!("GetWindowRect failed: {e}"))?;
        let w = rect.right - rect.left;
        let h_px = rect.bottom - rect.top;
        if w <= 0 || h_px <= 0 {
            return Err(format!("Window {hwnd} has zero size"));
        }

        let hdc_win = GetWindowDC(h);
        let hdc_mem = CreateCompatibleDC(hdc_win);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h_px,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbmp = CreateDIBSection(hdc_mem, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
            .map_err(|e| format!("CreateDIBSection failed: {e}"))?;
        let old = SelectObject(hdc_mem, hbmp);

        let mut ok = PrintWindow(h, hdc_mem, PW_RENDERFULLCONTENT).as_bool();
        if !ok {
            ok = PrintWindow(h, hdc_mem, PRINT_WINDOW_FLAGS(0)).as_bool();
        }
        let mut rgba = vec![0u8; (w * h_px * 4) as usize];
        if ok && !bits_ptr.is_null() {
            let src = std::slice::from_raw_parts(bits_ptr as *const u8, rgba.len());
            for (dst_px, src_px) in rgba.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                dst_px[0] = src_px[2];
                dst_px[1] = src_px[1];
                dst_px[2] = src_px[0];
                dst_px[3] = 255;
            }
        }
        SelectObject(hdc_mem, old);
        let _ = DeleteObject(hbmp);
        let _ = DeleteDC(hdc_mem);
        ReleaseDC(h, hdc_win);

        if !ok {
            return Err(format!("PrintWindow failed for hwnd={hwnd}"));
        }
        let img = RgbaImage::from_raw(w as u32, h_px as u32, rgba)
            .ok_or_else(|| "Failed to build RgbaImage".to_string())?;
        Ok((img, (rect.left, rect.top, w, h_px)))
    }
}

pub fn downscale_if_needed(img: RgbaImage, max_dim: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    if max_dim == 0 || w.max(h) <= max_dim {
        return img;
    }
    let scale = max_dim as f64 / w.max(h) as f64;
    let nw = ((w as f64 * scale).round() as u32).max(1);
    let nh = ((h as f64 * scale).round() as u32).max(1);
    image::imageops::resize(&img, nw, nh, FilterType::Lanczos3)
}

pub fn compute_dhash(img: &RgbaImage) -> u64 {
    let small = image::imageops::resize(img, 9, 8, FilterType::Triangle);
    let mut hash: u64 = 0;
    let mut bit = 0u32;
    for y in 0..8 {
        for x in 0..8 {
            let p1 = small.get_pixel(x, y).0;
            let p2 = small.get_pixel(x + 1, y).0;
            let g1 = (p1[0] as u32 * 299 + p1[1] as u32 * 587 + p1[2] as u32 * 114) / 1000;
            let g2 = (p2[0] as u32 * 299 + p2[1] as u32 * 587 + p2[2] as u32 * 114) / 1000;
            if g1 > g2 {
                hash |= 1u64 << bit;
            }
            bit += 1;
        }
    }
    hash
}

pub fn hamming_distance(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        _ => [0; 7],
    }
}

fn draw_rect_outline(img: &mut RgbaImage, x: i32, y: i32, w: i32, h: i32, color: Rgba<u8>) {
    let (iw, ih) = img.dimensions();
    let x0 = x.max(0) as u32;
    let y0 = y.max(0) as u32;
    let x1 = (x + w).min(iw as i32 - 1).max(0) as u32;
    let y1 = (y + h).min(ih as i32 - 1).max(0) as u32;
    for px in x0..=x1 {
        img.put_pixel(px, y0, color);
        img.put_pixel(px, y1, color);
    }
    for py in y0..=y1 {
        img.put_pixel(x0, py, color);
        img.put_pixel(x1, py, color);
    }
}

fn fill_rect(img: &mut RgbaImage, x: i32, y: i32, w: i32, h: i32, color: Rgba<u8>) {
    let (iw, ih) = img.dimensions();
    let x0 = x.max(0) as u32;
    let y0 = y.max(0) as u32;
    let x1 = (x + w).min(iw as i32).max(0) as u32;
    let y1 = (y + h).min(ih as i32).max(0) as u32;
    for py in y0..y1 {
        for px in x0..x1 {
            img.put_pixel(px, py, color);
        }
    }
}

pub fn draw_som_annotations(img: &mut RgbaImage, elements: &[UiElement], vp: &ViewportState) {
    let palette = [
        Rgba([255, 59, 92, 255]),
        Rgba([0, 194, 255, 255]),
        Rgba([34, 197, 94, 255]),
        Rgba([245, 158, 11, 255]),
        Rgba([168, 85, 247, 255]),
    ];
    let sx_scale = vp.image_width as f64 / vp.screen_width.max(1) as f64;
    let sy_scale = vp.image_height as f64 / vp.screen_height.max(1) as f64;

    for el in elements {
        let color = palette[el.id % palette.len()];
        let ix = ((el.left - vp.screen_left) as f64 * sx_scale).round() as i32;
        let iy = ((el.top - vp.screen_top) as f64 * sy_scale).round() as i32;
        let iw = (el.width as f64 * sx_scale).round() as i32;
        let ih = (el.height as f64 * sy_scale).round() as i32;
        if iw < 4 || ih < 4 {
            continue;
        }
        draw_rect_outline(img, ix, iy, iw, ih, color);

        let label = el.id.to_string();
        let pill_w = (label.len() as i32) * 6 + 6;
        let pill_h = 11;
        let px = ix.max(0);
        let py = (iy - pill_h).max(0);
        fill_rect(img, px, py, pill_w, pill_h, color);
        for (idx, ch) in label.chars().enumerate() {
            let g = glyph_5x7(ch);
            for (row, bits) in g.iter().enumerate() {
                for col in 0..5 {
                    if (bits >> (4 - col)) & 1 == 1 {
                        let gx = px + 3 + (idx as i32) * 6 + col;
                        let gy = py + 2 + row as i32;
                        if gx >= 0 && gy >= 0 && (gx as u32) < img.width() && (gy as u32) < img.height() {
                            img.put_pixel(gx as u32, gy as u32, Rgba([255, 255, 255, 255]));
                        }
                    }
                }
            }
        }
    }
}

pub fn draw_cursor_crosshair(img: &mut RgbaImage, cx: i32, cy: i32) {
    let (w, h) = img.dimensions();
    if cx < 0 || cy < 0 || cx >= w as i32 || cy >= h as i32 {
        return;
    }
    let red = Rgba([255, 64, 64, 255]);
    for d in -12i32..=12 {
        if d.abs() >= 3 {
            let px = (cx + d).clamp(0, w as i32 - 1) as u32;
            let py = (cy + d).clamp(0, h as i32 - 1) as u32;
            img.put_pixel(px, cy as u32, red);
            img.put_pixel(cx as u32, py, red);
        }
    }
}

pub fn encode_image(img: &RgbaImage, fmt: &str, quality: u8) -> Result<(Vec<u8>, &'static str), String> {
    let mut buf = Cursor::new(Vec::new());
    if fmt == "png" {
        PngEncoder::new(&mut buf)
            .write_image(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgba8)
            .map_err(|e| format!("PNG encode failed: {e}"))?;
        Ok((buf.into_inner(), "image/png"))
    } else {
        let rgb = image::DynamicImage::ImageRgba8(img.clone()).to_rgb8();
        JpegEncoder::new_with_quality(&mut buf, quality)
            .write_image(rgb.as_raw(), rgb.width(), rgb.height(), image::ExtendedColorType::Rgb8)
            .map_err(|e| format!("JPEG encode failed: {e}"))?;
        Ok((buf.into_inner(), "image/jpeg"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dhash_similarity_and_difference() {
        let mut img1 = RgbaImage::new(32, 32);
        for y in 0..32 {
            for x in 0..32 {
                let v = (x * 8) as u8;
                img1.put_pixel(x, y, Rgba([v, v, v, 255]));
            }
        }
        let mut img2 = RgbaImage::new(32, 32);
        for y in 0..32 {
            for x in 0..32 {
                let v = 255 - (x * 8) as u8;
                img2.put_pixel(x, y, Rgba([v, v, v, 255]));
            }
        }
        let h1 = compute_dhash(&img1);
        let h2 = compute_dhash(&img2);
        assert_eq!(hamming_distance(h1, h1), 0);
        assert!(hamming_distance(h1, h2) > 20);
    }
}
