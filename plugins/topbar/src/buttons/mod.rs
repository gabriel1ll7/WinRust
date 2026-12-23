//! topbar: the window list, the buttons, their order, layout and hit testing.
//! (split out of main.rs; shares its items through `super::*`).

use super::*;

pub(super) static SHELL_EXPLORER: AtomicBool = AtomicBool::new(true); // Explorer is the shell, even without a taskbar of its own
thread_local! {
    pub(super) static TICK: Cell<u32> = const { Cell::new(0) };
    // by hwnd, one entry for each icon size asked for: the AUMID is a COM call and a host app's icon up to three 40 ms
    // WM_GETICON round trips, too much for every refresh; re-read after META_TTL (apps set both shortly after start)
    pub(super) static META: RefCell<HashMap<usize, Vec<Meta>>> = RefCell::new(HashMap::new());
}

/// What a window said about itself.
pub(crate) struct Meta {
    pub(crate) pid: u32,
    pub(crate) px: i32,
    pub(crate) at: u64, // when read
    pub(crate) aumid: String,
    pub(crate) icon: AppIcon,
}


mod build;
mod status;
mod drag;
mod layout;

pub(crate) use build::{refresh_buttons, in_seen_order, mon_id, primary_n};
#[cfg(test)]
pub(crate) use build::{by_monitor, fill_icon};
pub(crate) use status::{refresh, refresh_windows, refresh_status};
pub(crate) use status::{known_icon, win_meta};
#[cfg(test)]
pub(crate) use status::{announce_due, last_icon};
pub(crate) use drag::{slot_key, compute_widths, slide_x, button_key, key_for_button, save_button_order, reorder_buttons, drag_target};
#[cfg(test)]
pub(crate) use drag::{move_item, drag_slot};
pub(crate) use layout::{layout, hit};
#[cfg(test)]
use build::note_seen;

#[cfg(test)]
mod seen_tests {
    #[test]
    fn a_press_only_becomes_a_drag_after_leaving_its_button() {
        use super::{ButtonDrag, DragButton::Window, sc};
        let mut d = ButtonDrag { button: Window(1), press: Default::default(), new_instance: false, start_x: 0, start_y: 0, moved: false, grab: 0, cur_x: 0 };
        assert!(d.track(sc(6), 0, || Some(Window(1))).is_none()); // click with horizontal jitter (#1423)
        assert!(d.track(0, sc(6), || Some(Window(1))).is_none());
        assert!(d.track(sc(8), 0, || Some(Window(2))).is_some());
        assert!(d.track(0, 0, || Some(Window(1))).is_some()); // reordering can bring the pressed button back under the pointer
    }

    #[test]
    fn focusing_a_window_does_not_reorder_previews() {
        let mut seen = Vec::new();
        super::note_seen(&mut seen, &[3, 2, 1]);
        super::note_seen(&mut seen, &[1, 4, 3]); // 1 came to the front, 2 closed, 4 is new
        assert_eq!(seen, [1, 3, 4]);
    }
}
