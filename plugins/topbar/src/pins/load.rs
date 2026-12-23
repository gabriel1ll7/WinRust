use super::*;

pub(super) fn unpinned_file() -> PathBuf {
    appdata_file(r"topbar-taskband\unpinned.txt")
}

pub(crate) fn key_line(k: &(String, String)) -> String {
    format!("{}|{}", k.0, k.1)
}

/// Where a pin sits in the user's order: by its key first (a shortcut Windows renamed, recreated or duplicated keeps
/// its place after a restart), then by its file name (the format older versions wrote), else after everything listed.
pub(super) fn order_rank(order: &[String], key: &(String, String), file: &str) -> usize {
    if !key.0.is_empty() {
        if let Some(i) = order.iter().position(|l| l.eq_ignore_ascii_case(&key_line(key))) {
            return i;
        }
    }
    order.iter().position(|l| l.eq_ignore_ascii_case(file)).unwrap_or(usize::MAX)
}

/// One entry per app: the pin folder can hold a second shortcut for the same target ("discord (2).lnk" next to
/// "discord.lnk"), and each would otherwise become its own button. The first one (the order decides) stays.
pub(super) fn unique_by_key<T>(v: &mut Vec<T>, key_of: impl Fn(&T) -> (String, String)) {
    let mut seen = std::collections::HashSet::new();
    v.retain(|x| {
        let k = key_of(x);
        k.0.is_empty() || seen.insert(k) // no target and no app id: nothing says two such pins are one app
    });
}

/// The bar runs elevated and the folders under %APPDATA% are the user's to change: it deletes there only when no part
/// of the path below %APPDATA% is a junction or a symlink.
pub(super) fn real_dir(dir: &std::path::Path) -> bool {
    let Some(mut p) = std::env::var_os("APPDATA").map(PathBuf::from) else { return false };
    let Ok(rest) = dir.strip_prefix(&p) else { return false };
    rest.components().all(|c| {
        p.push(c);
        std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir())
    })
}

/// Windows keeps every taskbar pin, in order, as serialized shortcuts in `Taskband\FavoritesResolve` (also those with no
/// .lnk in the TaskBar folder: Steam, Chrome app shortcuts, #93). Each one is written out as a .lnk of our own, named by
/// target and arguments so the name stays the same between runs. Returns (key = target + args, file) in the taskbar's order.
unsafe fn taskband_links() -> Vec<((String, String), PathBuf)> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW};
    let mut n = 0u32;
    let (key, val) = (wide(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband"), wide("FavoritesResolve"));
    if RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), RRF_RT_REG_BINARY, null_mut(), null_mut(), &mut n) != 0 || n == 0 {
        return vec![];
    }
    let mut blob = vec![0u8; n as usize];
    if RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), RRF_RT_REG_BINARY, null_mut(), blob.as_mut_ptr().cast(), &mut n) != 0 {
        return vec![];
    }
    // every entry starts with the ShellLink header (size 0x4C + the shell link CLSID)
    const HEAD: [u8; 20] = [0x4C, 0, 0, 0, 0x01, 0x14, 0x02, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
    let starts: Vec<usize> = (0..blob.len().saturating_sub(HEAD.len())).filter(|&i| blob[i..i + HEAD.len()] == HEAD).collect();
    let dir = appdata_file("topbar-taskband");
    let _ = std::fs::create_dir_all(&dir);
    // copies from an earlier run: a pin removed in Windows since must not linger
    if !real_dir(&dir) {
        return vec![];
    }
    std::fs::read_dir(&dir).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk"))).for_each(|e| {
        let _ = std::fs::remove_file(e.path());
    });
    let tmp = dir.join("tmp.lnk");
    let gone: Vec<String> = std::fs::read_to_string(unpinned_file()).unwrap_or_default().lines().map(str::to_string).collect();
    let mut out = vec![];
    for (k, &a) in starts.iter().enumerate() {
        let b = starts.get(k + 1).copied().unwrap_or(blob.len());
        if std::fs::write(&tmp, &blob[a..b]).is_err() {
            continue;
        }
        let key = pin_key(&wide(&tmp.to_string_lossy()));
        if key.0.is_empty() || gone.contains(&key_line(&key)) {
            continue;
        }
        // most entries point at a .lnk (the pin's own in the TaskBar folder, or one in ImplicitAppShortcuts for a browser
        // profile): that file is the pin; one whose file is gone (File Explorer replaced by rust-explorer) is no pin at all.
        // The unpinned list holds the resolved key (unpin() reads it from that same file), so it is checked after resolving.
        if key.0.ends_with(".lnk") {
            let real = PathBuf::from(&key.0);
            // Windows still lists this pin but its file is gone (deleted by hand or a cleaner): bring back our last copy
            if !real.is_file() {
                if let Some(bk) = real.file_name().map(|n| appdata_file(r"topbar-taskband\backup").join(n)).filter(|b| b.is_file()) {
                    let _ = std::fs::copy(bk, &real);
                }
            }
            let rk = pin_key(&wide(&real.to_string_lossy()));
            if real.is_file() && !rk.0.is_empty() && !gone.contains(&key_line(&rk)) {
                out.push((rk, real));
            }
            continue;
        }
        // a readable, stable file name: the exe's name (or the app id's) plus a hash of the whole key
        let base = key.0.strip_prefix("aumid:").unwrap_or_else(|| std::path::Path::new(&key.0).file_stem().and_then(|s| s.to_str()).unwrap_or(""));
        let stem: String = base.chars().map(|c| if c.is_alphanumeric() || "._-".contains(c) { c } else { '_' }).take(40).collect();
        let h = key_line(&key).bytes().fold(5381u32, |h, c| h.wrapping_mul(33) ^ c as u32);
        let file = dir.join(format!("{stem}-{h:08x}.lnk"));
        if std::fs::copy(&tmp, &file).is_ok() {
            out.push((key, file));
        }
    }
    let _ = std::fs::remove_file(tmp);
    out
}

/// Pinned apps (the .lnk files Windows keeps for the taskbar) with their icons and target exe.
pub(crate) unsafe fn load_pins() {
    let Some(appdata) = std::env::var_os("APPDATA") else { return };
    let replacement = i18n::replacement_file_manager();
    file_manager::set_replacement(replacement.clone());
    let old = PINS.take();
    let dir = PathBuf::from(appdata).join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
    let mut files: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"))).collect();
    files.sort();
    // keep a copy of every pin shortcut, for taskband_links() to restore from (copies of pins removed in Windows are harmless: only a pin Windows still lists is restored)
    let bk = appdata_file(r"topbar-taskband\backup");
    let _ = std::fs::create_dir_all(&bk);
    for f in &files {
        if let Some(n) = f.file_name() {
            let _ = std::fs::copy(f, bk.join(n));
        }
    }
    files.sort_by_key(|f| std::cmp::Reverse(lnk_uses(f))); // most used first (stable: ties stay alphabetical)
    // Windows' pin folder can keep two shortcuts of one app ("discord.lnk" and "discord (2).lnk"): one button, not two
    let key_of = |f: &PathBuf| pin_key(&wide(&f.to_string_lossy()));
    unique_by_key(&mut files, key_of);
    // the Windows taskbar's own order (#90) and the pins that have no file in the folder (#93)
    let fav = taskband_links();
    let mut keys: Vec<_> = files.iter().map(key_of).collect();
    for (k, f) in &fav {
        if !keys.contains(k) {
            keys.push(k.clone());
            files.push(f.clone());
        }
    }
    let at: HashMap<PathBuf, usize> = files.iter().cloned().zip(&keys).map(|(f, k)| (f, fav.iter().position(|(fk, _)| fk == k).unwrap_or(usize::MAX))).collect();
    files.sort_by_key(|f| at[f]); // stable: pins the taskbar does not list keep the most-used order, after the listed ones
    // an order the user set (Move left / right) wins; pins not in it keep the order above, after the listed ones
    let order: Vec<String> = std::fs::read_to_string(pin_order_file()).unwrap_or_default().lines().map(|l| l.to_lowercase()).collect();
    files.sort_by_key(|f| order_rank(&order, &key_of(f), &f.file_name().unwrap_or_default().to_string_lossy()));
    let suppressed = std::fs::read_to_string(unpinned_file()).unwrap_or_default().lines().any(|s| s == file_manager::UNPINNED);
    let mut pins = load_pin_files(files, replacement.as_deref(), suppressed);
    for p in pins.iter_mut().filter(|p| p.icon.is_null()) {
        // the shell failed this time: the icon the same pin had stays
        if let Some(o) = old.iter().find(|o| o.lnk == p.lnk && o.target == p.target && o.file_manager == p.file_manager) {
            p.icon = o.icon.clone();
        }
    }
    PINS.set(pins);
    // topbar-taskband\pins.log: one line per pin, problems marked, so a blank icon or a dead pin shows up without looking at the bar
    let log: String = PINS.with_borrow(|p| p.iter().map(|x| format!("{}{} | {} {}\n", if x.icon.is_null() { "NO-ICON " } else { "" }, if !x.target.is_empty() && !std::path::Path::new(&x.target).exists() { "MISSING-TARGET" } else { "ok" }, x.target, x.args)).collect());
    let _ = std::fs::write(appdata_file(r"topbar-taskband\pins.log"), log);
    // once: a File Explorer pin for a new install, unless the user's original pin already fills that slot
    let marker = appdata_file("topbar-explorer-pin.txt");
    if let Some(rx) = i18n::file_manager().filter(|_| !marker.exists()) {
        if !suppressed && !PINS.with_borrow(|pins| pins.iter().any(|p| p.file_manager)) {
            pin_exe(&rx.to_string_lossy(), "");
        }
        let _ = std::fs::write(marker, "1");
    }
}

pub(crate) unsafe fn load_pin_files(files: Vec<PathBuf>, replacement: Option<&std::path::Path>, mut manager_seen: bool) -> Vec<Pin> {
    let mut pins = Vec::new();
    for f in files {
        let lnk = wide(&f.to_string_lossy());
        let target = lnk_target(&lnk);
        let args = lnk_args(&lnk);
        let aumid = lnk_aumid(&lnk).to_lowercase();
        if let Some(rx) = replacement.filter(|rx| file_manager::is_alias(Some(&lnk), &target, &args, &aumid, rx)) {
            if !manager_seen {
                let target = rx.to_string_lossy().into_owned();
                let icon = AppIcon::own(lnk_icon(&wide(&target), &target), Kind::App);
                pins.push(Pin { lnk, target: target.to_lowercase(), args, aumid, icon, file_manager: true });
                manager_seen = true;
            }
        } else {
            let target = fix_msix_pin(&lnk, &target).unwrap_or(target);
            let icon = AppIcon::own(lnk_icon(&lnk, &target), Kind::App);
            pins.push(Pin { lnk, target, args, aumid, icon, file_manager: false });
        }
    }
    pins
}

