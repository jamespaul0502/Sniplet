fn main() {
    // tauri-build only emits rerun-if-changed for tauri.conf.json and capabilities,
    // so updating icons/icon.ico alone would otherwise reuse a stale resource.lib.
    println!("cargo:rerun-if-changed=icons");
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=icons/icon.png");

    tauri_build::build();
}
