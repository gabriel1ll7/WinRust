use super::*;

/// The best icon a window (its entries in META) showed as the same app, of this size if there are several.
pub(crate) fn last_icon(list: &[Meta], pid: u32, px: i32, aumid: &str) -> AppIcon {
    list.iter().filter(|e| e.pid == pid && e.aumid == aumid).max_by_key(|e| (e.icon.kind(), e.px == px)).map_or_else(AppIcon::default, |e| e.icon.clone())
}

/// The icon last read for `w`, null if none. Asks the window nothing.
pub(crate) unsafe fn known_icon(w: HWND) -> AppIcon {
    let mut pid = 0u32;
    GetWindowThreadProcessId(w, &mut pid);
    META.with_borrow(|m| m.get(&(w as usize)).and_then(|l| l.iter().filter(|e| e.pid == pid).max_by_key(|e| e.at)).map_or_else(AppIcon::default, |e| e.icon.clone()))
}

/// The window's AppUserModelID and its icon at this scale's size.
pub(crate) unsafe fn win_meta(w: HWND) -> (String, AppIcon) {
    let mut pid = 0u32;
    GetWindowThreadProcessId(w, &mut pid);
    let (now, px, key) = (now_ms(), icon_px(), w as usize);
    if let Some(v) = META.with_borrow(|m| m.get(&key)?.iter().find(|e| e.pid == pid && e.px == px && now.saturating_sub(e.at) < META_TTL).map(|e| (e.aumid.clone(), e.icon.clone()))) {
        return v;
    }
    let aumid = match win_aumid(w) {
        id if !id.is_empty() => id,
        id if is_app_frame(&exe_of(w)) => store_frame_aumid(w, "").map_or(id, |s| s.to_lowercase()),
        id => id,
    };
    let last = META.with_borrow(|m| m.get(&key).map_or_else(AppIcon::default, |l| last_icon(l, pid, px, &aumid)));
    let (new, missed) = win_icon(w, &aumid, &last);
    let icon = if icon_handle::keep_last(last.kind(), new.kind(), missed) { last } else { new };
    META.with_borrow_mut(|m| {
        let list = m.entry(key).or_default();
        list.retain(|e| e.pid == pid && e.aumid == aumid && e.px != px);
        if list.len() >= 4 {
            list.remove(0); // sizes no monitor uses any more
        }
        list.push(Meta { pid, px, at: now, aumid: aumid.clone(), icon: icon.clone() });
    });
    (aumid, icon)
}

/// A minimized window that Windows left as a caption stub on the desktop (it sits at the bottom left with its restore /
/// maximize / close buttons) goes off screen, as explorer's taskbar would have done. Restoring it is unaffected.
unsafe fn hide_stub(w: HWND) {
    let mut r: RECT = zeroed();
    if IsIconic(w) != 0 && GetWindowRect(w, &mut r) != 0 && r.left > -30000 {
        SetWindowPos(w, null_mut(), -32000, -32000, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// Whether this status tick should broadcast TaskbarCreated so apps re-register their tray icons. A tray that already
/// has some icons is not complete: at logon the system's own icons arrive at once while the apps started before the bar
/// kept theirs in Explorer's hidden tray, so the ask must not stop at the first icon (#552).
pub(crate) fn announce_due(tick: u32, icons: usize) -> bool {
    matches!(tick, 2 | 6 | 14 | 26 | 42 | 58) || (tick >= 60 && icons == 0 && tick % 60 == 2)
}

pub(crate) fn refresh() {
    refresh_windows();
    refresh_status();
}

/// The buttons: on window events (win_event) and every few seconds as a safety net.
pub(crate) fn refresh_windows() {
    refresh_buttons();
    BTNS.with_borrow(|b| b.iter().flat_map(|b| &b.wins).for_each(|&w| unsafe { hide_stub(w); fit_normal(w); fit_restored(w); mac::fit_app(w) }));
}

/// Everything polled once a second: battery, volume, wifi, explorer, dead tray icons.
pub(crate) fn refresh_status() {
    let n = TICK.get();
    TICK.set(n + 1);
    rem::check(); // a reminder that fell due pops up
    devbat::start();
    unsafe {
        shelf::update(); // the notch's clock and apps
        shelf::retop();
        let mut p: SYSTEM_POWER_STATUS = zeroed();
        let ok = GetSystemPowerStatus(&mut p) != 0 && p.BatteryFlag & 128 == 0 && p.BatteryLifePercent <= 100;
        BAT.set(if ok { (p.BatteryLifePercent as i32, p.ACLineStatus == 1) } else { (-1, false) });
        CHARGING.store(ok && p.BatteryFlag & 8 != 0, Relaxed);
        SAVER.store(quick::energy_saver(), Relaxed);
        read_volume();
        let up = !find_other("Shell_TrayWnd").is_null();
        // asked again only for a new shell window: it walks the process list
        thread_local!(static SHELL: Cell<usize> = const { Cell::new(usize::MAX) });
        let shell = GetShellWindow() as usize;
        if SHELL.replace(shell) != shell {
            SHELL_EXPLORER.store(winrust_common::settings::explorer_shell(), Relaxed);
        }
        if EXPLORER_UP.swap(up, Relaxed) && !up {
            place(BAR.load(Relaxed) as HWND); // Explorer (started for Settings) is gone and took the reserved strip with it
            // icons that apps put into Explorer's (hidden) tray went with it: ask every app to register again, now with us.
            // The empty-tray check below misses this when some icons already reached the bar.
            announce();
        }
        if !up && n % 4 == 1 && opt(Opt::NoToasts) == 0 {
            notif::poll(); // Explorer shows the pop-ups itself when it is there (#223)
        }
        // Back off during startup, then retry once a minute only if the tray is empty.
        if announce_due(n, TAPPS.with_borrow(|t| t.len())) {
            announce();
        }
        if n.is_multiple_of(3) {
            read_wifi();
        }
        refresh_discord();
    }
    unsafe {
        // icons of apps that died without NIM_DELETE
        let gone = TAPPS.with_borrow_mut(|t| {
            let n = t.len();
            t.retain(|x| {
                let alive = IsWindow(x.hwnd) != 0;
                if !alive {
                    DestroyIcon(x.icon);
                }
                alive
            });
            t.len() != n
        });
        if gone {
            fly_refresh(); // the open overflow flyout kept drawing the dead icon until the pointer moved over it (#737)
            icon_contrast::clear_cache(); // their handles are given out again
        }
        sync_host(); // kept in front of explorer's Shell_TrayWnd, over the bar
    }
}
