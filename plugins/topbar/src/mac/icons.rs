//! topbar: macOS dock GDI+ icon bitmap cache and drawing.

use super::*;

const PIXEL_FORMAT_32BPP_ARGB: i32 = 0x0026_200A;

thread_local! {
    static BMPS: RefCell<HashMap<isize, (usize, Vec<u8>)>> = RefCell::new(HashMap::new()); // HICON -> GDI+ bitmap and its pixels
}

/// For legacy icons whose colour bitmap has no alpha channel, derive alpha from `mask`.
/// Never turn an all-zero bitmap paired with an all-zero mask (e.g. an all-transparent 32-bit
/// icon wrapped by `apps::item_icon`) into a solid opaque black square (#1033).
fn apply_legacy_mask(px: &mut [u8], mask: &[u8]) {
    if px.chunks_exact(4).any(|p| p[3] != 0) {
        return;
    }
    let has_rgb = px.chunks_exact(4).any(|p| (p[0] | p[1] | p[2]) != 0);
    let has_mask = mask.chunks_exact(4).any(|q| q[0] != 0);
    if !has_rgb && !has_mask {
        return;
    }
    for (p, q) in px.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
        p[3] = if q[0] == 0 { 255 } else { 0 };
    }
}

/// Reads `ic` into a GDI+ bitmap and keeps the pixels alive for it. The caller disposes the image.
unsafe fn load_bitmap(ic: HICON) -> Option<(*mut GpBitmap, Vec<u8>)> {
    let mut ii: ICONINFO = zeroed();
    if GetIconInfo(ic, &mut ii) == 0 {
        return None;
    }
    let mut bm: BITMAP = zeroed();
    let src = if ii.hbmColor.is_null() { ii.hbmMask } else { ii.hbmColor };
    GetObjectW(src, size_of::<BITMAP>() as i32, &mut bm as *mut _ as _);
    let (w, h) = (bm.bmWidth, if ii.hbmColor.is_null() { bm.bmHeight / 2 } else { bm.bmHeight });
    let mut out = None;
    if w > 0 && h > 0 && !ii.hbmColor.is_null() {
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: 0, ..zeroed() };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(null_mut());
        GetDIBits(dc, ii.hbmColor, 0, h as u32, px.as_mut_ptr() as _, &mut bi, DIB_RGB_COLORS);
        if !px.chunks(4).any(|p| p[3] != 0) {
            // an old icon without alpha: the mask says what is transparent
            let mut m = vec![0u8; (w * h * 4) as usize];
            GetDIBits(dc, ii.hbmMask, 0, h as u32, m.as_mut_ptr() as _, &mut bi, DIB_RGB_COLORS);
            apply_legacy_mask(&mut px, &m);
        }
        ReleaseDC(null_mut(), dc);
        let mut b: *mut GpBitmap = null_mut();
        if GdipCreateBitmapFromScan0(w, h, w * 4, PIXEL_FORMAT_32BPP_ARGB, px.as_mut_ptr(), &mut b) == 0 && !b.is_null() {
            out = Some((b, px));
        }
    }
    if !ii.hbmColor.is_null() {
        DeleteObject(ii.hbmColor);
    }
    if !ii.hbmMask.is_null() {
        DeleteObject(ii.hbmMask);
    }
    out
}

/// GDI+ bitmap of an icon with its alpha (GdipCreateBitmapFromHICON drops it), cached by handle.
unsafe fn bitmap_of(ic: HICON) -> *mut GpBitmap {
    if ic.is_null() {
        return null_mut();
    }
    if let Some(b) = BMPS.with_borrow(|m| m.get(&(ic as isize)).map(|b| b.0)) {
        return b as *mut GpBitmap;
    }
    let Some((b, px)) = load_bitmap(ic) else {
        return null_mut();
    };
    BMPS.with_borrow_mut(|m| {
        if m.len() > 400 {
            forget_icons_in(m);
        }
        m.insert(ic as isize, (b as usize, px));
    });
    b
}

unsafe fn forget_icons_in(m: &mut HashMap<isize, (usize, Vec<u8>)>) {
    for (b, _) in m.values() {
        GdipDisposeImage(*b as *mut GpImage);
    }
    m.clear();
}

/// Drops the cached bitmaps (the icons were loaded again: their handles may be reused).
pub(crate) unsafe fn forget_icons() {
    BMPS.with_borrow_mut(|m| forget_icons_in(m));
}

/// Drops the bitmaps of the icon handles `gone`, about to be destroyed.
pub(crate) unsafe fn forget_bitmaps(gone: &[usize]) {
    BMPS.with_borrow_mut(|m| {
        for ic in gone {
            if let Some((b, _)) = m.remove(&(*ic as isize)) {
                GdipDisposeImage(b as *mut GpImage);
            }
        }
    });
}

/// A GDI+ canvas over `dc`, smoothing on.
pub(crate) unsafe fn canvas(dc: HDC) -> *mut GpGraphics {
    let mut g: *mut GpGraphics = null_mut();
    if GdipCreateFromHDC(dc, &mut g) != 0 {
        return null_mut();
    }
    GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
    GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
    GdipSetPixelOffsetMode(g, PixelOffsetModeHighQuality);
    g
}

/// Draws bitmap `b` at (x, y) `s` px wide, smoothly scaled; `dark` 0..1 dims it (pressed).
unsafe fn draw_bitmap(dc: HDC, b: *mut GpBitmap, x: f32, y: f32, s: f32, dark: f32) -> bool {
    if b.is_null() {
        return false;
    }
    let g = canvas(dc);
    if g.is_null() {
        return false;
    }
    let (mut bw, mut bh) = (0u32, 0u32);
    windows_sys::Win32::Graphics::GdiPlus::GdipGetImageWidth(b as *mut GpImage, &mut bw);
    windows_sys::Win32::Graphics::GdiPlus::GdipGetImageHeight(b as *mut GpImage, &mut bh);
    if (s - bw as f32).abs() < 0.5 {
        // drawn at its own size: nothing to resample
        GdipSetInterpolationMode(g, windows_sys::Win32::Graphics::GdiPlus::InterpolationModeNearestNeighbor);
    }
    let mut attrs: *mut GpImageAttributes = null_mut();
    if dark > 0.01 {
        let k = 1.0 - 0.45 * dark.min(1.0);
        let mut m: ColorMatrix = zeroed();
        m.m[0] = k;
        m.m[6] = k;
        m.m[12] = k;
        m.m[18] = 1.0;
        m.m[24] = 1.0;
        GdipCreateImageAttributes(&mut attrs);
        GdipSetImageAttributesColorMatrix(attrs, ColorAdjustTypeDefault, 1, &m, null(), ColorMatrixFlagsDefault);
    }
    GdipDrawImageRectRect(g, b as *mut GpImage, x, y, s, s, 0.0, 0.0, bw as f32, bh as f32, UnitPixel, attrs, 0, null_mut());
    if !attrs.is_null() {
        GdipDisposeImageAttributes(attrs);
    }
    GdipDeleteGraphics(g);
    true
}

/// Draws `ic` at (x, y) `s` px wide, smoothly scaled; `dark` 0..1 dims it (pressed). Falls back to DrawIconEx. False when
/// neither could draw it.
pub(crate) unsafe fn draw_icon(dc: HDC, ic: HICON, x: f32, y: f32, s: f32, dark: f32) -> bool {
    let b = bitmap_of(ic);
    if !b.is_null() && draw_bitmap(dc, b, x, y, s, dark) {
        return true;
    }
    DrawIconEx(dc, x as i32, y as i32, ic, s as i32, s as i32, 0, null_mut(), DI_NORMAL) != 0
}

/// Draws `ic` smoothly at `s` px through a bitmap that is not kept in the handle-keyed cache: for icons that apps and
/// the tray replace and destroy (their handles may be reused). False when GDI+ could not read or draw the icon.
pub(crate) unsafe fn draw_icon_temp(dc: HDC, ic: HICON, x: f32, y: f32, s: f32) -> bool {
    if ic.is_null() {
        return false;
    }
    let Some((b, _px)) = load_bitmap(ic) else {
        return false;
    };
    let ok = draw_bitmap(dc, b, x, y, s, 0.0);
    GdipDisposeImage(b as *mut GpImage);
    ok
}

#[cfg(test)]
mod icon_mask_tests {
    use super::apply_legacy_mask;

    #[test]
    fn transparent_icon_with_zero_mask_does_not_become_black_square() {
        let mut px = [0u8; 8];
        let mask = [0u8; 8];
        apply_legacy_mask(&mut px, &mask);
        assert_eq!(px, [0u8; 8]);
    }

    #[test]
    fn legacy_mask_applies_when_rgb_or_mask_is_present() {
        // Black glyph with a real transparency mask: pixel 0 opaque, pixel 1 transparent.
        let mut glyph = [0u8; 8];
        let mask = [0, 0, 0, 0, 255, 255, 255, 0];
        apply_legacy_mask(&mut glyph, &mask);
        assert_eq!([glyph[3], glyph[7]], [255, 0]);

        // Opaque coloured RGB bitmap without alpha and all-zero mask becomes opaque.
        let mut color = [10, 20, 30, 0, 40, 50, 60, 0];
        apply_legacy_mask(&mut color, &[0u8; 8]);
        assert_eq!([color[3], color[7]], [255, 255]);

        // 32-bit ARGB icon with existing alpha is left untouched.
        let mut argb = [10, 20, 30, 128, 0, 0, 0, 0];
        apply_legacy_mask(&mut argb, &[0u8; 8]);
        assert_eq!([argb[3], argb[7]], [128, 0]);
    }
}
