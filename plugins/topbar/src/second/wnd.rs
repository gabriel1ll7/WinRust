//! Secondary bar click handling and WndProc.

use super::*;
use super::HOT;
use super::draw::paint;
use super::layout::*;
use super::layout::clock_w;
use super::layout::hit;

/// Start and the calendar open next to this bar instead of the primary one.
pub(super) unsafe fn panel(hwnd: HWND, kind: fly::Kind) {
    fly::toggle_click(kind);
    fly::move_to_bar(kind, hwnd, at_top());
}

unsafe fn press_button(hwnd: HWND, i: i32, msg: u32, wp: WPARAM) {
    let press = TogglePress::begin(hwnd, i);
    match i {
        CLOCK if msg == WM_LBUTTONDOWN => panel(hwnd, fly::Kind::Cal),
        CHEV if msg == WM_LBUTTONDOWN => choose(hwnd),
        0 if msg == WM_LBUTTONDOWN => panel(hwnd, fly::Kind::Start),
        1.. => {
            if (shift_click(msg, wp) || (msg == WM_MBUTTONDOWN && crate::opt(crate::Opt::MidNew) != 0)) && let Some(button) = button_key(i) {
                launch_instance(button);
                return;
            }
            let mut wins = BTNS.with_borrow(|b| b.get(i as usize).map(|b| b.wins.clone())).unwrap_or_default();
            if crate::opt(crate::Opt::OwnMonitor) != 0 {
                wins.retain(|&w| MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) == MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST));
            }
            match msg {
                // several windows: honor GroupClick if set, otherwise cycle (the list menu belongs to the primary bar)
                WM_LBUTTONDOWN if wins.len() > 1 => {
                    if !crate::click_group(&wins) {
                        let at = wins.iter().position(|&w| w == GetForegroundWindow());
                        let w = wins[at.map_or(0, |a| (a + 1) % wins.len())];
                        bring(w);
                    }
                }
                // idle here but maybe open elsewhere: launch, and never touch that monitor's windows
                WM_LBUTTONDOWN | WM_MBUTTONDOWN if wins.is_empty() && crate::opt(crate::Opt::OwnMonitor) != 0 => {
                    if msg == WM_LBUTTONDOWN {
                        let pin = BTNS.with_borrow(|b| b.get(i as usize).and_then(|b| b.pin));
                        if let Some(l) = pin.and_then(|p| PINS.with_borrow(|v| v.get(p).map(|x| x.lnk.clone()))) {
                            crate::open(&l);
                        }
                    }
                }
                WM_LBUTTONDOWN => click_after_press(i, true, false, Some(press)),
                WM_MBUTTONDOWN => click(i, false, true),
                _ => {}
            }
        }
        _ => {}
    }
}

/// Screen x of the middle of button `i` on this bar, when the bar shows it.
unsafe fn button_cx(hwnd: HWND, i: i32) -> Option<i32> {
    let (mut r, mut b): (RECT, RECT) = (zeroed(), zeroed());
    if GetClientRect(hwnd, &mut r) == 0 || GetWindowRect(hwnd, &mut b) == 0 {
        return None;
    }
    let list = shown(hwnd);
    let slot = list.iter().position(|&x| x as i32 == i)?;
    let (sx, sw) = *slots(r.right, &list, right(hwnd).0.width()).get(slot)?;
    Some(b.left + sx + sw / 2)
}

/// Right click on this bar: the primary bar's menus, opened over this bar at the click. What the click hit is looked up in
/// this bar's real pixels; the menu is made by the rest of the bar and then moved here (`fly::move_menu`).
unsafe fn right_click(hwnd: HWND, x: i32) {
    let (h, cx) = at_monitor(hwnd, || {
        let h = hit(hwnd, x);
        let mut b: RECT = zeroed();
        GetWindowRect(hwnd, &mut b);
        let cx = match h {
            CLOCK => b.right - clock_w() / 2,
            0.. => button_cx(hwnd, h).unwrap_or(b.left + x),
            _ => b.left + x,
        };
        (h, cx)
    });
    let top = at_top();
    match h {
        NONE => fly::context_menu(cx),
        CHEV => return choose(hwnd),
        CLOCK => clock_menu(cx),
        0 => start_menu(cx),
        i if i > 0 => return app_menu_on(hwnd, i, Some((cx, hwnd, top))),
        _ => return, // a tray icon: its own menu comes from the icon itself on WM_RBUTTONUP
    }
    fly::move_menu(cx, hwnd, top);
}

pub(super) unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let x = (lp & 0xffff) as i16 as i32;
    if matches!(msg, WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_RBUTTONDOWN | WM_DESTROY) {
        tray::hover::leave(hwnd);
    }
    if matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONUP) { drop_target::bar_press(msg == WM_LBUTTONDOWN); } // a held click of our own is no file drag
    // the pointer's x is in this bar's real pixels: the buttons are looked up at its monitor's own scale
    let over = || at_monitor(hwnd, || hit(hwnd, x));
    match msg {
        WM_PAINT => at_monitor(hwnd, || paint(hwnd)),
        WM_DROPFILES => {
            let hd = wp as HDROP;
            let mut pt: POINT = zeroed();
            // The point is in this bar's real pixels, but the shell's own verdict (DragQueryPoint's result) compares it with the
            // client size at another scale: on a 175 % monitor every drop was called "outside". Judge it by the real client size.
            DragQueryPoint(hd, &mut pt);
            let (h, inside) = at_monitor(hwnd, || {
                let mut r: RECT = zeroed();
                GetClientRect(hwnd, &mut r);
                (hit(hwnd, pt.x), dropopen::inside(r.right, r.bottom, pt.x, pt.y))
            });
            // Only app buttons gain a drop handler here. Never pin a miss or a drop over this bar's tray.
            let files = if inside && button_key(h).is_some() { pins::dropped_files(hd) } else { Vec::new() };
            DragFinish(hd);
            if !files.is_empty() {
                pins::drop_files(hwnd, h, files);
            }
        }
        WM_ERASEBKGND => return 1,
        WM_MOUSEMOVE => {
            let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            TrackMouseEvent(&mut tme);
            let now = (hwnd, over());
            if HOT.replace(now) != now {
                tray::hover::leave(hwnd);
                if (TAPP..TAPP + 64).contains(&now.1) {
                    tray::hover::start(hwnd, icons(hwnd).get((now.1 - TAPP) as usize).copied(), NONE);
                } else if matches!(now.1, CLOCK | CHEV) {
                    tray::hover::start(hwnd, None, if now.1 == CHEV { TAPP } else { CLOCK });
                }
                InvalidateRect(hwnd, null(), 0);
            }
        }
        WM_MOUSELEAVE => {
            HOT.set((null_mut(), NONE));
            InvalidateRect(hwnd, null(), 0);
        }
        WM_LBUTTONUP | WM_RBUTTONUP if (TAPP..TAPP + 64).contains(&over()) => {
            let k = (over() - TAPP) as usize;
            if let Some(&i) = right(hwnd).1.get(k) {
                let t = TAPPS.with_borrow(|t| t.get(i).map(|x| (x.hwnd, x.uid, x.cb, x.ver)));
                t.into_iter().for_each(|t| tray_click(t, msg == WM_LBUTTONUP));
            }
        }
        WM_LBUTTONDOWN | WM_MBUTTONDOWN => {
            let h = over();
            press_button(hwnd, h, msg, wp);
            InvalidateRect(hwnd, null(), 0);
        }
        WM_RBUTTONDOWN => {
            TogglePress::cancel();
            right_click(hwnd, x);
            InvalidateRect(hwnd, null(), 0);
        }
        WM_DPICHANGED => {
            forget_spare_icons();
            sync();
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}

