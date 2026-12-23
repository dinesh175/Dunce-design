//! Opens links (and, on the desktop, folders) with whatever the system uses for them.

#[cfg(not(target_arch = "wasm32"))]
pub use open::that;

/// In a browser: a new tab. Folders have nowhere to open.
#[cfg(target_arch = "wasm32")]
pub fn that(target: impl AsRef<std::ffi::OsStr>) -> Result<(), String> {
    let target = target.as_ref().to_string_lossy();
    if target.contains(':') {
        dunce_platform::web::open_url(&target);
        Ok(())
    } else {
        Err("a browser cannot open folders".into())
    }
}

/// A saved file as messages name it: a download has no folder worth showing.
pub fn shown(path: &std::path::Path) -> String {
    match path.file_name() {
        Some(name) if dunce_platform::WEB => name.to_string_lossy().into_owned(),
        _ => path.display().to_string(),
    }
}
