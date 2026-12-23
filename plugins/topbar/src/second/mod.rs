//! topbar: a bar on every other monitor (#124), like Windows 11's: Start, the same pins and windows, the clock, and the
//! tray icons chosen for that monitor (#305). The system group stays on the main bar.
//! shortcut: always horizontal (a side bar or the dock is a plain strip here), no tooltips
//! or previews; a button with several windows steps through them. A right click opens the same menus as on the primary
//! bar (app menu, the bar menu, Start, the clock), over this bar at the click.
use super::*;
use super::workarea::{bar_rect, work};
use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, HMONITOR, MONITORINFOEXW, MonitorFromPoint};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext};

thread_local! {
    pub(super) static FRAMES: RefCell<HashMap<HWND, Cell<FrameBuf>>> = RefCell::new(HashMap::new());
    pub(super) static BARS: RefCell<Vec<(HWND, [i32; 4])>> = const { RefCell::new(Vec::new()) }; // window and its monitor (l, t, r, b)
    // the scale the rest of the bar (and the shared icon caches) run at, noted while a bar is drawn at its own monitor's scale
    static BASE: Cell<f32> = const { Cell::new(1.0) };
    static DEPTH: Cell<u32> = const { Cell::new(0) };
    pub(super) static HOT: Cell<(HWND, i32)> = const { Cell::new((null_mut(), NONE)) };
    static HIDDEN: RefCell<(u64, String)> = const { RefCell::new((0, String::new())) }; // (read at, the displays without a bar)
    pub(super) static APPLIED: RefCell<Option<String>> = const { RefCell::new(None) }; // the list the bars and taskbars follow now
}

/// The displays without a taskbar (rust-settings' Display page writes the list), read at most once a second.
pub(super) fn hidden() -> String {
    let now = unsafe { now_ms() };
    HIDDEN.with_borrow_mut(|(at, list)| {
        if now.saturating_sub(*at) > 1000 {
            (*at, *list) = (now, winrust_common::bar_displays::list());
        }
        list.clone()
    })
}

/// No taskbar on this display (`dev` is its GDI name, \\.\DISPLAY2). The main display is never asked.
pub(super) fn hidden_display(list: &str, dev: &[u16]) -> bool {
    !list.is_empty() && winrust_common::bar_displays::monitor_key(dev).is_some_and(|k| winrust_common::bar_displays::listed(list, &k))
}

/// Explorer's taskbar `t` sits on the monitor that hosts the main bar: our bar replaces it there.
pub(crate) unsafe fn on_bar_monitor(t: HWND) -> bool {
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(MonitorFromWindow(t, MONITOR_DEFAULTTONEAREST), &mut mi) != 0
        && [mi.rcMonitor.left, mi.rcMonitor.top, mi.rcMonitor.right, mi.rcMonitor.bottom] == crate::barmon::rect()
}

/// Explorer's taskbar `t` of another monitor sits on a display without a taskbar.
pub(crate) unsafe fn hidden_at(t: HWND) -> bool {
    let list = hidden();
    if list.is_empty() {
        return false;
    }
    let mut mi: MONITORINFOEXW = zeroed();
    mi.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    GetMonitorInfoW(MonitorFromWindow(t, MONITOR_DEFAULTTONEAREST), &mut mi as *mut _ as *mut MONITORINFO) != 0
        && mi.monitorInfo.dwFlags & 1 == 0 // not the primary monitor
        && !on_bar_monitor(t)
        && hidden_display(&list, &mi.szDevice)
}

/// A display was taken off or put back on the list: the bars follow, and Explorer's taskbar comes back on a display that is
/// back on the list while the bar keeps to the primary monitor. Once a second, from the bar's timer.
pub(crate) unsafe fn follow_hidden() {
    let list = hidden();
    if APPLIED.with_borrow(|a| a.as_ref() == Some(&list)) {
        return;
    }
    sync();
    let hide = ours_to_hide();
    for t in tray().into_iter().skip(1).filter(|t| !t.is_null() && !hide.contains(t) && !on_bar_monitor(*t)) {
        ShowWindow(t, SW_SHOWNA);
    }
    hide_taskbar_if_shown();
    refresh_windows(); // the buttons follow at once: that display's windows move to the primary bar or back to their own
}

/// The monitor of `id` (`mon_id`) has a bar of its own. False for one without a taskbar: its windows go on the main bar.
pub(crate) fn has_bar(id: isize) -> bool {
    let key = |m: [i32; 4]| {
        let raw = ((m[0] as i64) << 32 | (m[1] as i64 & 0xffff_ffff)) as isize;
        if raw == 0 { isize::MIN + 1 } else { raw } // as mon_id: 0 is the main bar's mark
    };
    bars().iter().any(|(_, m)| key(*m) == id)
}

fn off_marker() -> PathBuf {
    appdata_file("topbar-primary-only.txt")
}

pub(crate) fn enabled() -> bool {
    !off_marker().exists()
}

pub(crate) fn set_enabled(on: bool) {
    let _ = if on { std::fs::remove_file(off_marker()) } else { std::fs::write(off_marker(), "1") };
    if !on {
        for &t in unsafe { tray() }.iter().skip(1).filter(|&&t| !unsafe { hidden_at(t) || on_bar_monitor(t) }) {
            unsafe { ShowWindow(t, SW_SHOWNA) }; // our bars go: explorer's own come back on those monitors (not on a display without a taskbar, nor under the main bar)
        }
    }
}

pub(super) fn bars() -> Vec<(HWND, [i32; 4])> {
    BARS.with_borrow(|b| b.clone())
}

/// Whether `w` is the bar window of one of the other monitors.
pub(super) fn is_bar(w: HWND) -> bool {
    BARS.with_borrow(|b| b.iter().any(|&(h, _)| h == w))
}

pub(super) fn rect([left, top, right, bottom]: [i32; 4]) -> RECT {
    RECT { left, top, right, bottom }
}

pub(super) const PER_MONITOR_V2: isize = -4; // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2

/// Runs `f` as the bar window `hwnd` of one monitor: per-monitor aware, so a pixel is a real pixel and `sc` scales by that
/// monitor's own DPI. The window used to be drawn at the primary monitor's scale and stretched by Windows, which made a
/// portrait monitor at 175 % soft and its icons and spacing differ from the main bar; drawn natively it is as sharp as that.
pub(super) unsafe fn at_monitor<R>(hwnd: HWND, f: impl FnOnce() -> R) -> R {
    let ctx = SetThreadDpiAwarenessContext(PER_MONITOR_V2 as _);
    let dpi = GetDpiForWindow(hwnd);
    let scale = SCALE.replace(if dpi == 0 { SCALE.get() } else { dpi as f32 / 96.0 });
    if DEPTH.replace(DEPTH.get() + 1) == 0 {
        BASE.set(scale);
    }
    let out = f();
    DEPTH.set(DEPTH.get() - 1);
    SCALE.set(scale);
    SetThreadDpiAwarenessContext(ctx);
    out
}

/// The icon of a button at this monitor's own pixel size: pins by their shortcut, running apps the way the main bar finds
/// theirs. The shared one when the scale is the main bar's anyway or the shell has nothing as good at this size.
pub(super) unsafe fn crisp_icon(b: &Btn) -> AppIcon {
    if (SCALE.get() - BASE.get()).abs() < 0.01 {
        return b.icon.clone();
    }
    let pin = b.pin.and_then(|p| PINS.with_borrow(|pins| pins.get(p).map(|p| (p.lnk.clone(), p.target.clone(), p.file_manager))));
    let own = pin.map_or_else(AppIcon::default, |(lnk, target, file_manager)| pin_icon(&lnk, &target, file_manager));
    let own = match b.wins.first() {
        Some(&w) if own.is_null() => win_meta(w).1,
        _ => own,
    };
    if icon_handle::crisper(own.kind(), b.icon.kind()) { own } else { b.icon.clone() }
}

mod draw;
mod layout;
mod monitors;
mod wnd;
#[cfg(test)]
mod second_tests;

pub use monitors::others;
pub(crate) use layout::{button_at_cursor, tray_icon_rects};
pub(crate) use monitors::{drifted, invalidate, release, repair_work_areas, reserved_work_area, restore_work_areas, sync, update};
