//! topbar: pinned apps: load, pin, unpin, drop a file on the bar.
//! (split out of main.rs; shares its items through `super::*`).

use super::*;


mod load;
pub(crate) use load::{key_line, load_pins};
use load::{unpinned_file, real_dir};
#[cfg(test)]
use load::{order_rank, unique_by_key};
#[cfg(test)]
pub(crate) use load::load_pin_files;

pub(super) fn file_explorer_exe() -> String {
    expand_env(r"%windir%\explorer.exe").to_lowercase()
}

/// Keep the original pin matching for standalone installs that do not replace the Windows shell.
pub(super) fn as_pinned_exe(exe: &str, explorer: &str, explorer_pinned: bool) -> String {
    if explorer_pinned && exe.ends_with(r"\rust-explorer\rust-explorer.exe") { explorer.to_string() } else { exe.to_string() }
}

/// `...\app-1.0.9001\discord.exe` without the version folder: Squirrel apps (Discord, Slack...) move on every update.
pub(super) fn unversioned(exe: &str) -> String {
    exe.split('\\').filter(|p| !p.strip_prefix("app-").is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()))).collect::<Vec<_>>().join(r"\")
}

/// A window of `exe` (with AppUserModelID `id`) belongs to a pin of another exe (#198): the same AppUserModelID, a pin of
/// Squirrel's launcher (`Update.exe --processStart App.exe`) or of an older version folder. All lower-case but `args`.
pub(super) fn pin_of_other_exe(target: &str, args: &str, aumid: &str, exe: &str, id: &str) -> bool {
    if !aumid.is_empty() && aumid == id {
        return true;
    }
    let args = args.to_lowercase();
    if let (Some(dir), Some(at)) = (target.strip_suffix(r"\update.exe"), args.find("--processstart")) {
        let name = args[at + "--processstart".len()..].trim_start_matches(['=', ' ', '"']).split(['"', ' ']).next().unwrap_or("");
        return !name.is_empty() && exe.strip_prefix(dir).is_some_and(|r| r.starts_with('\\') && r.rsplit('\\').next() == Some(name));
    }
    !exe.is_empty() && unversioned(target) == unversioned(exe)
}

pub(super) fn pin_dir() -> PathBuf {
    appdata_file(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar")
}

pub(super) fn set_manager_unpinned(unpin: bool) -> bool {
    let file = unpinned_file();
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    if text.lines().any(|l| l == file_manager::UNPINNED) == unpin {
        return false;
    }
    let mut text: String = text.lines().filter(|l| *l != file_manager::UNPINNED).map(|l| format!("{l}\n")).collect();
    if unpin { text.push_str(file_manager::UNPINNED); text.push('\n'); }
    std::fs::create_dir_all(appdata_file("topbar-taskband")).is_ok() && std::fs::write(file, text).is_ok()
}

pub(super) unsafe fn unpin(i: usize) {
    let Some(p) = PINS.with_borrow_mut(|p| (i < p.len()).then(|| p.remove(i))) else { return };
    if p.file_manager {
        // Leave the original shortcuts usable in Windows and if replacement is disabled.
        if !set_manager_unpinned(true) { PINS.with_borrow_mut(|pins| pins.insert(i, p)); }
        return;
    }
    let n = p.lnk.iter().position(|&c| c == 0).unwrap_or(p.lnk.len());
    // remembered, or the next start would bring it back from the Windows taskbar's list
    let key = pin_key(&p.lnk);
    if !key.0.is_empty() {
        let mut t = std::fs::read_to_string(unpinned_file()).unwrap_or_default();
        t.push_str(&key_line(&key));
        t.push('\n');
        let _ = std::fs::create_dir_all(appdata_file("topbar-taskband"));
        let _ = std::fs::write(unpinned_file(), t);
    }
    let lnk = PathBuf::from(String::from_utf16_lossy(&p.lnk[..n]));
    if lnk.parent().is_some_and(real_dir) {
        let _ = std::fs::remove_file(lnk);
    }
}

/// Arguments of a shortcut ("" if none).
pub(super) unsafe fn lnk_args(lnk: &[u16]) -> String {
    (|| -> Option<String> {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        sl.cast::<IPersistFile>().ok()?.Load(PCWSTR(lnk.as_ptr()), STGM(0)).ok()?;
        let mut b = [0u16; 2048];
        sl.GetArguments(&mut b).ok()?;
        Some(wstr_of(&b))
    })()
    .unwrap_or_default()
}

/// What a running process was started with, minus the exe (e.g. `--profile-directory="Profile 2"`).
pub(super) fn proc_args(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    // the PEB first (microseconds); WMI only for a process that cannot be opened for reading
    let cl = winrust_common::proc::cmdline(pid).or_else(|| wmi::string(r"root\cimv2", &format!("SELECT CommandLine FROM Win32_Process WHERE ProcessId={pid}"), "CommandLine"));
    let cl = cl.map(|c| c.trim().to_string()).unwrap_or_default();
    let rest = match cl.strip_prefix('"') {
        Some(r) => r.split_once('"').map_or("", |x| x.1),
        None => cl.split_once(' ').map_or("", |x| x.1),
    };
    rest.trim().to_string()
}

/// Pins an app: a shortcut to its exe (with `args`) in the folder where Windows keeps taskbar pins.
/// A dropped .lnk is copied as it is, so its arguments (browser profile) and icon stay. Already pinned (same target and
/// arguments) = nothing.
pub(super) unsafe fn pin_exe(path: &str, args: &str) {
    let mut is_lnk = path.to_lowercase().ends_with(".lnk");
    // targets are compared with exe_of(), which is lower-case
    let mut exe = if is_lnk { lnk_target(&wide(path)) } else { path.to_lowercase() };
    let args = if is_lnk { lnk_args(&wide(path)) } else { args.to_string() };
    let manager = file_manager::replacement().filter(|rx| {
        let lnk = is_lnk.then(|| wide(path));
        let aumid = lnk.as_deref().map_or_else(String::new, |lnk| lnk_aumid(lnk));
        file_manager::is_alias(lnk.as_deref(), &exe, &args, &aumid, rx)
    });
    if let Some(rx) = &manager {
        if set_manager_unpinned(false) { load_pins(); }
        if PINS.with_borrow(|p| p.iter().any(|p| p.file_manager)) { return; }
        exe = rx.to_string_lossy().to_lowercase();
        is_lnk = false;
    }
    let exe = exe.as_str();
    if exe.is_empty() || PINS.with_borrow(|p| p.iter().any(|p| p.target == exe && p.args == args)) {
        return;
    }
    let stem = std::path::Path::new(if is_lnk { path } else { exe }).file_stem().unwrap_or_default().to_string_lossy().to_string();
    let name: String = stem.chars().enumerate().map(|(i, c)| if i == 0 { c.to_ascii_uppercase() } else { c }).collect();
    let _ = std::fs::create_dir_all(pin_dir());
    // a free name: two pins of one exe with different arguments (two browser profiles) must not overwrite each other
    let Some(file) = (1..).map(|n| pin_dir().join(if n == 1 { format!("{name}.lnk") } else { format!("{name} ({n}).lnk") })).find(|p| !p.exists()) else { return };
    let lnk = wide(&file.to_string_lossy());
    let ok = if is_lnk && std::fs::copy(path, &file).is_ok() {
        Some(())
    } else {
        (|| -> Option<()> {
            let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            sl.SetPath(PCWSTR(wide(exe).as_ptr())).ok()?;
            if !args.is_empty() {
                sl.SetArguments(PCWSTR(wide(&args).as_ptr())).ok()?;
            }
            sl.cast::<IPersistFile>().ok()?.Save(PCWSTR(lnk.as_ptr()), true).ok()
        })()
    };
    if ok.is_some() {
        // pinned again: no longer on the unpinned list
        let line = key_line(&(exe.to_string(), args.to_lowercase()));
        if let Ok(t) = std::fs::read_to_string(unpinned_file()) {
            let _ = std::fs::write(unpinned_file(), t.lines().filter(|l| *l != line).map(|l| format!("{l}\n")).collect::<String>());
        }
        let icon = AppIcon::own(lnk_icon(&lnk, exe), Kind::App);
        PINS.with_borrow_mut(|p| p.push(Pin { lnk, target: exe.to_string(), args, aumid: String::new(), icon, file_manager: manager.is_some() }));
    }
}

/// The primary bar uses its own layout to resolve the client point of a WM_DROPFILES drop.
pub(super) unsafe fn on_drop(hwnd: HWND, hd: HDROP) {
    let mut pt: POINT = zeroed();
    DragQueryPoint(hd, &mut pt);
    let files = dropped_files(hd);
    DragFinish(hd);
    drop_files(hwnd, hit(hwnd, pt.x, pt.y), files);
}

/// The paths in a CF_HDROP block (which stays the caller's).
pub(super) unsafe fn dropped_files(hd: HDROP) -> Vec<String> {
    let n = DragQueryFileW(hd, u32::MAX, null_mut(), 0);
    (0..n)
        .map(|i| {
            let len = DragQueryFileW(hd, i, null_mut(), 0) as usize;
            let mut b = vec![0u16; len + 1];
            DragQueryFileW(hd, i, b.as_mut_ptr(), b.len() as u32);
            String::from_utf16_lossy(&b[..len])
        })
        .collect()
}

/// The program the app button `h` stands for and the arguments its shortcut passes, and whether it is the file manager's:
/// a pin's target, or the exe of the button's window. None for anything that is not an app button.
fn button_app(h: i32) -> Option<(String, String, bool)> {
    if h < 1 {
        return None;
    }
    let (pin, window) = BTNS.with_borrow(|b| b.get(h as usize).map(|btn| (btn.pin, btn.wins.first().copied())))?;
    if let Some(i) = pin {
        let (lnk, args, manager) = PINS.with_borrow(|p| p.get(i).map(|p| (p.lnk.clone(), p.args.clone(), p.file_manager)))?;
        // Never launch the icon provider of a namespace shortcut. Release both borrows before calling COM.
        let exe = if manager { String::new() } else { unsafe { file_manager::link_path(&lnk) }.unwrap_or_default() };
        return Some((exe, args, manager));
    }
    window.map(|w| (unsafe { exe_of(w) }, String::new(), false))
}

/// `files` dropped on the button `h` of the bar `hwnd` (that bar's hit test): Start adds them to Start, an app's button has
/// the app open them (like Windows' own taskbar), anywhere else pins.
pub(super) unsafe fn drop_files(hwnd: HWND, h: i32, files: Vec<String>) {
    if hwnd == BAR.load(Relaxed) as HWND {
        press(if h == NONE { 0 } else { h });
    }
    if h == 0 {
        let added: Vec<&String> = files.iter().filter(|f| fly::start_pin(f)).collect();
        let name = |p: &str| std::path::Path::new(p).file_stem().unwrap_or_default().to_string_lossy().to_string();
        if !fly::is_open(fly::Kind::Start) {
            fly::toggle(fly::Kind::Start);
        }
        fly::note(&match added.len() {
            0 => t!("Already in Start", "Already in Start", tw: "已釘選到「開始」", uk: "Уже в Пуску").to_string(),
            1 => tf!("Added to Start: {}", "Added to Start: {}", tw: "已將「{}」釘選到「開始」", uk: "Додано до Пуску: {}", name(added[0])),
            n => tf!("Added {n} items to Start", "Added {n} items to Start", tw: "已將 {n} 個項目釘選到「開始」", uk: "Додано елементів до Пуску: {n}"),
        });
    } else if let Some((exe, args, manager)) = button_app(h) {
        // the app that starts from here must be allowed to come to the front, the bar never holds the foreground
        AllowSetForegroundWindow(u32::MAX); // ASFW_ANY
        match dropopen::plan(&exe, manager) {
            dropopen::Plan::Open => {
                winrust_common::launch::open_files_with(&exe, &args, &files);
            }
            dropopen::Plan::Folders => files.iter().filter(|f| std::path::Path::new(f).is_dir()).for_each(|f| activate::open(&wide(f))),
            dropopen::Plan::Nothing => {}
        }
    } else if h < 1 {
        files.iter().for_each(|f| pin_exe(f, ""));
        refresh_buttons();
    }
    InvalidateRect(hwnd, null(), 0);
}


#[cfg(test)]
mod tests {
    use super::{order_rank, unique_by_key};
    use std::path::PathBuf;

    #[test]
    fn a_renamed_shortcut_keeps_its_place() {
        let order = vec![r"c:\apps\chrome.exe|".to_string(), "opencode.lnk".to_string()];
        // the key matches even when the .lnk is now called "Chrome (2).lnk"
        assert_eq!(order_rank(&order, &(r"c:\apps\chrome.exe".into(), String::new()), "Chrome (2).lnk"), 0);
        // the old file-name format still works
        assert_eq!(order_rank(&order, &(r"c:\apps\oc.exe".into(), String::new()), "OpenCode.lnk"), 1);
        // unlisted pins go after the listed ones
        assert_eq!(order_rank(&order, &(r"c:\apps\x.exe".into(), String::new()), "x.lnk"), usize::MAX);
    }

    #[test]
    fn a_second_shortcut_for_one_app_is_dropped() {
        // this machine's TaskBar folder had discord.lnk and discord (2).lnk for one exe; pins.log listed it twice
        let mut files = vec![PathBuf::from(r"C:\p\discord.lnk"), PathBuf::from(r"C:\p\discord (2).lnk"), PathBuf::from(r"C:\p\chrome.lnk")];
        unique_by_key(&mut files, |f| {
            let n = f.file_name().unwrap().to_string_lossy();
            (n.trim_end_matches(" (2).lnk").trim_end_matches(".lnk").to_string(), String::new())
        });
        assert_eq!(files, [PathBuf::from(r"C:\p\discord.lnk"), PathBuf::from(r"C:\p\chrome.lnk")], "the first (most used) one stays");
    }

    #[test]
    fn pins_without_a_key_are_all_kept() {
        let mut files = vec![1, 2];
        unique_by_key(&mut files, |_| (String::new(), String::new()));
        assert_eq!(files, [1, 2]);
    }
}
