use super::*;

/// Whether a window's AppUserModelID names an app of its own rather than the program that runs it: an installed web
/// app (a Chrome PWA runs in chrome.exe) or a profile of one app. Its button then shows that app's icon, not the exe's
/// (#684). Pure, tested.
pub(super) fn own_app_id(win_aumid: &str, proc_aumid: &str) -> bool {
    !win_aumid.is_empty() && !win_aumid.eq_ignore_ascii_case(proc_aumid)
}

/// Whether `exe` is Windows' UWP frame host (`ApplicationFrameHost.exe`).
pub(crate) fn is_app_frame(exe: &str) -> bool {
    exe.ends_with(r"\applicationframehost.exe")
}

/// Apps run by a generic host (Store apps in ApplicationFrameHost, Java games in javaw, scripts in python...) would all
/// get the host's icon: those keep the window's own icon. `last` is what this same window showed so far. Also returns
/// whether a better source was asked in vain (see `keep_last`).
pub(crate) unsafe fn win_icon(w: HWND, aumid: &str, last: &AppIcon) -> (AppIcon, bool) {
    let px = icon_px();
    let mut missed = false;
    // A window that names its own icon (PKEY_AppUserModel_RelaunchIconResource, as Explorer's taskbar honours) keeps it:
    // two profiles of one app (Claude Desktop, browser profiles) then look apart, without a pin for each
    let res = win_relaunch_icon(w);
    if !res.is_empty() {
        let ic = cached_exe_icon(&format!("relaunch:{res}"), px, || relaunch_icon(&res, px));
        if !ic.is_null() {
            return (ic, false);
        }
        missed = true;
    }
    let exe = exe_of(w);
    let own = |w| {
        let i = window_icon(w, last);
        if i.is_null() { AppIcon::generic() } else { i } // never a blank button (#91)
    };
    if is_app_frame(&exe) {
        // a Store app lives in ApplicationFrameHost: resolve its package icon before falling back to the window icon (#518)
        let ic = store_icon(w, aumid);
        if !ic.is_null() {
            return (ic, false);
        }
        missed = true;
    }
    if exe.is_empty() || is_host(&exe) {
        return (own(w), missed || exe.is_empty());
    }
    // A window that names an app of its own (an installed web app runs in its browser's exe, #684) is drawn by that
    // app's Start menu entry, as Explorer's taskbar does: the window's own icon is often just the browser's.
    if !aumid.is_empty() {
        let mut pid = 0u32;
        GetWindowThreadProcessId(w, &mut pid);
        if own_app_id(aumid, &proc_aumid(pid)) {
            // no Start menu entry: the exe's icon as before (the window's own is small and, for a web app, the browser's)
            let ic = app_aumid_icon(aumid);
            if !ic.is_null() {
                return (ic, false);
            }
            missed = true;
        }
    }
    // A packaged app whose exe carries no icon of its own (WinUI apps: WhatsApp) would get the shell's blank
    // "application" picture: its logo is in the package, the shell draws it for the app id.
    if exe.contains(r"\windowsapps\") && windows_sys::Win32::UI::Shell::ExtractIconExW(wide(&exe).as_ptr(), -1, null_mut(), null_mut(), 0) == 0 {
        let mut pid = 0u32;
        GetWindowThreadProcessId(w, &mut pid);
        let ic = app_id_icon(pid);
        if !ic.is_null() {
            return (ic, false);
        }
        missed = true;
    }
    let ic = cached_exe_icon(&exe, px, || {
        let ic = msix_exe_icon(&exe);
        if ic.is_null() { item_icon(&exe, px) } else { ic }
    });
    if ic.is_null() { (own(w), true) } else { (ic.with_kind(Kind::Exe), missed) }
}

/// Loads a missing icon into `cache` without holding a `RefCell` borrow across `load()`: the one a re-entrant call
/// put there first stays and the duplicate is dropped. A load that gave nothing is not kept.
pub(super) fn cached_icon_with<K: Eq + std::hash::Hash + Clone, V: Clone>(cache: &RefCell<HashMap<K, V>>, key: &K, load: impl FnOnce() -> Option<V>) -> Option<V> {
    if let Some(v) = cache.borrow().get(key).cloned() {
        return Some(v);
    }
    let v = load();
    let mut m = cache.borrow_mut();
    if let Some(first) = m.get(key) {
        return Some(first.clone());
    }
    let v = v?;
    m.insert(key.clone(), v.clone());
    Some(v)
}

/// Whether an icon that could not be loaded `fails` times, the last one `since` ms ago, is asked for again. After
/// MAX_AUMID_RETRIES only every `later` ms, or never.
pub(super) fn retry_due(fails: u8, since: u64, later: Option<u64>) -> bool {
    match fails {
        0 => true,
        n if n < MAX_AUMID_RETRIES => since >= ICON_RETRY_GAP,
        _ => later.is_some_and(|ms| since >= ms),
    }
}

/// Icon `key` at `px` from `EXE_ICONS`, loaded when missing; null when the shell has none now (see `retry_due`).
unsafe fn cached_icon(key: &str, px: i32, later: Option<u64>, clock: impl Fn() -> u64, load: impl FnOnce() -> HICON) -> AppIcon {
    let key = (key.to_string(), px);
    EXE_ICONS.with(|cache| cached_icon_with(cache, &key, || {
        let (fails, at) = ICON_FAILS.with_borrow(|m| m.get(&key).copied().unwrap_or_default());
        if !retry_due(fails, clock().saturating_sub(at), later) {
            return None;
        }
        let ic = AppIcon::own(load(), Kind::App);
        ICON_FAILS.with_borrow_mut(|m| {
            if !ic.is_null() {
                m.remove(&key);
                return;
            }
            if m.len() > 512 {
                m.clear();
            }
            let e = m.entry(key.clone()).or_default();
            *e = (e.0.saturating_add(1), clock()); // when it ended: a slow failure is not tried again right away
        });
        (!ic.is_null()).then_some(ic)
    }))
    .unwrap_or_default()
}

pub(crate) unsafe fn cached_exe_icon(key: &str, px: i32, load: impl FnOnce() -> HICON) -> AppIcon {
    cached_icon(key, px, Some(ICON_RETRY_LATER), || now_ms(), load)
}

/// Cached AUMID icon lookup in `EXE_ICONS` with bounded retries on null so transient shell/startup failures
/// recover without hammering the shell forever, and without leaking an `HICON` on STA COM re-entrancy.
pub(super) unsafe fn cached_aumid_icon(key: &str, px: i32, clock: impl Fn() -> u64, load: impl FnOnce() -> HICON) -> AppIcon {
    cached_icon(key, px, None, clock, load)
}

/// Picks the Store app id for an ApplicationFrameHost window: the CoreWindow's process id first,
/// falling back to the frame window's own AppUserModelID when CoreWindow is detached or suspended (#518).
pub(super) fn store_aumid<'a>(core_aumid: &'a str, win_aumid: &'a str) -> Option<&'a str> {
    if !core_aumid.is_empty() {
        Some(core_aumid)
    } else if !win_aumid.is_empty() {
        Some(win_aumid)
    } else {
        None
    }
}

pub(crate) unsafe fn store_frame_aumid(frame: HWND, aumid: &str) -> Option<String> {
    let mut frame_pid = 0u32;
    GetWindowThreadProcessId(frame, &mut frame_pid);
    let core = FindWindowExW(frame, null_mut(), wide("Windows.UI.Core.CoreWindow").as_ptr(), null());
    let core_id = if core.is_null() {
        String::new()
    } else {
        let mut pid = 0u32;
        GetWindowThreadProcessId(core, &mut pid);
        if pid != 0 && pid != frame_pid { proc_aumid(pid) } else { String::new() }
    };
    store_aumid(&core_id, aumid).map(str::to_string)
}

/// Icon of the Store app behind an ApplicationFrameHost window (cached by app id), null if it cannot be found.
unsafe fn store_icon(frame: HWND, aumid: &str) -> AppIcon {
    if !aumid.is_empty() {
        let ic = app_aumid_icon(aumid);
        if !ic.is_null() {
            return ic;
        }
    }
    store_frame_aumid(frame, "")
        .filter(|app| !app.eq_ignore_ascii_case(aumid))
        .map_or_else(AppIcon::default, |app| app_aumid_icon(&app))
}

/// Owned icon of the Store app behind an ApplicationFrameHost window at `px` pixels (for preview cards).
pub(crate) unsafe fn store_icon_at(frame: HWND, aumid: &str, px: i32) -> HICON {
    store_frame_aumid(frame, aumid).map_or(null_mut(), |app| item_icon(&format!(r"shell:AppsFolder\{app}"), px))
}

/// Icon of the packaged app that process `pid` runs (cached by app id), null if it is not one.
unsafe fn app_id_icon(pid: u32) -> AppIcon {
    let app = proc_aumid(pid);
    if app.is_empty() {
        return AppIcon::default();
    }
    app_aumid_icon(&app)
}

/// Icon of the app a window's AppUserModelID names, from its Start menu entry, cached by id: null if the shell has none.
unsafe fn app_aumid_icon(aumid: &str) -> AppIcon {
    let px = icon_px();
    let key = format!("aumid:{}", aumid.to_lowercase());
    cached_aumid_icon(&key, px, || now_ms(), || item_icon(&format!(r"shell:AppsFolder\{aumid}"), px))
}

/// The app id of a store app's process ("5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App"), "" for any other program.
pub(crate) unsafe fn proc_aumid(pid: u32) -> String {
    use windows_sys::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
    let p = OpenProcess(windows_sys::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if p.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 256];
    let mut len = buf.len() as u32;
    let ok = GetApplicationUserModelId(p, &mut len, buf.as_mut_ptr()) == 0;
    CloseHandle(p);
    if ok { wstr_of(&buf) } else { String::new() }
}
