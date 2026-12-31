//! The screen's rate while a video fills it. Windows puts the user's own back by itself if the app ends
//! in any way.
use crate::App;
use ipanatv_core::rates;
use windows_sys::Win32::Graphics::Gdi::*;

/// What the screen was changed to.
#[derive(Default)]
pub struct Screen {
    /// By its name.
    changed: Option<[u16; 32]>,
    /// The rate that was looked at last, so that it is asked for once.
    asked: f32,
}

/// Windows tells whole numbers: 23 is 23.976, and 59 is 59.94.
fn exact(hertz: u32) -> f32 {
    match hertz {
        23 | 29 | 47 | 59 | 119 => (hertz + 1) as f32 * 1000.0 / 1001.0,
        n => n as f32,
    }
}

fn mode(name: &[u16; 32], which: u32) -> Option<DEVMODEW> {
    let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    (unsafe { EnumDisplaySettingsW(name.as_ptr(), which, &mut m) } != 0).then_some(m)
}

/// Changes the screen that this window is on, if that suits the video better.
fn change(window: isize, video: f32) -> Option<[u16; 32]> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(MonitorFromWindow(window as _, MONITOR_DEFAULTTONEAREST), &mut info as *mut _ as _) } == 0 {
        return None;
    }
    let name = info.szDevice;
    let now = mode(&name, ENUM_CURRENT_SETTINGS)?;
    let of = |m: &DEVMODEW| (m.dmPelsWidth, m.dmPelsHeight, m.dmBitsPerPel, unsafe { m.Anonymous2.dmDisplayFlags });
    let all: Vec<DEVMODEW> = (0..).map_while(|n| mode(&name, n)).filter(|m| of(m) == of(&now)).collect();
    let rates: Vec<f32> = all.iter().map(|m| exact(m.dmDisplayFrequency)).collect();
    let mut to = now;
    to.dmDisplayFrequency = all[rates::best(video, exact(now.dmDisplayFrequency), &rates)?].dmDisplayFrequency;
    to.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL | DM_DISPLAYFREQUENCY;
    (unsafe { ChangeDisplaySettingsExW(name.as_ptr(), &to, std::ptr::null_mut(), CDS_FULLSCREEN, std::ptr::null()) } == DISP_CHANGE_SUCCESSFUL).then_some(name)
}

impl App {
    /// Call it once per frame, with how many pictures a second the video has if it is known.
    pub(crate) fn match_screen(&mut self, video: f32) {
        if !self.fullscreen() || self.is_mini() || !self.settings.match_rate {
            self.screen.asked = 0.0;
            if let Some(name) = self.screen.changed.take() {
                unsafe { ChangeDisplaySettingsExW(name.as_ptr(), std::ptr::null(), std::ptr::null_mut(), 0, std::ptr::null()) };
            }
        } else if video > 0.0 && self.screen.asked != video {
            self.screen.asked = video;
            if let Some(name) = change(self.window, video) {
                self.screen.changed = Some(name);
            }
        }
    }
}
