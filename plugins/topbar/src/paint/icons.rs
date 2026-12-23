//! Bar drawing primitives: fills, battery, text, app/tray icons, attention dots, mark colors, and count badges.

use super::*;

/// Fills `r` (right / bottom exclusive) in colour `c`; `rad` > 0 rounds the corners (rad = corner diameter), anti-aliased
/// through GDI+. Plain GDI for square boxes and when GDI+ is not available.
pub(crate) unsafe fn fill(dc: HDC, r: RECT, c: u32, rad: i32) {
    let rad = if style().square() { 0 } else { rad };
    let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    // on a frame of glass: straight into its pixels (`rad` is the corner's diameter)
    if liquid::fill(dc, r.left as f32, r.top as f32, w, h, rad.max(0) as f32 / 2.0, c, 1.0) {
        return;
    }
    let mut g: *mut GpGraphics = null_mut();
    if rad <= 0 || GdipCreateFromHDC(dc, &mut g) != 0 || g.is_null() {
        let b = CreateSolidBrush(c);
        if rad <= 0 {
            FillRect(dc, &r, b);
        } else {
            let (ob, op) = (SelectObject(dc, b), SelectObject(dc, GetStockObject(NULL_PEN)));
            RoundRect(dc, r.left, r.top, r.right + 1, r.bottom + 1, rad, rad);
            SelectObject(dc, ob);
            SelectObject(dc, op);
        }
        DeleteObject(b);
        return;
    }
    GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
    GdipSetPixelOffsetMode(g, PixelOffsetModeHalf); // pixel i spans [i, i+1): straight edges stay crisp
    let (x, y, d) = (r.left as f32, r.top as f32, (rad as f32).min(w).min(h));
    let mut path: *mut GpPath = null_mut();
    GdipCreatePath(FillModeAlternate, &mut path);
    GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
    GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
    GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
    GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
    GdipClosePathFigure(path);
    let mut br: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(0xFF00_0000 | (c & 255) << 16 | (c & 0xFF00) | (c >> 16 & 255), &mut br); // COLORREF -> ARGB
    GdipFillPath(g, br as *mut GpBrush, path);
    GdipDeleteBrush(br as *mut GpBrush);
    GdipDeletePath(path);
    GdipDeleteGraphics(g);
}

/// Bars lit at time `ms` while charging: 0, 1 … 4, over again.
fn charge_bars(ms: u64) -> i32 {
    (ms / CHARGE_STEP_MS % (CHARGE_BARS as u64 + 1)) as i32
}

/// The inside of the battery outlined by `b`: the level; while charging bars that fill up one by one, as on an old Nokia;
/// plugged in but not charging (full, or held by a charge limit), the level with a bolt.
pub(crate) static CHARGING: AtomicBool = AtomicBool::new(false); // BatteryFlag 8; plugged in alone is not charging
/// On while Windows' battery saver (or the "best power efficiency" power mode) is in force; read once a second with the
/// rest of the battery state (quick::energy_saver).
pub(crate) static SAVER: AtomicBool = AtomicBool::new(false);

/// The colour of the PC's battery: green while plugged in, red at 15 % or less, yellow with the power saver on, `normal`
/// otherwise. Charging and the low warning outrank the saver, as they do on Windows.
pub(crate) fn battery_color(pct: i32, ac: bool, saver: bool, normal: u32) -> u32 {
    if ac { GOOD } else if pct <= 15 { BAD } else if saver { WARN } else { normal }
}

pub(super) unsafe fn battery_level(dc: HDC, b: RECT, pct: i32, ac: bool, col: u32) {
    let (left, top, bottom, w) = (b.left + sc(2), b.top + sc(2), b.bottom - sc(2), b.right - b.left - sc(4));
    if ac && pct < 100 && CHARGING.load(Relaxed) {
        let gap = sc(1).max(1);
        for k in 0..charge_bars(now_ms()) {
            let (l, r) = (left + (w + gap) * k / CHARGE_BARS, left + (w + gap) * (k + 1) / CHARGE_BARS - gap);
            fill(dc, RECT { left: l, top, right: r, bottom }, col, sc(1));
        }
        return;
    }
    fill(dc, RECT { left, top, right: left + (w * pct / 100).max(sc(1)), bottom }, col, sc(2));
    if ac {
        bolt(dc, RECT { top: b.top - sc(4), bottom: b.bottom + sc(4), ..b });
    }
}

/// A solid charging bolt filling the height of `r`, centred; its border in the bar colour keeps it readable on the green fill.
pub(crate) unsafe fn bolt(dc: HDC, r: RECT) {
    use windows_sys::Win32::Graphics::Gdi as g;
    let (h, cx) = (r.bottom - r.top, (r.left + r.right) / 2);
    let w = h * 2 / 3;
    // corners in tenths of the bolt's box
    let pts = [(6, 0), (0, 6), (4, 6), (3, 10), (10, 4), (6, 4), (8, 0)].map(|(x, y)| POINT { x: cx - w / 2 + w * x / 10, y: r.top + h * y / 10 });
    let (pen, brush) = (g::CreatePen(g::PS_SOLID, sc(1).max(1), pal().bg), g::CreateSolidBrush(pal().text));
    let (op, ob) = (g::SelectObject(dc as _, pen), g::SelectObject(dc as _, brush));
    g::Polygon(dc as _, pts.as_ptr() as _, pts.len() as i32);
    g::SelectObject(dc as _, op);
    g::SelectObject(dc as _, ob);
    g::DeleteObject(pen);
    g::DeleteObject(brush);
}

pub(crate) unsafe fn text(dc: HDC, s: &str, r: RECT, c: u32, flags: u32) {
    winrust_common::dwrite::draw_text(dc, s, r, c, flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
}

/// Our own copy of the icon window `h` reports, else its program file's stock icon; null if it has neither. `last` (what
/// this window showed so far) is returned as it is while the window names the handle it was copied from.
pub(crate) unsafe fn window_icon(h: HWND, last: &AppIcon) -> AppIcon {
    // none for a handle the app has destroyed already: the next source
    let ours = |raw: usize| if last.copied_from(raw) { last.clone() } else { AppIcon::copy_of(raw as HICON) };
    for which in [1usize, 2, 0] {
        // ICON_BIG, ICON_SMALL2, ICON_SMALL
        let mut raw = 0usize;
        // Do not retry two more variants on a window that already failed to respond.
        if SendMessageTimeoutW(h, WM_GETICON, which, 0, SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT, 40, &mut raw) == 0 {
            if last.kind() == Kind::Window {
                return last.clone(); // busy: its class icon would say less than what it showed
            }
            break;
        }
        let ic = ours(raw);
        if !ic.is_null() {
            return ic;
        }
    }
    for class in [GCLP_HICON, GCLP_HICONSM] {
        let ic = ours(GetClassLongPtrW(h, class));
        if !ic.is_null() {
            return ic;
        }
    }
    file_icon(h)
}

unsafe fn file_icon(h: HWND) -> AppIcon {
    let exe = exe_of(h);
    if exe.is_empty() {
        return AppIcon::default();
    }
    cached_exe_icon(&format!("file:{exe}"), 0, || {
        let mut sfi: SHFILEINFOW = zeroed();
        SHGetFileInfoW(wide(&exe).as_ptr(), 0, &mut sfi, size_of::<SHFILEINFOW>() as u32, SHGFI_ICON | SHGFI_LARGEICON);
        sfi.hIcon
    })
    .with_kind(Kind::File)
}

/// Anchor the attention marker to the icon so it follows hover, press and DPI scaling.
pub(crate) unsafe fn task_icon(dc: HDC, icon: HICON, x: i32, y: i32, size: i32, attention: bool, wins: &[HWND]) {
    if size <= 0 {
        return;
    }
    // faint glyphs get a backing (#533); an icon that cannot be drawn is not left blank (#91)
    if !icon.is_null() && !icon_contrast::draw(dc, x, y, icon, size) {
        DrawIconEx(dc, x, y, AppIcon::generic().raw(), size, size, 0, null_mut(), DI_NORMAL);
    }
    let badge = overlay_for(wins);
    if !badge.is_null() {
        let d = (size * 3 / 5).max(1);
        DrawIconEx(dc, x + size - d, y + size - d, badge, d, d, 0, null_mut(), DI_NORMAL);
    } else if let Some(n) = discord_for(wins) {
        count_badge(dc, x, y, size, &discord::label(n));
    } else if attention {
        attention_dot(dc, x, y, size);
    }
}

pub(crate) unsafe fn tray_attention(dc: HDC, ix: usize, x: i32, y: i32, size: i32) {
    if flash_phase() && tray_flashing(ix) { attention_dot(dc, x, y, size); }
}

unsafe fn attention_dot(dc: HDC, x: i32, y: i32, size: i32) {
    if size >= 6 {
        let d = ((size * 2 + 2) / 5).max(5);
        let rim = (d / 8).max(1);
        // Let the dot overlap the corner slightly, within the button's side padding.
        let shift = ((d + 2) / 4).min(sc(3));
        let right = x + size + shift;
        let top = (y - shift).max(0);
        let r = RECT { left: right - d, top, right, bottom: top + d };
        fill(dc, r, pal().bg, d);
        fill(dc, RECT { left: r.left + rim, top: r.top + rim, right: r.right - rim, bottom: r.bottom - rim }, BAD, d - 2 * rim);
    }
}

pub(crate) fn mark_colors<T>(f: impl FnOnce(&mut HashMap<String, u32>) -> T) -> T {
    MARK_COLORS.with_borrow_mut(|m| f(m.get_or_insert_with(|| parse_mark_colors(&std::fs::read_to_string(appdata_file("topbar-app-colors.txt")).unwrap_or_default()))))
}

pub(crate) fn parse_mark_colors(s: &str) -> HashMap<String, u32> {
    s.lines().filter_map(|l| { let (k, v) = l.split_once('\t')?; Some((k.to_string(), u32::from_str_radix(v.trim(), 16).ok().filter(|&c| c <= 0xFF_FF_FF)?)) }).filter(|(k, _)| !k.is_empty()).collect()
}

pub(super) unsafe fn mark_color(wins: &[HWND]) -> Option<u32> {
    let exe = exe_of(*wins.first()?);
    mark_colors(|m| m.get(&exe).copied())
}

pub(crate) fn set_mark_color(exe: &str, c: Option<u32>) {
    mark_colors(|m| {
        match c { Some(c) => _ = m.insert(exe.to_string(), c), None => _ = m.remove(exe) }
        let _ = std::fs::write(appdata_file("topbar-app-colors.txt"), m.iter().map(|(k, v)| format!("{k}\t{v:06X}\n")).collect::<String>());
    });
    unsafe {
        InvalidateRect(BAR.load(Relaxed) as HWND, null(), 0);
        second::invalidate();
    }
}

/// The running-app mark in the chosen style (Settings: Running app mark). `r` is the default pill, `along` the button's
/// length along the bar. Returns false when nothing was drawn or the mark is not the pill (no second pill next to it).
pub(crate) unsafe fn app_mark(dc: HDC, mut r: RECT, along: i32, wins: &[HWND], col: u32, active: bool, vertical: bool) -> bool {
    let style = opt(Opt::IndicatorStyle);
    if style >= 3 || wins.is_empty() {
        return false;
    }
    let col = mark_color(wins).map_or(col, |c| if active { c } else { mix(pal().bg, c, 0.65) });
    if style != 0 {
        let len = if style == 1 { sc(if active { 6 } else { 4 }) } else { along - sc(10) }.max(1);
        if vertical { let m = (r.top + r.bottom) / 2; (r.top, r.bottom) = (m - len / 2, m - len / 2 + len) } else { let m = (r.left + r.right) / 2; (r.left, r.right) = (m - len / 2, m - len / 2 + len) }
    }
    fill(dc, r, col, sc(3));
    style == 0
}

/// A red pill with a number over the icon's top right corner.
unsafe fn count_badge(dc: HDC, x: i32, y: i32, size: i32, label: &str) {
    let h = sc(14).max(9);
    let w = (sc(7) * label.len() as i32 + sc(6)).max(h);
    let l = x + size - w / 2 - sc(2);
    let t = (y - h / 3).max(0);
    fill(dc, RECT { left: l - 1, top: t - 1, right: l + w + 1, bottom: t + h + 1 }, pal().bg, h + 2);
    fill(dc, RECT { left: l, top: t, right: l + w, bottom: t + h }, BAD, h);
    let font = CreateFontW(-sc(10).max(7), 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
    let prev = SelectObject(dc, font as HGDIOBJ);
    let old = GetTextColor(dc);
    text(dc, label, RECT { left: l, top: t, right: l + w, bottom: t + h }, 0xFF_FF_FF, DT_CENTER);
    SetTextColor(dc, old);
    SelectObject(dc, prev);
    DeleteObject(font as HGDIOBJ);
}
