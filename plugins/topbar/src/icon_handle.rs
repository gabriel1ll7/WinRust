//! Icons the bar keeps for its buttons. A window's own HICON belongs to its app, which may destroy or replace it at any
//! moment (a move to a monitor with another scale does), so the bar only ever holds copies of its own, counted by reference.
use super::*;
use std::rc::Rc;

/// Where an icon came from, worst first: a later look at the same window must not trade a better one for a stand-in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    #[default]
    None,
    Generic, // Windows' blank "application" picture
    File,    // the program file's stock 32 px icon, for a window that reported none
    Window,  // what the window itself reported
    Exe,     // the program's own, at the bar's size
    App,     // the app the window or the pin names, at the bar's size
}

struct Handle {
    icon: HICON,
    source: usize, // the window's handle this was copied from, 0 = none
    owned: bool,
}

thread_local! {
    static RELEASED: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) }; // no longer shown, destroyed by `sweep`
}

impl Drop for Handle {
    fn drop(&mut self) {
        if self.owned {
            // not destroyed here: this can run anywhere, while a cache keyed by the handle is borrowed or a menu fades out
            let _ = RELEASED.try_with(|r| r.borrow_mut().push(self.icon as usize));
        }
    }
}

/// An icon that stays valid for as long as any clone of it lives. Default: no icon.
#[derive(Clone, Default)]
pub(super) struct AppIcon {
    handle: Option<Rc<Handle>>,
    kind: Kind,
}

impl AppIcon {
    fn new(icon: HICON, source: usize, owned: bool, kind: Kind) -> Self {
        if icon.is_null() {
            return Self::default();
        }
        Self { handle: Some(Rc::new(Handle { icon, source, owned })), kind }
    }

    /// Takes over a handle made for the caller.
    pub(super) fn own(icon: HICON, kind: Kind) -> Self {
        Self::new(icon, 0, true, kind)
    }

    /// Copies a handle that belongs to a window: no icon when that one is already gone.
    pub(super) unsafe fn copy_of(raw: HICON) -> Self {
        Self::new(if raw.is_null() { raw } else { CopyIcon(raw) }, raw as usize, true, Kind::Window)
    }

    /// Windows' own shared picture, never destroyed.
    pub(super) fn generic() -> Self {
        Self::new(unsafe { LoadIconW(null_mut(), IDI_APPLICATION) }, 0, false, Kind::Generic)
    }

    pub(super) fn with_kind(self, kind: Kind) -> Self {
        if self.is_null() { self } else { Self { kind, ..self } }
    }

    pub(super) fn copied_from(&self, raw: usize) -> bool {
        raw != 0 && self.handle.as_ref().is_some_and(|h| h.source == raw)
    }

    /// The handle, for drawing while this is alive.
    pub(super) fn raw(&self) -> HICON {
        self.handle.as_ref().map_or(null_mut(), |h| h.icon)
    }

    pub(super) fn is_null(&self) -> bool {
        self.handle.is_none()
    }

    /// Whether something besides this one keeps it.
    pub(super) fn is_shared(&self) -> bool {
        self.handle.as_ref().is_some_and(|h| Rc::strong_count(h) > 1)
    }

    pub(super) fn kind(&self) -> Kind {
        self.kind
    }
}

/// Destroys the icons nothing shows any more, with whatever was drawn from them: Windows gives their handles out again.
pub(super) unsafe fn sweep() {
    let gone = RELEASED.take();
    if gone.is_empty() {
        return;
    }
    icon_contrast::forget(&gone);
    mac::forget_bitmaps(&gone);
    for icon in gone {
        DestroyIcon(icon as HICON);
    }
}

/// Whether a window keeps the icon it has (`last`) over the one just found. `missed`: a better source was asked and
/// gave nothing this time (the shell is busy, the app is changing its icon), so a worse one says little.
pub(super) fn keep_last(last: Kind, new: Kind, missed: bool) -> bool {
    new < last && (missed || new <= Kind::File)
}

/// Whether an icon loaded at another monitor's scale is drawn there rather than the shared one: only a crisp one, and
/// never one that names the app less well.
pub(super) fn crisper(own: Kind, shared: Kind) -> bool {
    own >= Kind::Exe && own >= shared
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe fn alive(icon: HICON) -> bool {
        let mut info: ICONINFO = zeroed();
        if GetIconInfo(icon, &mut info) == 0 {
            return false;
        }
        DeleteObject(info.hbmColor);
        DeleteObject(info.hbmMask);
        true
    }

    unsafe fn made() -> HICON {
        CopyIcon(LoadIconW(null_mut(), IDI_APPLICATION))
    }

    unsafe fn window() -> HWND {
        CreateWindowExW(0, wide("STATIC").as_ptr(), null(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), null_mut(), null())
    }

    #[test]
    fn a_window_that_does_not_answer_keeps_the_icon_it_showed() {
        let (tx, rx) = std::sync::mpsc::channel::<usize>();
        let (done, wait) = std::sync::mpsc::channel::<()>();
        let busy = thread::spawn(move || unsafe {
            tx.send(window() as usize).unwrap();
            let _ = wait.recv(); // never looks at its messages
        });
        unsafe {
            let (w, raw) = (window(), made());
            SendMessageW(w, WM_SETICON, 1, raw as isize);
            let shown = window_icon(w, &AppIcon::default());
            assert!(shown.kind() == Kind::Window && shown.copied_from(raw as usize));
            assert_eq!(window_icon(w, &shown).raw(), shown.raw(), "the same handle is not copied again");
            DestroyWindow(w);
            DestroyIcon(raw);
            assert_eq!(window_icon(rx.recv().unwrap() as HWND, &shown).raw(), shown.raw());
        }
        drop(done);
        busy.join().unwrap();
    }

    #[test]
    fn a_copy_outlives_the_windows_own_icon_and_goes_with_its_last_user() {
        unsafe {
            let raw = made();
            let first = AppIcon::copy_of(raw);
            assert!(!first.is_null() && first.raw() != raw && first.copied_from(raw as usize));
            DestroyIcon(raw); // the app replaced its icon
            let second = first.clone();
            let icon = first.raw();
            drop(first);
            sweep();
            assert!(alive(icon), "another button still shows it");
            drop(second);
            assert!(alive(icon), "kept until nothing can be drawing it");
            sweep();
            assert!(!alive(icon));
            sweep(); // nothing is destroyed twice
        }
    }

    #[test]
    fn a_dead_handle_gives_no_icon_and_the_shared_picture_is_never_destroyed() {
        unsafe {
            let raw = made();
            DestroyIcon(raw);
            let dead = AppIcon::copy_of(raw);
            assert!(dead.is_null() && dead.kind() == Kind::None && !dead.copied_from(0));
            assert_eq!(dead.with_kind(Kind::App).kind(), Kind::None);
            let shared = AppIcon::generic();
            let icon = shared.raw();
            drop(shared);
            sweep();
            assert!(alive(icon));
        }
    }

    #[test]
    fn a_stand_in_never_replaces_a_better_icon() {
        use Kind::*;
        assert!(keep_last(Window, Generic, false));
        assert!(keep_last(Window, File, false), "a window that did not answer in time");
        assert!(keep_last(App, Exe, true), "a web app does not become its browser because the shell failed once");
        assert!(!keep_last(App, Window, false), "the window stopped naming an icon: its own is right");
        assert!(!keep_last(Exe, Exe, true), "loaded again at a new size");
        assert!(!keep_last(Generic, Window, true));
        assert!(!keep_last(None, Generic, true), "nothing to keep");
    }

    #[test]
    fn another_scale_draws_only_a_crisp_icon_of_the_same_app() {
        use Kind::*;
        assert!(crisper(Exe, Exe) && crisper(App, Generic));
        assert!(!crisper(Exe, App) && !crisper(Generic, Exe) && !crisper(Window, Window) && !crisper(None, None));
    }
}
