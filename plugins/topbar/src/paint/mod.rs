//! topbar: drawing the bar.
//! (split out of main.rs; shares its items through `super::*`).

use super::*;

mod bar;
mod icons;
mod logo;
mod surface;
mod vertical;
#[cfg(test)]
mod paint_tests;

thread_local! {
    // the running-app mark's own colour per app, by exe path (lower case): "path\tRRGGBB" lines
    pub(super) static MARK_COLORS: RefCell<Option<HashMap<String, u32>>> = const { RefCell::new(None) };
    pub(super) static BG: Cell<(HDC, HBITMAP, u64)> = const { Cell::new((null_mut(), null_mut(), 0)) }; // cached background layer and its key
    static FRAME: Cell<surface::FrameBuf> = const { Cell::new(surface::FrameBuf::EMPTY) }; // reusable offscreen back buffer
}

pub(crate) use bar::paint;
pub(crate) use icons::{
    CHARGING, SAVER, app_mark, battery_color, fill, mark_colors, set_mark_color,
    task_icon, text, tray_attention, window_icon,
};
pub(crate) use logo::{navigation_px, start_logo};
pub(crate) use surface::{
    FrameBuf, aero_layer, back_buffer, background, bar_alpha, bar_btn_inset, bar_btn_rad,
    bar_compact_icon, bar_fonts, bar_label_pad, bar_mark_gap, frame_buffer, key_of, layer, present,
};
#[cfg(test)]
pub(crate) use icons::parse_mark_colors;
#[cfg(test)]
pub(crate) use surface::{bar_fonts_key, composite_pixel};
