//! topbar: programs, shortcuts, package ids and their icons.
//! (split out of main.rs; shares its items through `super::*`).

use super::*;

const MAX_AUMID_RETRIES: u8 = 3;
const ICON_RETRY_GAP: u64 = 2_000; // ms between two tries of an icon the shell did not have: never one try a repaint
const ICON_RETRY_LATER: u64 = 60_000; // and after MAX_AUMID_RETRIES of them, for a program file (its drive may come back)

thread_local! {
    pub(super) static EXE_CACHE: RefCell<HashMap<usize, (u32, String)>> = RefCell::new(HashMap::new()); // hwnd -> (pid, exe): refresh runs twice a second
    static EXE_ICONS: RefCell<HashMap<(String, i32), AppIcon>> = RefCell::new(HashMap::new()); // crisp icons of apps by (exe or app id, px): every monitor's scale has its own
    static ICON_FAILS: RefCell<HashMap<(String, i32), (u8, u64)>> = RefCell::new(HashMap::new()); // failed loads of those: (how many, when the last one was)
}


mod exe;
mod icons;
mod process;
mod win_icon;
mod msix;

pub(crate) use exe::{exe_of, exe_raw, collect, hidden_window_of, expand_env, lnk_path, read_link, lnk_target};
use exe::resolve_cmd;
pub(crate) use icons::{lnk_icon_at, lnk_icon, icon_px, labeled_icon_cap, item_icon, pin_icon, load_pin_icons, forget_spare_icons, reload_icons};
use icons::msix_exe_icon;
pub(crate) use process::{end_app};
pub(crate) use win_icon::{is_app_frame, win_icon, cached_exe_icon, store_frame_aumid, store_icon_at, proc_aumid};
pub(crate) use msix::{msix_family, fix_msix_pin, package_dir, pin_order_file, save_pin_order, pin_key, lnk_aumid, win_relaunch_icon, win_relaunch_name, relaunch_icon, win_aumid};
#[cfg(test)]
pub(crate) use exe::app_style;
#[cfg(test)]
use icons::{is_apps_folder};
#[cfg(test)]
use process::{may_sweep_descendants};
#[cfg(test)]
use win_icon::{cached_aumid_icon, cached_icon_with, own_app_id, retry_due, store_aumid};

#[cfg(test)]
mod tests {
    use super::*;

    /// A web app installed from a browser runs in the browser's exe but names the app: its button must not take the
    /// browser's icon (#684).
    #[test]
    fn an_installed_web_app_is_an_app_of_its_own() {
        assert!(own_app_id("chrome._crx_abcdef", "chrome"));
        assert!(own_app_id("brave.profile2", "brave"), "a second profile of one browser");
        assert!(own_app_id("chrome._crx_abcdef", ""), "a process with no app id still runs an app");
    }

    /// A Store app's window id is its process's: nothing of its own to resolve.
    #[test]
    fn a_window_named_like_its_process_is_the_process() {
        assert!(!own_app_id("microsoft.windowscalculator_8wekyb3d8bbwe!app", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"));
        assert!(!own_app_id("", "chrome"), "a window with no id has nothing to tell");
    }

    #[test]
    fn is_apps_folder_matches_case_insensitively() {
        assert!(is_apps_folder(r"shell:AppsFolder\Microsoft.MicrosoftStickyNotes_8wekyb3d8bbwe!App"));
        assert!(is_apps_folder(r"SHELL:APPSFOLDER\app"));
        assert!(!is_apps_folder(r"C:\Windows\notepad.exe"));
        assert!(!is_apps_folder(r"shell:AppsFolder"));
        assert!(!is_apps_folder(r"C:\Users\日本語フォルダ\app.exe"));
    }

    #[test]
    fn store_aumid_falls_back_to_window_id() {
        assert_eq!(store_aumid("Microsoft.MicrosoftStickyNotes_8wekyb3d8bbwe!App", "fallback"), Some("Microsoft.MicrosoftStickyNotes_8wekyb3d8bbwe!App"));
        assert_eq!(store_aumid("", "microsoft.microsoftstickynotes_8wekyb3d8bbwe!app"), Some("microsoft.microsoftstickynotes_8wekyb3d8bbwe!app"));
        assert_eq!(store_aumid("", ""), None);
    }

    #[test]
    fn is_app_frame_requires_path_separator() {
        assert!(is_app_frame(r"c:\windows\system32\applicationframehost.exe"));
        assert!(!is_app_frame("applicationframehost.exe"));
        assert!(!is_app_frame(r"c:\apps\myapplicationframehost.exe"));
    }

    #[test]
    fn cached_aumid_icon_retries_up_to_limit_per_size_and_caches_non_null() {
        let key = "test:sticky-notes-icon";
        let now = Cell::new(100_000u64);
        let clock = || now.get();
        let mut calls = 0;
        let first = unsafe { cached_aumid_icon(key, 24, clock, || { calls += 1; null_mut() }) };
        assert!(first.is_null());
        assert_eq!(calls, 1);
        assert!(unsafe { cached_aumid_icon(key, 24, clock, || { calls += 1; null_mut() }) }.is_null());
        assert_eq!(calls, 1, "a repaint right after does not ask the shell again");

        now.set(now.get() + ICON_RETRY_GAP);
        let fake = unsafe { CopyIcon(LoadIconW(null_mut(), IDI_APPLICATION)) };
        let second = unsafe { cached_aumid_icon(key, 24, clock, || { calls += 1; fake }) };
        assert_eq!(second.raw(), fake);
        assert_eq!(calls, 2, "a transient null must retry");

        let third = unsafe { cached_aumid_icon(key, 24, clock, || { calls += 1; null_mut() }) };
        assert_eq!(third.raw(), fake);
        assert_eq!(calls, 2, "a loaded icon should be served from cache");

        let fail_key = "test:sticky-notes-fail-cap";
        let mut fail_calls = 0;
        for _ in 0..(MAX_AUMID_RETRIES + 2) {
            now.set(now.get() + ICON_RETRY_LATER);
            assert!(unsafe { cached_aumid_icon(fail_key, 24, clock, || { fail_calls += 1; null_mut() }) }.is_null());
        }
        assert_eq!(fail_calls, MAX_AUMID_RETRIES as usize, "persistent failures must stop retrying after the cap");
        let mut other_scale_calls = 0;
        assert!(unsafe { cached_aumid_icon(fail_key, 36, clock, || { other_scale_calls += 1; null_mut() }) }.is_null());
        assert_eq!(other_scale_calls, 1, "failures at one icon size must not lock out another size");
    }

    #[test]
    fn a_program_icon_that_failed_is_asked_for_again_later() {
        let later = Some(ICON_RETRY_LATER);
        assert!(retry_due(0, 0, later));
        assert!(!retry_due(1, ICON_RETRY_GAP - 1, later) && retry_due(1, ICON_RETRY_GAP, later));
        assert!(!retry_due(MAX_AUMID_RETRIES, ICON_RETRY_LATER - 1, later) && retry_due(MAX_AUMID_RETRIES, ICON_RETRY_LATER, later));
        assert!(!retry_due(MAX_AUMID_RETRIES, u64::MAX, None));
    }

    #[test]
    fn a_pin_keeps_its_icon_when_the_shell_fails_and_takes_a_new_one_when_it_recovers() {
        let pin = |lnk: &str, icon| Pin { lnk: wide(lnk), target: String::new(), args: String::new(), aumid: String::new(), icon, file_manager: false };
        let key = |lnk: &str| (format!("pin:{lnk}|"), icon_px());
        let made = || AppIcon::own(unsafe { CopyIcon(LoadIconW(null_mut(), IDI_APPLICATION)) }, Kind::App);
        let (old, new) = (made(), made());
        PINS.set(vec![pin("test:a.lnk", old.clone()), pin("test:b.lnk", AppIcon::default())]);
        for lnk in ["test:a.lnk", "test:b.lnk"] {
            ICON_FAILS.with_borrow_mut(|m| m.insert(key(lnk), (1, u64::MAX))); // just failed: the shell is not asked
        }
        let shown = || PINS.with_borrow(|p| p.iter().map(|p| p.icon.raw()).collect::<Vec<_>>());
        unsafe { load_pin_icons(true) };
        assert_eq!(shown(), [old.raw(), null_mut()]);
        EXE_ICONS.with_borrow_mut(|m| m.extend(["test:a.lnk", "test:b.lnk"].map(|l| (key(l), new.clone()))));
        unsafe { load_pin_icons(false) };
        assert_eq!(shown(), [old.raw(), new.raw()], "only the missing one is looked up on a refresh");
        unsafe { load_pin_icons(true) };
        assert_eq!(shown(), [new.raw(), new.raw()]);
        PINS.take();
    }

    #[test]
    fn a_display_change_drops_only_the_cached_icons_nothing_shows() {
        let made = || AppIcon::own(unsafe { CopyIcon(LoadIconW(null_mut(), IDI_APPLICATION)) }, Kind::Exe);
        let shown = made();
        let key = |name: &str, px| (name.to_string(), px);
        EXE_ICONS.with_borrow_mut(|m| m.extend([(key("test:shown", 24), shown.clone()), (key("test:shown", 42), made())]));
        ICON_FAILS.with_borrow_mut(|m| m.insert(key("test:failed", 42), (MAX_AUMID_RETRIES, 0)));
        forget_spare_icons();
        assert_eq!(EXE_ICONS.with_borrow(|m| m.keys().cloned().collect::<Vec<_>>()), [key("test:shown", 24)]);
        assert!(ICON_FAILS.with_borrow(|m| m.is_empty()));
    }

    #[test]
    fn shell_and_file_manager_roots_skip_descendant_sweep() {
        assert!(!may_sweep_descendants(r"c:\windows\explorer.exe", false));
        assert!(!may_sweep_descendants(r"c:\program files\winrust\rust-explorer.exe", false));
        assert!(!may_sweep_descendants(r"c:\custom\shell.exe", true));
        assert!(may_sweep_descendants(r"c:\program files\google\chrome\application\chrome.exe", false));
        assert!(may_sweep_descendants(r"c:\windows\system32\notepad.exe", false));
        assert!(may_sweep_descendants(r"c:\users\dev\appdata\local\programs\microsoft vs code\code.exe", false));
    }

    #[test]
    fn exe_icon_cache_releases_borrow_across_reentrant_load() {
        let cache = RefCell::new(HashMap::<String, std::rc::Rc<usize>>::new());
        let load = |key: &str, v: usize| cached_icon_with(&cache, &key.to_string(), || Some(std::rc::Rc::new(v)));
        let duplicate = std::rc::Rc::new(11);
        let got = cached_icon_with(&cache, &"a.exe".to_string(), || {
            assert_eq!(load("b.exe", 20).as_deref(), Some(&20));
            assert_eq!(load("a.exe", 10).as_deref(), Some(&10));
            Some(duplicate.clone())
        });
        assert_eq!(got.as_deref(), Some(&10));
        assert_eq!(std::rc::Rc::strong_count(&duplicate), 1, "the duplicate is dropped");
        assert_eq!(cache.borrow().get("a.exe").map(|v| **v), Some(10));
        assert_eq!(cache.borrow().get("b.exe").map(|v| **v), Some(20));
        assert!(cached_icon_with(&cache, &"c.exe".to_string(), || None).is_none());
        assert!(!cache.borrow().contains_key("c.exe"), "a failure is not kept");
    }
}
