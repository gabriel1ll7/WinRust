use super::*;

pub(crate) fn refresh_buttons() {
    if file_manager::replacement() != i18n::replacement_file_manager() {
        unsafe { load_pins(); }
    }
    let mut wins: Vec<HWND> = Vec::new();
    unsafe { EnumWindows(Some(collect), &mut wins as *mut _ as LPARAM) };
    OVERLAYS.with_borrow_mut(|icons| icons.retain(|&(w, icon)| unsafe {
        if IsWindow(w) != 0 { return true; }
        DestroyIcon(icon);
        false
    }));
    META.with_borrow_mut(|m| m.retain(|&w, _| unsafe { IsWindow(w as HWND) != 0 })); // closed windows never leave on their own
    unsafe { load_pin_icons(false); }
    BTNS.set(build_buttons(wins));
    unsafe {
        snap_group::refresh();
        icon_handle::sweep();
    }
}

thread_local! {
    // every window in the order it first appeared: the previews keep it, whatever was focused since (#832)
    static SEEN: std::cell::RefCell<Vec<isize>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Windows 7 labels a button with the app's name (which the taskbar groups by), not one window's title. A pinned
/// button carries its name even before it runs.
unsafe fn win7_label(pin: Option<usize>, w: HWND) -> String {
    if let Some(p) = pin {
        let (target, aumid) = PINS.with_borrow(|pins| pins.get(p).map(|p| (p.target.clone(), p.aumid.clone())).unwrap_or_default());
        if !target.is_empty() {
            return mac::app_name(&target);
        }
        let name = mac::real_name("", null_mut(), &aumid);
        if !name.is_empty() {
            return name;
        }
    }
    if w.is_null() {
        return String::new();
    }
    let exe = exe_of(w);
    let id = win_meta(w).0;
    let name = mac::real_name(&exe, w, &id);
    if !name.is_empty() {
        name
    } else {
        win_title(w)
    }
}

pub(super) fn note_seen(seen: &mut Vec<isize>, wins: &[isize]) {
    seen.retain(|w| wins.contains(w));
    for &w in wins.iter().rev() { // z-order, top first: the oldest is usually at the bottom
        if !seen.contains(&w) {
            seen.push(w);
        }
    }
}

pub(crate) fn in_seen_order(wins: &mut [HWND]) {
    SEEN.with_borrow(|s| wins.sort_by_key(|&w| s.iter().position(|&x| x == w as isize)));
}

fn build_buttons(wins: Vec<HWND>) -> Vec<Btn> {
    SEEN.with_borrow_mut(|s| note_seen(s, &wins.iter().map(|&w| w as isize).collect::<Vec<_>>()));
    let split = uncombine();
    let ordered = if split {
        ORDER.with_borrow_mut(|o| {
            o.retain(|w| wins.contains(w));
            for &w in &wins {
                if !o.contains(&w) {
                    o.push(w);
                }
            }
            o.clone()
        })
    } else {
        wins
    };
    let mut btns = vec![Btn { pin: None, wins: vec![], icon: AppIcon::default(), mon: 0, title: String::new() }];
    PINS.with_borrow(|pins| btns.extend(pins.iter().enumerate().map(|(i, p)| Btn { pin: Some(i), wins: vec![], icon: p.icon.clone(), mon: 0, title: String::new() })));
    let active = file_manager::replacement().is_some();
    let manager = PINS.with_borrow(|p| p.iter().position(|p| p.file_manager));
    let mut loose: Vec<HWND> = Vec::new();
    let mut anchors: Vec<(DragButton, DragButton)> = Vec::new();
    // AUMID-less pins already standing for a window's AppUserModelID: a browser's web apps must not all collapse into
    // the first pin (#508)
    let mut claimed: Vec<(usize, String)> = Vec::new();
    let explorer = file_explorer_exe();
    let explorer_pinned = !active && PINS.with_borrow(|p| p.iter().any(|p| p.target == explorer));
    for w in ordered {
        let exe = unsafe { exe_of(w) };
        if active && unsafe { file_manager::window(w, &exe) } {
            if let Some(i) = manager {
                btns[1 + i].wins.push(w);
                // labels mode: the file manager's folder path (#1037), or under Win7 the app's own name
                if split || win7() { btns[1 + i].title = unsafe { win7_label(btns[1 + i].pin, w) }; }
            } else { loose.push(w); }
            continue;
        }
        let exe = as_pinned_exe(&exe, &explorer, explorer_pinned);
        // pins of one exe (two browser profiles, #132) tell their windows apart by AppUserModelID; a pin without one
        // stands for a single web app, never for all of them (#508)
        let id = unsafe { win_meta(w).0 }; // may run our own messages: PINS is not borrowed
        let pin = PINS.with_borrow(|p| {
            let mine: Vec<usize> = (0..p.len()).filter(|&i| !p[i].file_manager && !p[i].target.is_empty() && p[i].target == exe).collect();
            if mine.is_empty() {
                return (0..p.len()).find(|&i| !p[i].file_manager && pin_of_other_exe(&p[i].target, &p[i].args, &p[i].aumid, &exe, &id));
            }
            let keys: Vec<pinmatch::PinKey> = mine.iter().map(|&i| (i, p[i].aumid.as_str())).collect();
            pinmatch::pick_pin(&keys, &mut claimed, &id)
        });
        match pin {
            Some(i) if !split || btns[1 + i].wins.is_empty() => {
                btns[1 + i].wins.push(w);
                if win7() && !split {
                    btns[1 + i].title = unsafe { win7_label(btns[1 + i].pin, w) }; // the app's name, not one window's title
                } else if split {
                    btns[1 + i].title = unsafe { win_title(w) };
                }
            }
            Some(i) => {
                let meta_icon = unsafe { win_meta(w).1 };
                let pin_icon = PINS.with_borrow(|p| p.get(i).map_or_else(AppIcon::default, |x| x.icon.clone()));
                let icon = if meta_icon.kind() <= Kind::Generic && !pin_icon.is_null() { pin_icon } else { meta_icon };
                btns.push(Btn { pin: None, wins: vec![w], icon, mon: 0, title: unsafe { win_title(w) } });
                PINS.with_borrow(|p| {
                    if let Some(p) = p.get(i) {
                        anchors.push((DragButton::Window(w as isize), DragButton::Pin(p.lnk.clone())));
                    }
                });
            }
            None => loose.push(w),
        }
    }
    if split {
        for w in loose {
            btns.push(Btn { pin: None, wins: vec![w], icon: unsafe { win_meta(w).1 }, mon: 0, title: unsafe { win_title(w) } });
        }
    } else {
        // EnumWindows lists by z-order, so clicking a window would jump its button to the front: keep the order they first appeared in
        let mut keys: Vec<String> = vec![String::new(); btns.len()]; // keys[i] belongs to btns[i]; "" matches nothing
        ORDER.with_borrow_mut(|o| {
            o.retain(|w| loose.contains(w));
            o.extend(loose.iter().filter(|w| !o.contains(w)).copied().collect::<Vec<_>>());
            for &w in o.iter() {
                // windows of one app share a button (a click then offers the list); a generic host (Store apps, java...) is told apart by
                // the window's own AppUserModelID, which is part of the key: a web app installed from Brave runs as brave.exe too (#118, #117)
                let exe = unsafe { exe_of(w) };
                let meta = unsafe { win_meta(w) };
                let key = if active && unsafe { file_manager::window(w, &exe) } { Some(file_manager::UNPINNED.to_string()) }
                    else { group_key(&exe, &meta.0) };
                let same = key.as_ref().and_then(|key| keys.iter().position(|k| k == key));
                match same {
                    Some(i) => btns[i].wins.push(w),
                    None => {
                        let title = unsafe { if win7() { win7_label(None, w) } else { String::new() } };
                        btns.push(Btn { pin: None, wins: vec![w], icon: meta.1, mon: 0, title });
                        keys.push(key.unwrap_or_default());
                    }
                }
            }
        });
    }
    let keys: Vec<DragButton> = btns.iter().skip(1).filter_map(key_for_button).collect();
    BUTTON_ORDER.with_borrow_mut(|order| {
        order.retain(|key| keys.contains(key));
        for key in &keys {
            if !order.contains(key) {
                if let Some((_, anchor)) = anchors.iter().find(|(k, _)| k == key) {
                    if let Some(pos) = order.iter().position(|x| x == anchor) {
                        let mut ins = pos + 1;
                        while order.get(ins).is_some_and(|k| anchors.iter().any(|(ak, aa)| ak == k && aa == anchor)) {
                            ins += 1;
                        }
                        order.insert(ins, key.clone());
                        continue;
                    }
                }
                order.push(key.clone());
            }
        }
        btns[1..].sort_by_key(|b| key_for_button(b).and_then(|key| order.iter().position(|x| *x == key)).unwrap_or(usize::MAX));
    });
    let mut primary = btns.len();
    if opt(Opt::OwnMonitor) != 0 && second::enabled() {
        // Asked by geometry, never by the bar window's current monitor: a bar that slides away (fullscreen, auto-hide)
        // can end up at the other monitor's edge, which made the secondary bar think it had no windows (pins only).
        let main = unsafe { mon_id(crate::barmon::hmon()) };
        // a display without a taskbar has no bar to show its windows: they go on the primary one
        let of = |w: HWND| match unsafe { mon_id(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST)) } {
            m if m == main || second::has_bar(m) => m,
            _ => main,
        };
        (btns, primary) = by_monitor(btns, main, of, |w| unsafe { win_meta(w).1 });
    }
    for b in btns.iter_mut().skip(1) {
        fill_icon(b, |w| unsafe { win_meta(w).1 });
    }
    PRIMARY_N.set(primary);
    btns
}

/// A monitor's identity that survives display changes and bar moves: the origin of its rectangle in virtual-screen
/// coordinates (unlike HMONITOR, which Windows may re-create). 0 marks the main bar's entries in `by_monitor`, so a
/// monitor sitting at the origin (the primary one, when the bar is elsewhere) gets a value of its own.
pub(crate) unsafe fn mon_id(mon: HMONITOR) -> isize {
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(mon, &mut mi) == 0 {
        return 0;
    }
    let id = ((mi.rcMonitor.left as i64) << 32 | (mi.rcMonitor.top as i64 & 0xffff_ffff)) as isize;
    if id == 0 { isize::MIN + 1 } else { id }
}

/// One entry per button and monitor, so every index-based click, menu and preview sees only that bar's windows (#350).
/// The primary bar's entries come first (their number is returned); Start and pins stay on it even without windows.
/// `of` is asked once a window: one that moves meanwhile would end up on both bars, or on neither.
pub(crate) fn by_monitor(btns: Vec<Btn>, main: isize, of: impl Fn(HWND) -> isize, icon: impl Fn(HWND) -> AppIcon) -> (Vec<Btn>, usize) {
    let at: Vec<Vec<isize>> = btns.iter().map(|b| b.wins.iter().map(|&w| of(w)).collect()).collect();
    let mut others: Vec<isize> = at.iter().flatten().copied().filter(|&m| m != main).collect();
    others.sort();
    others.dedup();
    let (mut out, mut primary) = (Vec::new(), 0);
    for m in std::iter::once(main).chain(others) {
        for (i, b) in btns.iter().enumerate() {
            let wins: Vec<HWND> = b.wins.iter().zip(&at[i]).filter(|&(_, &x)| x == m).map(|(&w, _)| w).collect();
            // secondary bars draw Start and idle pins from the primary entries
            if !wins.is_empty() || (m == main && (i == 0 || b.pin.is_some())) {
                // an app's icon is its first window's: here, the first one on this monitor
                let icon = match wins.first() {
                    Some(&w) if b.pin.is_none() && b.wins.first() != Some(&w) => icon(w),
                    _ => b.icon.clone(),
                };
                out.push(Btn { pin: b.pin, wins, icon, mon: if m == main { 0 } else { m }, title: b.title.clone() });
            }
        }
        if m == main {
            primary = out.len();
        }
    }
    (out, primary)
}

/// How many of BTNS the primary bar shows.
pub(crate) fn primary_n() -> usize {
    PRIMARY_N.get().min(BTNS.with_borrow(|b| b.len()))
}

/// A button without an icon (a pin the shell had none for) gets its first window's, or the generic picture (#91).
pub(crate) fn fill_icon(b: &mut Btn, icon: impl Fn(HWND) -> AppIcon) {
    if b.icon.is_null() {
        b.icon = b.wins.first().map_or_else(AppIcon::default, |&w| icon(w));
    }
    if b.icon.is_null() {
        b.icon = AppIcon::generic();
    }
}
