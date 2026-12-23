use super::*;

pub(super) fn foot_cover(dx: f32, dy: f32, foot: f32) -> f32 {
    ((dx * dx + dy * dy).sqrt() - foot + 0.5).clamp(0.0, 1.0)
}

/// Draws the notch into a bitmap of its own, kept in the state for update() to show.
pub(super) unsafe fn render(hwnd: HWND, apps: &[(AppIcon, bool)], words: &[(String, u32)], accent: u32, ink: u32) {
    let key = SCALE.get().to_bits();
    let font = ST.with_borrow_mut(|s| {
        if s.font.0.is_null() || s.font.1 != key {
            if !s.font.0.is_null() {
                DeleteObject(s.font.0);
            }
            s.font = (CreateFontW(-sc(12), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, wide(winrust_common::style::sans_face()).as_ptr()), key);
        }
        s.font.0
    });
    let screen = GetDC(null_mut());
    let dc = CreateCompatibleDC(screen);
    if dc.is_null() {
        if !screen.is_null() {
            ReleaseDC(null_mut(), screen);
        }
        return;
    }
    let widths: Vec<i32> = words.iter().map(|(w, _)| text_size(dc, font, w).0).collect();
    let tw = widths.iter().sum::<i32>() + (words.len() as i32 - 1).max(0) * sc(WORD_GAP);
    let n = apps.len() as i32;
    let icons = n * sc(ICON) + (n - 1).max(0) * sc(GAP);
    let rule = if n > 0 { sc(GAP) * 2 + sc(1).max(1) } else { 0 }; // a hairline between the apps and the time
    let (wi, vis) = (sc(PAD) * 2 + icons + rule + tw, sc(H));
    let rad = mac::radius(vis).clamp(sc(4), sc(11));
    let hi = vis + rad; // the lower corners lie under the screen's edge
    let (bmp, bits) = mac::dib(screen, wi, hi);
    if bmp.is_null() || bits.is_null() {
        if !bmp.is_null() {
            DeleteObject(bmp);
        }
        DeleteDC(dc);
        if !screen.is_null() {
            ReleaseDC(null_mut(), screen);
        }
        return;
    }
    let old = SelectObject(dc, bmp);

    // 1. the dock's glass, made for where the notch rests
    liquid::home(Some((crate::barmon::left() + (crate::barmon::width() - wi) / 2, crate::barmon::top() + crate::barmon::height() - vis)));
    liquid::base(hwnd, bits, wi, hi, rad, liquid::Mat::Bar, true);
    liquid::home(None);

    // 2. what stands on it
    {
        let _frame = liquid::frame(dc, bits, wi, hi);
        SetBkMode(dc, TRANSPARENT as i32);
        let mut x = sc(PAD);
        for (ic, front) in apps {
            if !ic.is_null() {
                mac::draw_icon(dc, ic.raw(), x as f32, sc(TOP) as f32, sc(ICON) as f32, 0.0);
            }
            if *front {
                let d = sc(5) as f32 / 2.0;
                liquid::fill(dc, x as f32 + (sc(ICON) as f32 - d) / 2.0, (sc(TOP) + sc(ICON)) as f32 + sc(1) as f32, d, d, d, accent, 1.0);
            }
            x += sc(ICON) + sc(GAP);
        }
        if n > 0 {
            liquid::fill(dc, x as f32, (sc(TOP) + sc(1)) as f32, sc(1).max(1) as f32, (sc(ICON) - sc(2)) as f32, 0.0, ink, 0.28);
            x += sc(1).max(1) + sc(GAP);
        }
        let old_font = SelectObject(dc, font);
        for ((word, colour), wd) in words.iter().zip(&widths) {
            text(dc, word, RECT { left: x, top: sc(TOP), right: wi, bottom: sc(TOP) + sc(ICON) }, *colour, DT_LEFT);
            x += wd + sc(WORD_GAP);
        }
        SelectObject(dc, old_font);
    }
    liquid::finish(hwnd, bits, wi, hi);
    let inner = std::slice::from_raw_parts(bits, (wi * hi) as usize);

    // 3. the part over the screen's edge, and a foot on each side: the glass's own colour beside it, row by row
    let foot = sc(FOOT);
    let w = wi + 2 * foot;
    let (obmp, obits) = mac::dib(screen, w, vis);
    ReleaseDC(null_mut(), screen);
    if obmp.is_null() || obits.is_null() {
        if !obmp.is_null() {
            DeleteObject(obmp);
        }
        SelectObject(dc, old);
        DeleteObject(bmp);
        DeleteDC(dc);
        return;
    }
    let px = std::slice::from_raw_parts_mut(obits, (w * vis) as usize);
    px.fill(0);
    for y in 0..vis {
        let row = &inner[(y * wi) as usize..((y + 1) * wi) as usize];
        px[(y * w + foot) as usize..(y * w + foot + wi) as usize].copy_from_slice(row);
        let fy = y - (vis - foot);
        if fy < 0 {
            continue;
        }
        for fx in 0..foot {
            let a = (foot_cover(fx as f32 + 0.5, fy as f32 + 0.5, foot as f32) * 255.0) as u32;
            let tone = |c: u32| a << 24 | ((c >> 16 & 255) * a / 255) << 16 | ((c >> 8 & 255) * a / 255) << 8 | ((c & 255) * a / 255);
            px[(y * w + fx) as usize] = tone(row[1]);
            px[(y * w + w - 1 - fx) as usize] = tone(row[(wi - 2) as usize]);
        }
    }
    SelectObject(dc, old);
    DeleteObject(bmp);
    let old_bmp = SelectObject(dc, obmp);
    ST.with_borrow_mut(|s| {
        if !s.dc.is_null() {
            if !s.old_bmp.is_null() {
                SelectObject(s.dc, s.old_bmp);
            }
            DeleteDC(s.dc);
            DeleteObject(s.bmp);
        }
        (s.dc, s.bmp, s.old_bmp, s.bits, s.w, s.h) = (dc, obmp, old_bmp, obits, w, vis);
    });
}

