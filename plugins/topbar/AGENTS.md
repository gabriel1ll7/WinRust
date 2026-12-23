# topbar

The taskbar replacement. `main.rs` declares modules, Win+X tables, and `main`, while `bar_state.rs`, `layout_state.rs`, `bar_proc.rs`, `bar_timer.rs`, `bar_input.rs`, `bar_click.rs`, and `startup.rs` hold the bar's core state, dispatch, and startup loop; `fly/mod.rs` is the flyouts (Start, Wi-Fi, volume, calendar). Do not start the bar to try a change unless asked: it hides the Windows taskbar. Test with `scripts\check.ps1 -p topbar`.

| File under `src/` | What |
|---|---|
| `activate/` | bringing a window to the front, opening and closing apps. |
| `alt_order.rs` | Alt+Tab order for the switcher |
| `anim.rs` | easing, hover and press animation, the bar sliding in and out. |
| `app_icon.rs` | The app-icon size rule, kept free of Windows calls so it can be tested on any host. |
| `appmenu/` | the right click menu of a button and moving the bar between monitors. |
| `apps/` | programs, shortcuts, package ids and their icons. |
| `bar_click.rs` | primary bar click dispatch. |
| `bar_input.rs` | mouse, wheel, button drag, and capture handlers for the main bar window. |
| `bar_proc.rs` | main bar window procedure (`wndproc`). |
| `bar_state.rs` | core bar constants, option table, and shared thread-local/atomic state. |
| `bar_timer.rs` | `WM_TIMER` dispatch for the main bar window. |
| `buttons/` | the window list, the buttons, their order, layout and hit testing. |
| `clip.rs` + `clip/` | Win+Shift+S: interactive snip overlay (`actions.rs`, `capture.rs`, `draw.rs`, `input.rs`, `paint_view.rs`, `wnd.rs`), Region/Window/Full, inline annotations (Pen/Box/Arrow/Blur), Pin, Edit, Save, Copy. Win+Shift+R opens it on Video: the selection is recorded by `rec.rs`. `topbar --clip [video]` opens it without a bar. |
| `clip/ui.rs` | Pure layout, hit-testing, and geometry for the snip overlay (host-tested). |
| `clock.rs` | clock texts, their settings, and the Discord badge. |
| `discord.rs` | Discord's unread count, read from its window title ("(3) Discord \| Friends"). Under Explorer the app's own ove |
| `emoji.rs` | Win+. / Win+; without Explorer (#581): borderless Windows 11 Fluent emoji & symbol picker. Captures the foregr |
| `emoji_data.rs` | Generated from Unicode emoji-test.txt (fully-qualified, base emojis). |
| `events.rs` | window events and the keyboard hook helpers. |
| `file_manager.rs` | The old File Explorer shortcut and the default Rust shortcut are aliases only while Rust Explorer handles fold |
| `fit.rs` | how long the bar must be to fit its buttons (pure, tested) |
| `fly/mod.rs` | Own flyouts instead of the stock Windows ones: Start, Wi-Fi, volume, battery, calendar (`state.rs`, `sync.rs`, `layout.rs`, `pos.rs`, `panel.rs`, `open.rs`, `actions.rs`, `actions_panel.rs`, `wnd.rs`, `wnd_mouse.rs`, `wnd_key.rs`). |
| `fly/appicons.rs` | loading icons of the Start list in the background. |
| `fly/calendar.rs` | the month grid and reminders. |
| `fly/draw.rs` | drawing the flyouts. |
| `fly/menus.rs` | context menus and the output device list. |
| `fly/radio/` | Wi-Fi networks, the radio and brightness. |
| `fly/start/` | Start: the app list, groups, search scoring and pins (`mod.rs`, `catalog.rs`, `favorites.rs`, `filter.rs`, `layout.rs`, `loader.rs`, `pins_io.rs`, `start_tests.rs`). |
| `fly/start_pins_ui/` | Start pinned-page layout, drag-and-drop, open group overlay, and inline group rename (`mod.rs`, `drag.rs`, `drag_drop.rs`, `group.rs`, `layout.rs`, `nav.rs`, `rename.rs`). |
| `fly/tiles.rs` | the quick settings tiles, sliders and the media card. |
| `fullscreen/` | getting out of the way of full screen windows. |
| `gesture.rs` | three-finger touchpad swipes: which gesture a stream of contacts is, and whether Windows' setting leaves it to the bar (pure, tested). |
| `geometry.rs` | where the bar and its parts go: sides, floating mode, DPI scaling and widths. |
| `grouping.rs` | Which taskbar buttons windows share. One button per app, but a generic host process (Store apps in Application |
| `hist/` | Win+V without Explorer (#171): the bar listens to the clipboard and keeps the last texts and images copied (`mod.rs`, `clipboard.rs`, `draw.rs`, `layout.rs`, `panel.rs`, `store.rs`, `wnd.rs`, `hist_tests.rs`). |
| `icon_contrast.rs` | readable variants of tray and app icons |
| `icon_handle.rs` | the icons the bar keeps for its buttons: its own refcounted copies, destroyed once nothing shows them. |
| `island/` | the Dynamic Island (`mod.rs`, `draw.rs`, `feed.rs`, `gfx.rs`, `layout.rs`, `tick.rs`, `wnd.rs`): a pill (or a notch hanging from the top edge) in the middle of the top of the primary screen |
| `lang.rs` | the keyboard layout button |
| `launch.rs` | starting our other programs and media keys. |
| `layout_state.rs` | layout structs, drag/slide state, shell hook helpers, and attention blink state. |
| `link.rs` | Which network icon the bar shows: the connection in use, not just any adapter that happens to be connected. Pu |
| `mac/anim.rs` | macOS dock periodic tick and bounce animations. |
| `mac/corner.rs` | macOS dock hot-corner window and window overlap helpers. |
| `mac/draw.rs` | macOS dock paint pass. |
| `mac/icons.rs` | macOS dock GDI+ icon bitmap cache and drawing. |
| `mac/labels.rs` | macOS dock app names, hover labels, and clock text. |
| `mac/mod.rs` | macOS dock sizing, status layout, bell, width animation, and submodule re-exports. |
| `mac/shapes.rs` | macOS dock rounded primitives and vector glyphs. |
| `mac/system.rs` | macOS dock welcome page, user avatar, DIB helper, and update-aware power actions. |
| `notif.rs` | The notifications under the calendar (#126): Windows keeps them, UserNotificationListener reads and dismisses |
| `options.rs` | the settings files and use counters. |
| `paint/` | drawing the bar (`mod.rs`, `bar.rs`, `icons.rs`, `logo.rs`, `surface.rs`, `vertical.rs`, `paint_tests.rs`). |
| `pinmatch.rs` | Which pin a window belongs to: the rule that puts a window on a pinned button, kept apart from the Win32 code |
| `pins.rs` | pinned apps: load, pin, unpin, drop a file on the bar. |
| `placement/` | the work area and how windows fit around the bar. |
| `popups.rs` + `popups/` | the small flyout popup and the hover tooltips (`fly_wnd.rs`, `notice.rs`, `notice_draw.rs`, `overflow.rs`, `tip_wnd.rs`, `vol_osd.rs`). |
| `power.rs` | the power button, its menus and the keys in front of the pins. |
| `preview_material.rs` | Per-pixel background for the two window preview popups. A normal DWM window, rather than a layered window, kee |
| `quick/` | the quick settings states and switches |
| `rec.rs` | screen recording: the session, its frame and the small window with the time and Stop. Recording tests need an unlocked desktop: `cargo test -p topbar --bin topbar recording_ -- --ignored --test-threads 1` |
| `rec/gpu.rs` | the pictures through Desktop Duplication, all on the graphics card (a 4K screen is too slow through GDI, the fallback in `rec.rs`) |
| `rec/mp4.rs` | the MP4 file through Media Foundation (its DLLs are loaded by hand: "N" editions have none) |
| `rec/plan.rs` | sizes, bit rate, clock, filling silence, where the small window goes (pure, tested) |
| `rec/sound.rs` | what the computer plays (WASAPI loopback) |
| `rem.rs` | Reminders of the calendar flyout: added for a day with "HH:MM text", kept in `%APPDATA%\topbar-reminders.txt` |
| `run/` | the keyboard hook and the Win-key shortcuts (`mod.rs`, `desktops.rs`, `hook.rs`, `hook_match.rs`, `hook_shortcuts.rs`, `synth.rs`, `run_tests.rs`) |
| `second/` | a bar on every other monitor (#124), like Windows 11's (`mod.rs`, `draw.rs`, `layout.rs`, `monitors.rs`, `wnd.rs`, `second_tests.rs`). |
| `settings/` | the bar's settings window (the gear, "Bar settings" in the bar's right-click menu): sections on the left, the |
| `shot/` | PrtSc screenshots without Explorer |
| `slider.rs` | The quick-panel sliders' arithmetic, on its own so the rules can be tested without Windows. / The brightness a |
| `snap/` | snapping, sticking and tiling windows. |
| `snip.rs` | which capture hotkey the bar takes for itself |
| `start_pins/` | Start menu Pinned Start Apps and Pinned Groups: pure data model, persistence, and drop-zone math (tested on the host). |
| `startup.rs` | process startup, CLI modes (`--restore`, `--shot`, `--clip`, `--preview`), and main message loop. |
| `status/` | volume, battery, network and other status readings |
| `switcher.rs` | the Alt+Tab grid. |
| `taskbar.rs` | hiding the stock Windows taskbar and bringing it back. |
| `thumbs/` | window cards with live DWM previews for Alt+Tab and app-button hover (#92) (`mod.rs`, `cards.rs`, `icons.rs`, `preview_draw.rs`, `preview_state.rs`, `preview_wnd.rs`, `thumbs_tests.rs`). |
| `touchpad.rs` | the precision touchpad's contacts through Raw Input, put together into frames for `gesture.rs`; acts on a recognized swipe. |
| `tray/hover.rs` | tray icon hover tooltip state and delayed refresh. |
| `tray/mod.rs` | the tray host window lifecycle and Explorer watcher (`msg`, `proc`, `order`, `hover` submodules). |
| `tray/msg.rs` | `Shell_NotifyIcon` tray icon message parsing and updates. |
| `tray/order.rs` | tray icon clicks, bar vs overflow ordering, and persisted overflow order. |
| `tray/proc.rs` | tray host window procedure, appbar queries, and icon bounds. |
| `tray_icon.rs` | The rule for a tray icon update (NIF_ICON), kept free of Windows types so it can be tested on any host. |
| `widgets.rs` | widgets: the built-in processor and memory ones (#205) and the mods'. The `widget` blocks of the mods run in r |
| `wmi.rs` | WMI over COM: what used to be a PowerShell `Get-CimInstance` (~0.5 s and a new process per call). / Connects t |
| `workarea.rs` | The strip the bar reserves on a monitor: pure geometry, kept apart from the Win32 code so it also compiles and |
