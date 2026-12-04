//! Small icons for the menu entries, drawn in code so the DLL needs no
//! resources: each icon is a few polygons on a 16x16 grid, rasterized with
//! 4x4 supersampling at the size Windows uses for small icons (16 px at 100%,
//! 24 px at 150%...) into a 32-bit premultiplied-alpha bitmap, which menus
//! show next to the text (MENUITEMINFOW.hbmpItem).

use std::ffi::c_void;
use std::sync::Mutex;

use windows::Win32::Graphics::Gdi::{CreateDIBSection, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SetMenuItemInfoW, HMENU, MENUITEMINFOW, MIIM_BITMAP, SM_CXSMICON,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// Zcopier's badge, on the submenus.
    Badge,
    Copy,
    Move,
    /// Queue positions: now, end of the queue, top of the queue.
    Now,
    End,
    Top,
    Gear,
}

const GREEN: u32 = 0x2f_a3_7f;
const TEAL: u32 = 0x16_6e_62;
const AMBER: u32 = 0xe8_a3_17;
const GREY: u32 = 0x7a_85_82;
const WHITE: u32 = 0xff_ff_ff;

/// A filled polygon (non-zero rule); `None` erases what is below.
struct Shape {
    color: Option<u32>,
    pts: Vec<(f32, f32)>,
}

fn fill(color: u32, pts: &[(f32, f32)]) -> Shape {
    Shape { color: Some(color), pts: pts.to_vec() }
}

fn erase(pts: &[(f32, f32)]) -> Shape {
    Shape { color: None, pts: pts.to_vec() }
}

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<(f32, f32)> {
    vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

/// Rectangle outline as four bars.
fn frame(color: u32, x0: f32, y0: f32, x1: f32, y1: f32, t: f32) -> Vec<Shape> {
    vec![
        fill(color, &rect(x0, y0, x1, y0 + t)),
        fill(color, &rect(x0, y1 - t, x1, y1)),
        fill(color, &rect(x0, y0, x0 + t, y1)),
        fill(color, &rect(x1 - t, y0, x1, y1)),
    ]
}

fn circle(cx: f32, cy: f32, r: f32) -> Vec<(f32, f32)> {
    (0..32).map(|i| {
        let a = i as f32 / 32.0 * std::f32::consts::TAU;
        (cx + r * a.cos(), cy + r * a.sin())
    }).collect()
}

fn rounded(x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> Vec<(f32, f32)> {
    let mut pts = Vec::new();
    let corners = [(x1 - r, y0 + r, -90.0f32), (x1 - r, y1 - r, 0.0), (x0 + r, y1 - r, 90.0), (x0 + r, y0 + r, 180.0)];
    for (cx, cy, start) in corners {
        for k in 0..=6 {
            let a = (start + k as f32 * 15.0).to_radians();
            pts.push((cx + r * a.cos(), cy + r * a.sin()));
        }
    }
    pts
}

/// A thick "V" pointing down, its top edge at `y`.
fn chevron_down(y: f32) -> Vec<(f32, f32)> {
    vec![(2.0, y), (4.6, y), (8.0, y + 3.4), (11.4, y), (14.0, y), (8.0, y + 6.0)]
}

fn shapes(icon: Icon) -> Vec<Shape> {
    match icon {
        Icon::Badge => vec![
            fill(TEAL, &rounded(1.0, 1.0, 15.0, 15.0, 3.5)),
            fill(WHITE, &[(4.5, 4.0), (11.5, 4.0), (11.5, 5.8), (6.9, 10.2), (11.5, 10.2), (11.5, 12.0), (4.5, 12.0), (4.5, 10.2), (9.1, 5.8), (4.5, 5.8)]),
        ],
        Icon::Copy => {
            let mut v = frame(GREEN, 5.0, 1.0, 15.0, 11.0, 1.7);
            v.push(erase(&rect(0.5, 4.5, 11.5, 15.5)));
            v.extend(frame(GREEN, 1.0, 5.0, 11.0, 15.0, 1.7));
            v
        }
        Icon::Move => vec![fill(GREEN, &[(1.0, 6.4), (8.6, 6.4), (8.6, 2.6), (15.0, 8.0), (8.6, 13.4), (8.6, 9.6), (1.0, 9.6)])],
        Icon::Now => vec![fill(AMBER, &[(9.6, 0.8), (2.8, 9.2), (7.3, 9.2), (5.8, 15.2), (13.2, 6.2), (8.6, 6.2), (10.6, 0.8)])],
        Icon::End => vec![fill(GREEN, &chevron_down(2.0)), fill(GREEN, &chevron_down(8.0))],
        Icon::Top => {
            let flip = |v: Vec<(f32, f32)>| v.into_iter().map(|(x, y)| (x, 16.0 - y)).collect::<Vec<_>>();
            vec![fill(GREEN, &flip(chevron_down(2.0))), fill(GREEN, &flip(chevron_down(8.0)))]
        }
        Icon::Gear => {
            let teeth = 8;
            let mut pts = Vec::new();
            for i in 0..teeth * 4 {
                let a = (i as f32 / (teeth * 4) as f32) * std::f32::consts::TAU;
                let r = if (i % 4) < 2 { 7.3 } else { 5.4 };
                pts.push((8.0 + r * a.cos(), 8.0 + r * a.sin()));
            }
            vec![fill(GREY, &pts), erase(&circle(8.0, 8.0, 2.4))]
        }
    }
}

fn inside(pts: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut winding = 0i32;
    let n = pts.len();
    for i in 0..n {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % n];
        if y0 <= y {
            if y1 > y && (x1 - x0) * (y - y0) - (x - x0) * (y1 - y0) > 0.0 {
                winding += 1;
            }
        } else if y1 <= y && (x1 - x0) * (y - y0) - (x - x0) * (y1 - y0) < 0.0 {
            winding -= 1;
        }
    }
    winding != 0
}

/// Premultiplied BGRA pixels, top row first.
pub fn rasterize(icon: Icon, size: u32) -> Vec<u32> {
    const SS: u32 = 4;
    let s = size as f32 / 16.0;
    let mut out = vec![0u32; (size * size) as usize];
    // Straight-alpha accumulation per pixel: (r, g, b, a) in 0..1.
    let mut px = vec![[0f32; 4]; (size * size) as usize];
    for shape in shapes(icon) {
        let pts: Vec<(f32, f32)> = shape.pts.iter().map(|&(x, y)| (x * s, y * s)).collect();
        let (minx, maxx) = pts.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
        let (miny, maxy) = pts.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
        let x0 = minx.floor().max(0.0) as u32;
        let x1 = (maxx.ceil() as u32).min(size);
        let y0 = miny.floor().max(0.0) as u32;
        let y1 = (maxy.ceil() as u32).min(size);
        for y in y0..y1 {
            for x in x0..x1 {
                let mut hits = 0;
                for sy in 0..SS {
                    for sx in 0..SS {
                        let fx = x as f32 + (sx as f32 + 0.5) / SS as f32;
                        let fy = y as f32 + (sy as f32 + 0.5) / SS as f32;
                        if inside(&pts, fx, fy) {
                            hits += 1;
                        }
                    }
                }
                if hits == 0 {
                    continue;
                }
                let cov = hits as f32 / (SS * SS) as f32;
                let p = &mut px[(y * size + x) as usize];
                match shape.color {
                    None => p[3] *= 1.0 - cov,
                    Some(c) => {
                        let rgb = [((c >> 16) & 0xff) as f32 / 255.0, ((c >> 8) & 0xff) as f32 / 255.0, (c & 0xff) as f32 / 255.0];
                        let a = cov + p[3] * (1.0 - cov);
                        for k in 0..3 {
                            p[k] = if a > 0.0 { (rgb[k] * cov + p[k] * p[3] * (1.0 - cov)) / a } else { 0.0 };
                        }
                        p[3] = a;
                    }
                }
            }
        }
    }
    for (o, p) in out.iter_mut().zip(px.iter()) {
        let a = p[3].clamp(0.0, 1.0);
        let ch = |v: f32| ((v * a).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        *o = ((a * 255.0 + 0.5) as u32) << 24 | ch(p[0]) << 16 | ch(p[1]) << 8 | ch(p[2]);
    }
    out
}

/// Bitmaps made so far, by icon and size. They live as long as the DLL:
/// a handful of tiny bitmaps, reused by every menu.
static CACHE: Mutex<Vec<(Icon, u32, isize)>> = Mutex::new(Vec::new());

fn bitmap(icon: Icon) -> Option<HBITMAP> {
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as u32;
    let mut cache = CACHE.lock().ok()?;
    if let Some(&(_, _, h)) = cache.iter().find(|(i, s, _)| *i == icon && *s == size) {
        return Some(HBITMAP(h as *mut c_void));
    }
    let pixels = rasterize(icon, size);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32), // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let hbmp = unsafe { CreateDIBSection(HDC::default(), &info, DIB_RGB_COLORS, &mut bits, HANDLE::default(), 0) }.ok()?;
    if bits.is_null() {
        return None;
    }
    unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u32, pixels.len()) };
    cache.push((icon, size, hbmp.0 as isize));
    Some(hbmp)
}

/// Puts `icon` next to a menu item, by position or by command id.
/// A missing icon is not an error: the item just shows without it.
pub unsafe fn set(menu: HMENU, item: u32, by_position: bool, icon: Icon) {
    let Some(hbmp) = bitmap(icon) else { return };
    let info = MENUITEMINFOW { cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_BITMAP, hbmpItem: hbmp, ..Default::default() };
    let _ = SetMenuItemInfoW(menu, item, by_position, &info);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_have_ink_and_transparent_corners() {
        for icon in [Icon::Badge, Icon::Copy, Icon::Move, Icon::Now, Icon::End, Icon::Top, Icon::Gear] {
            for size in [16, 20, 24, 32] {
                let px = rasterize(icon, size);
                let opaque = px.iter().filter(|p| (*p >> 24) > 200).count();
                assert!(opaque > (size * size / 10) as usize, "{icon:?} {size}: {opaque}");
                // Premultiplied: no channel above alpha.
                assert!(px.iter().all(|p| { let a = p >> 24; (p >> 16 & 0xff) <= a && (p >> 8 & 0xff) <= a && (p & 0xff) <= a }));
            }
            assert_eq!(rasterize(icon, 16)[0] >> 24, 0, "{icon:?} corner");
        }
        // The gear has a hole in the middle.
        assert_eq!(rasterize(Icon::Gear, 32)[16 * 32 + 16] >> 24, 0);
    }
}
