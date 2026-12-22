// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Elevated helper call from "Unlock FPS": grant rights and exit. Must run
    // before run(), otherwise single-instance would hand it to the running app.
    let args: Vec<String> = std::env::args().collect();
    // Run by the uninstaller (src-tauri/windows/hooks.nsh).
    #[cfg(windows)]
    if args.get(1).is_some_and(|a| a == "--restore-banners") {
        ridge_lib::restore_banners();
        std::process::exit(0);
    }
    // Run by the installer and the uninstaller before they close Ridge (src-tauri/windows/hooks.nsh).
    #[cfg(windows)]
    if args.get(1).is_some_and(|a| a == "--restore-osd") {
        ridge_lib::restore_osd();
        std::process::exit(0);
    }
    // Run by the uninstaller before it closes Ridge (src-tauri/windows/hooks.nsh).
    #[cfg(windows)]
    if args.get(1).is_some_and(|a| a == "--restore-taskbar") {
        ridge_lib::restore_taskbar();
        std::process::exit(0);
    }
    // Run by the uninstaller in non-update mode before it closes Ridge (src-tauri/windows/hooks.nsh).
    #[cfg(windows)]
    if args.get(1).is_some_and(|a| a == "--uninstall-hooks") {
        ridge_lib::uninstall_hooks();
        std::process::exit(0);
    }
    // Run by the uninstaller in non-update mode (src-tauri/windows/hooks.nsh).
    #[cfg(windows)]
    if args.get(1).is_some_and(|a| a == "--sensors-uninstall") {
        ridge_lib::sensors_uninstall();
        std::process::exit(0);
    }
    #[cfg(windows)]
    if let [_, flag, value] = args.as_slice() {
        // As administrator: what Windows loads later on comes from System32 too, as build.rs has it for the DLLs named in the exe.
        if ["--sensors-install", "--sensors-remove", "--fps-unlock"].contains(&flag.as_str()) && !ridge_lib::system_dlls_only() {
            std::process::exit(2);
        }
        // Elevated helper calls from the switch for Ridge's own sensor reader.
        if flag == "--sensors-install" {
            std::process::exit(ridge_lib::sensors_install(value));
        }
        if flag == "--sensors-remove" {
            std::process::exit(ridge_lib::sensors_remove(value));
        }
        if flag == "--fps-unlock" {
            std::process::exit(ridge_lib::fps_elevated_unlock(value));
        }
        // Started by Ridge while it hides the Windows volume indicator: restores it once Ridge ends (value: its pid).
        if flag == "--osd-guard" {
            std::process::exit(ridge_lib::osd_guard(value));
        }
        // Started by Ridge while its bar stands in for Windows' taskbar: gives the taskbar back once Ridge ends (value: its pid).
        if flag == "--taskbar-guard" {
            std::process::exit(ridge_lib::taskbar_guard(value));
        }
    }
    // A portable copy that just updated itself waits for the old process to exit first.
    ridge_lib::portable::after_update(&args);
    ridge_lib::run()
}
