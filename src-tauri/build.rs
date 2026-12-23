fn main() {
    // The exe icon is embedded as a resource. Without this, a new icon from `tauri icon`
    // only shows up once Cargo happens to rerun the build script.
    println!("cargo:rerun-if-changed=icons/icon.ico");
    // Media Foundation (recording) is missing on Windows N editions without the Media Feature Pack: loaded on first use instead of
    // at start, so Ridge still starts there; capture::media_foundation checks for it before the first call. x64 and ARM64 alike.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        for dll in ["mfplat.dll", "mfreadwrite.dll"] {
            println!("cargo:rustc-link-arg-bin=ridge=/DELAYLOAD:{dll}");
        }
        println!("cargo:rustc-link-arg-bin=ridge=delayimp.lib");
        // The DLLs named in the exe only from System32: its own folder is one any program of the user can write to, and Ridge also
        // runs from there as administrator (unlock::run_elevated).
        println!("cargo:rustc-link-arg-bin=ridge=/DEPENDENTLOADFLAG:0x800");
    }
    // The sensor reader (scripts/sensors.mjs), built before every `tauri build`; empty where it was not, and on ARM64, which its
    // driver does not support: own.rs then offers none.
    println!("cargo:rerun-if-changed=sensors");
    let packed = std::fs::read("sensors/dist/sensors.zip").ok().filter(|_| std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64"));
    let to = std::path::Path::new(&std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("sensors.zip");
    std::fs::write(to, packed.unwrap_or_default()).expect("the sensor reader could not be copied");
    tauri_build::build()
}
