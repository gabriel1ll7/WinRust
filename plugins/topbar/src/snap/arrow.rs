use super::*;

fn arr(r: RECT) -> [i32; 4] {
    [r.left, r.top, r.right, r.bottom]
}

/// The windows that have a button on the bars (the bar's own filter), front first; never the desktop.
unsafe fn app_windows() -> Vec<HWND> {
    let mut v: Vec<HWND> = Vec::new();
    EnumWindows(Some(collect), &mut v as *mut _ as LPARAM);
    v.retain(|&w| {
        let mut cls = [0u16; 32];
        let n = GetClassNameW(w, cls.as_mut_ptr(), cls.len() as i32) as usize;
        !matches!(String::from_utf16_lossy(&cls[..n]).as_str(), "Progman" | "WorkerW")
    });
    v
}

/// The work areas of all monitors and the one `w` is on.
unsafe fn work_areas_of(w: HWND) -> Option<([i32; 4], Vec<[i32; 4]>)> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> i32 {
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(m, &mut mi) != 0 {
            (*(lp as *mut Vec<[i32; 4]>)).push(arr(mi.rcWork));
        }
        1
    }
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mut mi) == 0 {
        return None;
    }
    let mut all: Vec<[i32; 4]> = Vec::new();
    EnumDisplayMonitors(null_mut(), null(), Some(each), &mut all as *mut _ as LPARAM);
    Some((arr(mi.rcWork), all))
}

/// Puts the visible frame of `w` at `target`. Twice: a move onto a monitor with another DPI makes the app resize itself
/// (WM_DPICHANGED) and changes its invisible border, the second pass corrects for both.
unsafe fn place_frame(w: HWND, target: [i32; 4]) {
    if IsZoomed(w) != 0 || IsIconic(w) != 0 {
        ShowWindow(w, SW_RESTORE);
    }
    for _ in 0..2 {
        let mut wr: RECT = zeroed();
        GetWindowRect(w, &mut wr);
        let [l, t, r, b] = crate::winkeys::with_border(target, arr(wr), arr(frame(w)));
        SetWindowPos(w, null_mut(), l, t, r - l, b - t, SWP_NOZORDER | SWP_NOACTIVATE);
        // let the app finish what the move started (its own resize for the new DPI) before the next pass measures it.
        SendMessageTimeoutW(w, WM_NULL, 0, 0, SMTO_ABORTIFHUNG, 200, null_mut());
    }
}

/// Keeps the rectangle a window had before the first Win+arrow snap or maximize, for the way back.
unsafe fn remember(w: HWND) {
    let mut r: RECT = zeroed();
    GetWindowRect(w, &mut r);
    BEFORE_SNAP.with_borrow_mut(|v| {
        v.retain(|&(x, _)| IsWindow(x) != 0 && x != w);
        v.push((w, r));
    });
}

/// Win+Left/Right/Up/Down (`key` 0..3), with Shift: Left/Right move the window to the next monitor.
/// Only the window in front, and only one that has a button on a bar.
pub(crate) unsafe fn win_arrow(key: usize, shift: bool) {
    // real pixels of every monitor: the bar runs system-DPI-aware, and in that mode a window on a monitor with another scale
    // (the side monitor at 175 %) is read and placed in scaled coordinates: it came out the wrong size
    let ctx = windows_sys::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(-4isize as _); // PER_MONITOR_AWARE_V2
    arrow(key, shift);
    windows_sys::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(ctx);
    snap_group::refresh();
    request_refresh(); // no window event tells of a move to the next monitor
}

unsafe fn arrow(key: usize, shift: bool) {
    use crate::winkeys::{Arrow, State, Step, neighbour, slot_rect, state_of};
    let Some(key) = [Arrow::Left, Arrow::Right, Arrow::Up, Arrow::Down].get(key).copied() else { return };
    let w = GetForegroundWindow();
    if w.is_null() || IsIconic(w) != 0 || !app_windows().contains(&w) {
        return;
    }
    let Some((work, all)) = work_areas_of(w) else { return };
    let style = GetWindowLongW(w, GWL_STYLE) as u32;
    let sizable = style & WS_THICKFRAME != 0;
    let dpi = windows_sys::Win32::UI::HiDpi::GetDpiForWindow(w).max(96) as i32;
    let state = state_of(IsZoomed(w) != 0, arr(frame(w)), work, 16 * dpi / 96);
    if shift {
        // Win+Shift+Left/Right: the same window on the next monitor, maximized stays maximized, a half stays that half
        let Some(next) = neighbour(work, &all, key).map(|i| all[i]) else { return };
        match state {
            State::Maximized => {
                ShowWindow(w, SW_RESTORE);
                place_frame(w, crate::winkeys::move_to(arr(frame(w)), work, next));
                ShowWindow(w, SW_MAXIMIZE);
            }
            State::Snapped(s) => place_frame(w, slot_rect(s, next)),
            State::Normal => place_frame(w, crate::winkeys::move_to(arr(frame(w)), work, next)),
        }
        return;
    }
    match crate::winkeys::step(state, key) {
        Step::Snap(s) if sizable => {
            if state == State::Maximized {
                ShowWindow(w, SW_RESTORE); // its normal rectangle is the way back, unless an earlier snap left one
                if BEFORE_SNAP.with_borrow(|v| !v.iter().any(|&(x, _)| x == w)) {
                    remember(w);
                }
            } else if state == State::Normal {
                remember(w); // a window moved by hand since an earlier snap: its place now is the way back
            }
            place_frame(w, slot_rect(s, work));
        }
        Step::SnapNext(s) if sizable => {
            if let Some(next) = neighbour(work, &all, key).map(|i| all[i]) {
                place_frame(w, slot_rect(s, next));
            }
        }
        Step::Maximize if style & WS_MAXIMIZEBOX != 0 => {
            if state == State::Normal {
                remember(w);
            }
            ShowWindow(w, SW_MAXIMIZE);
        }
        Step::Restore => {
            if state == State::Maximized {
                ShowWindow(w, SW_RESTORE);
            } else if let Some((_, r)) = BEFORE_SNAP.with_borrow_mut(|v| v.iter().position(|&(x, _)| x == w).map(|i| v.swap_remove(i))) {
                SetWindowPos(w, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        Step::Minimize if style & WS_MINIMIZEBOX != 0 => {
            note_minimize(w);
            ShowWindow(w, SW_MINIMIZE);
        }
        _ => {}
    }
}

/// `what` 0: Win+M minimizes every window with a button. 1: Win+Shift+M brings back what Win+M minimized.
/// 2: Win+Home minimizes all but the window in front; pressed again it brings them back.
pub(crate) unsafe fn min_windows(what: usize) {
    let restore = |list: Vec<HWND>| {
        // back to front, so the window that was in front ends up in front again
        for &w in list.iter().rev() {
            if IsWindow(w) != 0 && IsIconic(w) != 0 {
                ShowWindow(w, SW_RESTORE);
            }
        }
    };
    let minimize = |list: &[HWND]| {
        for &w in list {
            note_minimize(w);
            ShowWindow(w, SW_SHOWMINNOACTIVE);
        }
    };
    match what {
        0 => {
            let v: Vec<HWND> = app_windows().into_iter().filter(|&w| IsIconic(w) == 0).collect();
            minimize(&v);
            if !v.is_empty() {
                MINIMIZED_ALL.set(v);
            }
        }
        1 => restore(MINIMIZED_ALL.take()),
        _ => {
            let kept = MINIMIZED_OTHERS.take();
            if kept.iter().any(|&w| IsWindow(w) != 0 && IsIconic(w) != 0) {
                return restore(kept);
            }
            let front = GetForegroundWindow();
            let v: Vec<HWND> = app_windows().into_iter().filter(|&w| w != front && IsIconic(w) == 0).collect();
            minimize(&v);
            MINIMIZED_OTHERS.set(v);
        }
    }
}
