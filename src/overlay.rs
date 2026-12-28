//! The controls on top of the picture in full screen. VLC's window covers everything the app draws
//! beneath it, so the finished controls are copied to a thin window above it, with a see-through
//! background. That window ignores the mouse: clicks reach the app's own controls beneath.
use eframe::glow::{self, HasContext};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::{POINT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The background of the controls, and how solid it is over the picture.
pub const BACKGROUND: [u8; 3] = [18, 18, 20];
pub const SOLID: u32 = 175;
/// The list has more to read.
pub const SOLID_LIST: u32 = 225;

struct Inner {
    solid: u32,
    window: isize,
    wanted: bool,
    /// Copying does not work on this computer. The controls then get a hole in VLC's window instead.
    failed: bool,
    /// How many times in a row something else than the controls was read. New controls take a frame to settle.
    misses: u32,
}

#[derive(Clone)]
pub struct Overlay(Arc<Mutex<Inner>>);

/// Turns pixels as OpenGL gives them into what Windows wants. The background becomes see-through,
/// and the more a pixel stands out from it the more solid it is. False if this is not the controls.
pub fn see_through(pixels: &mut [u8], solid: u32) -> bool {
    let near = |p: &[u8]| (0..3).all(|c| p[c].abs_diff(BACKGROUND[c]) <= 3);
    let background = pixels.chunks_exact(4).filter(|p| near(p)).count();
    for p in pixels.chunks_exact_mut(4) {
        let apart = (0..3).map(|c| p[c].abs_diff(BACKGROUND[c]) as u32).max().unwrap_or(0);
        let alpha = (solid + apart * 3).min(255);
        let [r, g, b] = [p[0], p[1], p[2]].map(|c| (c as u32 * alpha / 255) as u8);
        p.copy_from_slice(&[b, g, r, alpha as u8]);
    }
    background * 16 > pixels.len()
}

impl Overlay {
    pub fn new(owner: isize, solid: u32) -> Self {
        let class: Vec<u16> = "IPanaTV controls\0".encode_utf16().collect();
        let window = unsafe {
            let mut c: WNDCLASSW = std::mem::zeroed();
            c.lpfnWndProc = Some(DefWindowProcW);
            c.lpszClassName = class.as_ptr();
            RegisterClassW(&c);
            // Owned by the app's window: always above it, and never above other programs.
            CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, class.as_ptr(), std::ptr::null(), WS_POPUP,
                0, 0, 16, 16, owner as _, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null()) as isize
        };
        Self(Arc::new(Mutex::new(Inner { solid, window, wanted: false, failed: window == 0, misses: 0 })))
    }

    pub fn works(&self) -> bool {
        !self.0.lock().unwrap().failed
    }

    pub fn hide(&self) {
        let mut inner = self.0.lock().unwrap();
        if std::mem::take(&mut inner.wanted) {
            unsafe { ShowWindow(inner.window as _, SW_HIDE) };
        }
    }

    /// Copies what has been drawn at `rect` (in pixels: left, top, width, height) of the app's window.
    /// Call it when everything there has been drawn. `height` is that of the whole window.
    pub fn copy(&self, gl: &glow::Context, owner: isize, rect: [i32; 4], height: i32) {
        let mut inner = self.0.lock().unwrap();
        let [x, y, w, h] = rect;
        if !inner.wanted || inner.failed || w < 1 || h < 1 {
            return;
        }
        let mut pixels = vec![0u8; w as usize * h as usize * 4];
        unsafe {
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
            gl.read_pixels(x, height - y - h, w, h, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut pixels)));
        }
        if !see_through(&mut pixels, inner.solid) {
            inner.misses += 1;
            inner.failed = inner.misses >= 10;
            return;
        }
        inner.misses = 0;
        inner.failed = !unsafe { show(inner.window, owner, rect, &pixels) };
        if inner.failed {
            unsafe { ShowWindow(inner.window as _, SW_HIDE) };
        }
    }

    /// Allows copying. True if the last copy did not succeed, so that another frame is needed.
    pub fn want(&self) -> bool {
        let mut inner = self.0.lock().unwrap();
        !std::mem::replace(&mut inner.wanted, true) || inner.misses > 0
    }
}

unsafe fn show(window: isize, owner: isize, [x, y, w, h]: [i32; 4], pixels: &[u8]) -> bool {
    unsafe {
        let mut at = POINT { x, y };
        ClientToScreen(owner as _, &mut at);
        let screen = GetDC(std::ptr::null_mut());
        let memory = CreateCompatibleDC(screen);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        // From the bottom up, as OpenGL does it.
        (info.bmiHeader.biWidth, info.bmiHeader.biHeight) = (w, h);
        (info.bmiHeader.biPlanes, info.bmiHeader.biBitCount, info.bmiHeader.biCompression) = (1, 32, BI_RGB);
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(memory, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        let mut done = false;
        if !bitmap.is_null() && !bits.is_null() {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());
            let old = SelectObject(memory, bitmap as _);
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            let (size, from) = (SIZE { cx: w, cy: h }, POINT { x: 0, y: 0 });
            done = UpdateLayeredWindow(window as _, screen, &at, &size, memory, &from, 0, &blend, ULW_ALPHA) != 0;
            SelectObject(memory, old);
        }
        DeleteObject(bitmap as _);
        DeleteDC(memory);
        ReleaseDC(std::ptr::null_mut(), screen);
        if done {
            ShowWindow(window as _, SW_SHOWNOACTIVATE);
        }
        done
    }
}
