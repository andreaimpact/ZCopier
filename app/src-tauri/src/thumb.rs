//! Custom taskbar thumbnail: while something is copying, hovering Zcopier's
//! taskbar button shows a mini speed chart instead of a shrunken window.
//!
//! Uses DWM "iconic" thumbnails: we flag the window, Windows sends
//! WM_DWMSENDICONICTHUMBNAIL with the size it wants, and we answer with a
//! bitmap through DwmSetIconicThumbnail. When nothing is active the flags are
//! cleared and Windows goes back to its normal live thumbnail.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmInvalidateIconicBitmaps, DwmSetIconicThumbnail, DwmSetWindowAttribute, DWMWA_FORCE_ICONIC_REPRESENTATION,
    DWMWA_HAS_ICONIC_BITMAP,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW, SelectObject, SetBkMode, SetTextColor,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_TOP,
    HBITMAP, HGDIOBJ, TRANSPARENT,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};

use crate::chart::{render, text_band, ChartData};

const WM_DWMSENDICONICTHUMBNAIL: u32 = 0x0323;

static HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static DATA: Mutex<Option<ChartData>> = Mutex::new(None);

fn hwnd() -> Option<HWND> {
    let raw = HWND_RAW.load(Ordering::SeqCst);
    (raw != 0).then_some(HWND(raw as *mut _))
}

/// Hooks the window. Must run on the thread that owns it (the main thread).
pub fn install(raw_hwnd: isize) {
    HWND_RAW.store(raw_hwnd, Ordering::SeqCst);
    let h = HWND(raw_hwnd as *mut _);
    unsafe {
        let _ = SetWindowSubclass(h, Some(subclass_proc), 0x2c0b, 0);
    }
}

fn set_iconic(on: bool) {
    let Some(h) = hwnd() else { return };
    let v = BOOL::from(on);
    unsafe {
        let p = &v as *const BOOL as *const _;
        let n = std::mem::size_of::<BOOL>() as u32;
        let _ = DwmSetWindowAttribute(h, DWMWA_FORCE_ICONIC_REPRESENTATION, p, n);
        let _ = DwmSetWindowAttribute(h, DWMWA_HAS_ICONIC_BITMAP, p, n);
    }
}

/// Publishes new chart data (or `None` when idle). Call on the main thread.
pub fn update(data: Option<ChartData>) {
    let active = data.is_some();
    if let Ok(mut d) = DATA.lock() {
        *d = data;
    }
    if active != ACTIVE.swap(active, Ordering::SeqCst) {
        set_iconic(active);
    }
    if active {
        if let Some(h) = hwnd() {
            unsafe {
                let _ = DwmInvalidateIconicBitmaps(h);
            }
        }
    }
}

unsafe extern "system" fn subclass_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
    if msg == WM_DWMSENDICONICTHUMBNAIL && ACTIVE.load(Ordering::SeqCst) {
        let max_w = ((lparam.0 as u32 >> 16) & 0xffff) as i32;
        let max_h = (lparam.0 as u32 & 0xffff) as i32;
        // Keep a 16:10 shape inside the size Windows allows.
        let w = max_w.min(max_h * 16 / 10).max(16);
        let h = max_h.min(w * 10 / 16).max(10);
        if let Some(bmp) = make_bitmap(w, h) {
            let _ = DwmSetIconicThumbnail(hwnd, bmp, 0);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
        }
        return LRESULT(0);
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn make_bitmap(w: i32, h: i32) -> Option<HBITMAP> {
    let data = DATA.lock().ok()?.clone()?;
    let pixels = render(w as usize, h as usize, &data);
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            return None;
        }
        let buf = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
        buf.copy_from_slice(&pixels);

        // Text with GDI in the band above the chart.
        let dc = CreateCompatibleDC(None);
        let old = SelectObject(dc, HGDIOBJ(bmp.0));
        SetBkMode(dc, TRANSPARENT);
        let band = text_band(h as usize) as i32;
        let pad = (w / 28).max(4);
        let big = (band * 44 / 100).max(10);
        let small = (band * 34 / 100).max(9);
        let face = wide("Segoe UI\0");
        let f1 = CreateFontW(-big, 0, 0, 0, 600, 0, 0, 0, 0, 0, 0, 5, 0, PCWSTR(face.as_ptr()));
        let f2 = CreateFontW(-small, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 5, 0, PCWSTR(face.as_ptr()));
        let fmt = DT_LEFT | DT_TOP | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX;

        let prev_font = SelectObject(dc, HGDIOBJ(f1.0));
        SetTextColor(dc, COLORREF(0x00e9ebe6)); // COLORREF is 0x00BBGGRR
        let mut r = RECT { left: pad, top: pad / 2, right: w - pad, bottom: band };
        let mut t = wide(&data.title);
        DrawTextW(dc, &mut t, &mut r, fmt);

        SelectObject(dc, HGDIOBJ(f2.0));
        SetTextColor(dc, if data.paused { COLORREF(0x005ab3f0) } else { COLORREF(0x00a1a59a) });
        let mut r = RECT { left: pad, top: pad / 2 + big + 2, right: w - pad, bottom: band };
        let mut t = wide(&data.subtitle);
        DrawTextW(dc, &mut t, &mut r, fmt);

        SelectObject(dc, prev_font);
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(f1.0));
        let _ = DeleteObject(HGDIOBJ(f2.0));
        let _ = DeleteDC(dc);

        // GDI leaves alpha at 0 where it drew; the thumbnail is fully opaque.
        for p in buf.iter_mut() {
            *p |= 0xff00_0000;
        }
        Some(bmp)
    }
}
