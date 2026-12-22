fn main() {
    // If the local build injects a custom Common Controls v6 object (e.g. when the
    // workspace path contains spaces on Windows), skip Tauri's default manifest to
    // avoid "multiple non-default manifests" linker errors. Standard clones embed
    // Tauri's manifest automatically.
    let has_custom_manifest = std::env::var("CARGO_ENCODED_RUSTFLAGS")
        .map(|flags| flags.contains("comctl6.o"))
        .unwrap_or(false);

    let attributes = if has_custom_manifest {
        let windows = tauri_build::WindowsAttributes::new_without_app_manifest();
        tauri_build::Attributes::new().windows_attributes(windows)
    } else {
        tauri_build::Attributes::new()
    };

    if let Err(e) = tauri_build::try_build(attributes) {
        eprintln!("tauri-build error: {e}");
    }
}
