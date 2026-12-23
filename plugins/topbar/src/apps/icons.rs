use super::*;

/// Like `lnk_icon`, but takes an explicit pixel size (safe from background threads) and only resolves `lnk_target`
/// via COM if `item_icon` returns null.
pub(crate) unsafe fn lnk_icon_at(lnk: &[u16], px: i32) -> HICON {
    let raw = wstr_of(lnk);
    let resolved = resolve_cmd(&raw);
    let ic = item_icon(&resolved, px);
    if !ic.is_null() {
        return ic;
    }
    if resolved != raw {
        let ic = item_icon(&raw, px);
        if !ic.is_null() {
            return ic;
        }
    }
    let target = lnk_target(lnk);
    let mut icon: HICON = null_mut();
    if !target.is_empty() {
        let ic = item_icon(&target, px);
        if !ic.is_null() {
            return ic;
        }
        ExtractIconExW(wide(&target).as_ptr(), 0, &mut icon, null_mut(), 1);
    }
    if icon.is_null() {
        let mut sfi: SHFILEINFOW = zeroed();
        SHGetFileInfoW(lnk.as_ptr(), 0, &mut sfi, size_of::<SHFILEINFOW>() as u32, SHGFI_ICON | SHGFI_LARGEICON);
        icon = sfi.hIcon;
    }
    icon
}

/// The target's own icon: SHGetFileInfo on the .lnk adds the shortcut arrow, so that is only the fallback.
pub(crate) unsafe fn lnk_icon(lnk: &[u16], target: &str) -> HICON {
    let ic = msix_exe_icon(target);
    if !ic.is_null() {
        return ic;
    }
    let ic = item_icon(&resolve_cmd(&wstr_of(lnk)), icon_px());
    if !ic.is_null() {
        return ic;
    }
    let mut icon: HICON = null_mut();
    if !target.is_empty() {
        let ic = item_icon(target, icon_px());
        if !ic.is_null() {
            return ic;
        }
        ExtractIconExW(wide(target).as_ptr(), 0, &mut icon, null_mut(), 1);
    }
    if icon.is_null() {
        let mut sfi: SHFILEINFOW = zeroed();
        SHGetFileInfoW(lnk.as_ptr(), 0, &mut sfi, size_of::<SHFILEINFOW>() as u32, SHGFI_ICON | SHGFI_LARGEICON);
        icon = sfi.hIcon;
    }
    icon
}

/// Icon of a Store (MSIX) app's exe, from its app id: the exe itself (WhatsApp.Root.exe) may embed none and the shell then
/// gives a blank one. Null if `exe` is not inside a package folder or no app id matches.
pub(super) unsafe fn msix_exe_icon(exe: &str) -> HICON {
    let Some((family, _)) = msix_family(exe) else { return null_mut() };
    let prefix = format!("{family}!");
    let Some(id) = fly::apps_folder().into_iter().map(|a| a.1).find(|id| id.to_lowercase().starts_with(&prefix)) else { return null_mut() };
    item_icon(&format!(r"shell:AppsFolder\{id}"), icon_px())
}

/// Size app icons are drawn at. Icons are loaded at exactly this size:
/// a 32 px icon stretched by DrawIconEx comes out jagged.
pub(crate) fn icon_px() -> i32 {
    if mac_dock() {
        return mac::icon_load_px();
    }
    // Auto follows the bar size the way Explorer's does: 16 / 24 / 32 px (#490). The general "Icons" percentage
    // scales the bar's other symbols, not these.
    sc(app_icon::logical(i18n::style::bar_size(), i18n::style::icon_size(), opt(Opt::AppIconPx)))
}

/// The largest icon a labeled button ("never combine") draws: 20 px unless the user chose an app icon size.
pub(crate) fn labeled_icon_cap() -> i32 {
    if opt(Opt::AppIconPx) == 0 { sc(if crate::win7() { 18 } else { 20 }) } else { icon_px() }
}

/// Whether `path` targets the shell AppsFolder namespace (`shell:AppsFolder\...`).
pub(super) fn is_apps_folder(path: &str) -> bool {
    path.get(..17).is_some_and(|p| p.eq_ignore_ascii_case(r"shell:appsfolder\"))
}

/// Icon of a file, shortcut (its target's icon, no arrow) or shell item ("shell:AppsFolder\<app id>") rendered by the
/// shell at exactly `px` pixels, the way Explorer gets its icons. Null if the shell has none.
pub(crate) unsafe fn item_icon(path: &str, px: i32) -> HICON {
    use windows::Win32::{
        Foundation::SIZE,
        UI::Shell::{IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT},
    };
    if px <= 0 {
        return null_mut();
    }
    let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide(path).as_ptr()), None) else { return null_mut() };
    let Ok(f) = item.cast::<IShellItemImageFactory>() else { return null_mut() };
    let size = SIZE { cx: px, cy: px };
    let img = f.GetImage(size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).or_else(|e| {
        if is_apps_folder(path) { f.GetImage(size, SIIGBF_RESIZETOFIT) } else { Err(e) }
    });
    let Ok(bmp) = img else { return null_mut() };
    let color = bmp.0 as HBITMAP;
    let mut bm: BITMAP = zeroed();
    let (mw, mh) = if GetObjectW(color as _, size_of::<BITMAP>() as i32, &mut bm as *mut _ as *mut _) != 0 && bm.bmWidth > 0 && bm.bmHeight > 0 {
        (bm.bmWidth, bm.bmHeight)
    } else {
        (px, px)
    };
    // An all-transparent/empty bitmap paired with an all-zero mask renders as a solid black square in
    // GDI+ (`mac::bitmap_of`); return null so callers fall back to the target or system icon (#1033).
    if let Some(byte_len) = (mw as usize).checked_mul(mh as usize).and_then(|n| n.checked_mul(4)) {
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: mw, biHeight: -mh, biPlanes: 1, biBitCount: 32, biCompression: 0, ..zeroed() };
        let mut argb = vec![0u8; byte_len];
        let dc = GetDC(null_mut());
        let got = if !dc.is_null() {
            let n = GetDIBits(dc, color, 0, mh as u32, argb.as_mut_ptr() as *mut _, &mut bi, DIB_RGB_COLORS);
            ReleaseDC(null_mut(), dc);
            n
        } else {
            0
        };
        if got > 0 && argb.iter().all(|&b| b == 0) {
            DeleteObject(color);
            return null_mut();
        }
    }
    let Some(len) = (mw as usize).div_ceil(16).checked_mul(2).and_then(|s| s.checked_mul(mh as usize)) else {
        DeleteObject(color);
        return null_mut();
    };
    let zeros = vec![0u8; len];
    let mask = CreateBitmap(mw, mh, 1, 1, zeros.as_ptr() as *const _); // match the actual colour bitmap dimensions
    if mask.is_null() {
        DeleteObject(color);
        return null_mut();
    }
    let ii = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
    let ic = CreateIconIndirect(&ii);
    DeleteObject(mask);
    DeleteObject(color);
    ic
}

/// The icon of a pin at this scale's size, cached. The pin of a file manager that replaces Explorer takes its icon from
/// that program, as `load_pins` does.
pub(crate) unsafe fn pin_icon(lnk: &[u16], target: &str, file_manager: bool) -> AppIcon {
    let program = if file_manager { wide(target) } else { Vec::new() };
    let lnk = if file_manager { &program[..] } else { lnk };
    cached_exe_icon(&format!("pin:{}|{target}", wstr_of(lnk)), icon_px(), || lnk_icon(lnk, target))
}

/// Loads the pins' icons: of `all` of them (the size changed) or those still missing. One the shell fails to give now
/// keeps what it has.
pub(crate) unsafe fn load_pin_icons(all: bool) {
    let want: Vec<(Vec<u16>, String, bool)> = PINS.with_borrow(|pins| pins.iter().filter(|p| all || p.icon.is_null()).map(|p| (p.lnk.clone(), p.target.clone(), p.file_manager)).collect());
    for (lnk, target, manager) in want {
        let icon = pin_icon(&lnk, &target, manager); // the shell may run our own messages here: PINS is not borrowed
        if icon.is_null() {
            continue;
        }
        PINS.with_borrow_mut(|pins| if let Some(p) = pins.iter_mut().find(|p| p.lnk == lnk && p.target == target) { p.icon = icon });
    }
}

/// Drops the cached icons nothing shows (of scales no monitor may have any more) and lets the failed ones be asked for again.
pub(crate) fn forget_spare_icons() {
    EXE_ICONS.with_borrow_mut(|m| m.retain(|_, ic| ic.is_shared()));
    ICON_FAILS.take();
}

/// Recreate cached app icons after the size changes so they remain crisp.
pub(crate) unsafe fn reload_icons() {
    EXE_ICONS.take();
    ICON_FAILS.take();
    load_pin_icons(true);
    // read again at once, but what each window shows now stays until there is something as good
    META.with_borrow_mut(|m| m.values_mut().flatten().for_each(|e| e.at = 0));
    // after the shell calls above, which can run our own paint messages: nothing drawn from the icons destroyed next stays
    mac::forget_icons();
    icon_contrast::clear_cache();
    fly::clear_icons();
    refresh_buttons();
}
