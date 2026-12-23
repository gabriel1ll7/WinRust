//! Window card icon cache, background icon loader, and DWM thumbnail registration.

use super::*;
use super::preview_state::PVWND;

/// A card's icon: the program's own at card size once `EXE_CARDS` has it, until then (or when the shell has none) `own`.
pub(super) struct CardIcon {
    pub(super) exe: String, // "" = a generic host: the window's icon stays
    pub(super) own: HICON,  // a copy, destroyed with the popup's cards
}

type ExeIcon = (String, i32); // exe path, pixels

thread_local! {
    // Each popup owns copies of its windows' icons until it is relaid out or closed.
    pub(super) static CARD_ICONS: RefCell<HashMap<usize, Vec<CardIcon>>> = RefCell::new(HashMap::new());
    // Card-size icons by program, kept between popups: asking the shell takes milliseconds per icon, far more on a slow disk.
    pub(super) static EXE_CARDS: RefCell<HashMap<ExeIcon, HICON>> = RefCell::new(HashMap::new());
    static EXE_ASKED: RefCell<HashSet<ExeIcon>> = RefCell::new(HashSet::new()); // with the worker now
}
static EXE_DONE: Mutex<Vec<(ExeIcon, isize)>> = Mutex::new(Vec::new());

/// Loads `key` on the icon thread; `host` then gets CARD_ICON_READY.
unsafe fn ask_exe_icon(host: HWND, key: ExeIcon) {
    static WORK: OnceLock<mpsc::Sender<(isize, ExeIcon)>> = OnceLock::new();
    let tx = WORK.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<(isize, ExeIcon)>();
        thread::spawn(move || {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            for (host, key) in rx {
                let icon = item_icon(&key.0, key.1);
                EXE_DONE.lock().unwrap().push((key, icon as isize));
                PostMessageW(host as HWND, CARD_ICON_READY, 0, 0);
            }
        });
        tx
    });
    if EXE_ASKED.with_borrow_mut(|a| a.insert(key.clone())) && tx.send((host as isize, key.clone())).is_err() {
        EXE_ASKED.with_borrow_mut(|a| a.remove(&key));
    }
}

/// CARD_ICON_READY: keeps what the worker loaded and repaints the open popups. An icon the shell does not have is not
/// kept, so the next popup asks again.
pub(crate) unsafe fn take_exe_icons() {
    let done = std::mem::take(&mut *EXE_DONE.lock().unwrap());
    if done.is_empty() { return; }
    for (key, icon) in done {
        EXE_ASKED.with_borrow_mut(|a| a.remove(&key));
        if icon != 0 { keep_exe_icon(key, icon as HICON); }
    }
    for host in [SWWND.get(), PVWND.get()] {
        if !host.is_null() && IsWindowVisible(host) != 0 { InvalidateRect(host, null(), 0); }
    }
}

pub(super) unsafe fn keep_exe_icon(key: ExeIcon, icon: HICON) {
    EXE_CARDS.with_borrow_mut(|m| {
        if m.len() >= EXE_CARD_CAP {
            for (_, old) in m.drain() { DestroyIcon(old); }
        }
        if let Some(old) = m.insert(key, icon) { DestroyIcon(old); }
    });
}

pub(super) unsafe fn load_card_icon(host: HWND, w: HWND) -> CardIcon {
    // A window that names its own icon (the tools of wintools share one exe) keeps it, as the bar button does.
    let res = win_relaunch_icon(w);
    if !res.is_empty() {
        let ic = relaunch_icon(&res, sc(48));
        if !ic.is_null() { return CardIcon { exe: String::new(), own: ic }; }
    }
    let exe = exe_of(w);
    if is_app_frame(&exe) {
        let ic = store_icon_at(w, &win_aumid(w), sc(48));
        if !ic.is_null() { return CardIcon { exe: String::new(), own: ic }; }
    }
    // Generic hosts represent many unrelated applications; preserve the window's icon.
    let exe = if is_host(&exe) { String::new() } else { exe };
    if !exe.is_empty() {
        let key = (exe.clone(), sc(48));
        if EXE_CARDS.with_borrow(|m| m.contains_key(&key)) { return CardIcon { exe, own: null_mut() }; }
        ask_exe_icon(host, key);
    }
    // the bar's icon of this window is at hand; asking the window itself can wait 40 ms twice for a busy one
    let bar = known_icon(w);
    let icon = if bar.is_null() { window_icon(w, &bar) } else { bar };
    CardIcon { exe, own: if icon.is_null() { null_mut() } else { CopyIcon(icon.raw()) } }
}

/// The icon to draw for card `k` of `host` now, null if there is none. Not the caller's to destroy.
pub(super) fn card_icon(host: HWND, k: usize) -> HICON {
    CARD_ICONS.with_borrow(|all| {
        let Some(c) = all.get(&(host as usize)).and_then(|icons| icons.get(k)) else { return null_mut() };
        resolve_icon(c)
    })
}

pub(super) fn resolve_icon(c: &CardIcon) -> HICON {
    EXE_CARDS.with_borrow(|m| m.get(&(c.exe.clone(), sc(48))).copied()).unwrap_or(c.own)
}

pub(crate) struct Thumbnail {
    pub(super) id: isize,
    pub(super) destination: RECT,
}

pub(super) fn fit_thumbnail(area: RECT, src: SIZE) -> Option<RECT> {
    let (w, h) = (area.right - area.left, area.bottom - area.top);
    if w <= 0 || h <= 0 || src.cx <= 0 || src.cy <= 0 { return None; }
    let k = (w as f32 / src.cx as f32).min(h as f32 / src.cy as f32).min(1.0);
    let (dw, dh) = (((src.cx as f32 * k) as i32).max(1), ((src.cy as f32 * k) as i32).max(1));
    let (x, y) = (area.left + (w - dw) / 2, area.top + (h - dh) / 2);
    Some(RECT { left: x, top: y, right: x + dw, bottom: y + dh })
}

/// DWM may draw a live or retained frame over a card. A successful registration alone does not mean a frame exists.
pub(crate) unsafe fn register(host: HWND, wins: &[HWND], rects: &[RECT]) -> Vec<Option<Thumbnail>> {
    register_cards(host, wins, rects, &[])
}

unsafe fn register_cards(host: HWND, wins: &[HWND], rects: &[RECT], media: &[bool]) -> Vec<Option<Thumbnail>> {
    let icons = wins.iter().map(|&w| load_card_icon(host, w)).collect();
    CARD_ICONS.with_borrow_mut(|all| { all.insert(host as usize, icons); });
    wins.iter().zip(rects).enumerate().map(|(k, (&w, r))| {
        let mut affinity = WDA_NONE;
        if GetWindowDisplayAffinity(w, &mut affinity) != 0 && affinity != WDA_NONE { return None; }
        let mut id = 0isize;
        if DwmRegisterThumbnail(host, w, &mut id) != 0 { return None; }
        let mut src = SIZE { cx: 0, cy: 0 };
        let destination = (DwmQueryThumbnailSourceSize(id, &mut src) >= 0).then(|| fit_thumbnail(preview_area_with(r, media.get(k).copied().unwrap_or(false)), src)).flatten();
        let Some(destination) = destination else {
            DwmUnregisterThumbnail(id);
            return None;
        };
        let p = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: destination,
            rcSource: zeroed(),
            opacity: 255,
            fVisible: 1,
            fSourceClientAreaOnly: 0,
        };
        if DwmUpdateThumbnailProperties(id, &p) < 0 {
            DwmUnregisterThumbnail(id);
            None
        } else {
            Some(Thumbnail { id, destination })
        }
    }).collect()
}

pub(crate) unsafe fn unregister(host: HWND, ids: &mut Vec<Option<Thumbnail>>) {
    if let Some(icons) = CARD_ICONS.with_borrow_mut(|all| all.remove(&(host as usize))) {
        for c in icons { if !c.own.is_null() { DestroyIcon(c.own); } }
    }
    ids.drain(..).flatten().for_each(|thumb| {
        DwmUnregisterThumbnail(thumb.id);
    });
}

