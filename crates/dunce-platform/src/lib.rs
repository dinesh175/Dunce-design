//! What the editor needs from its host, so one codebase runs on the desktop and in a browser.
//!
//! On the desktop these are the standard library's own types, re-exported. In a browser:
//! - [`fs`] is an in-memory file tree that is saved to the browser's IndexedDB ([`memfs`]),
//! - [`time`] reads the browser's clocks (`std` ones panic there),
//! - [`thread::spawn`] runs the work at once, because pages have a single thread,
//! - [`dialog`] saves by downloading and opens through the browser's file picker.

pub mod dialog;
#[cfg(any(target_arch = "wasm32", test))]
pub mod memfs;
#[cfg(target_arch = "wasm32")]
pub mod web;

/// True in the browser build.
pub const WEB: bool = cfg!(target_arch = "wasm32");

#[cfg(not(target_arch = "wasm32"))]
pub mod fs {
    pub use std::fs::*;
    use std::path::Path;

    pub fn exists(p: impl AsRef<Path>) -> bool {
        p.as_ref().exists()
    }
    pub fn is_file(p: impl AsRef<Path>) -> bool {
        p.as_ref().is_file()
    }
    pub fn is_dir(p: impl AsRef<Path>) -> bool {
        p.as_ref().is_dir()
    }
}
#[cfg(target_arch = "wasm32")]
pub use web::fs;

#[cfg(not(target_arch = "wasm32"))]
pub use ::arboard;
#[cfg(target_arch = "wasm32")]
pub use web::arboard;

pub mod time {
    #[cfg(not(target_arch = "wasm32"))]
    pub use std::time::{Duration, Instant, SystemTime, SystemTimeError, UNIX_EPOCH};
    #[cfg(target_arch = "wasm32")]
    pub use web_time::{Duration, Instant, SystemTime, SystemTimeError, UNIX_EPOCH};
}

pub mod thread {
    #[cfg(not(target_arch = "wasm32"))]
    pub use std::thread::spawn;

    /// Runs `f` before returning: a page has no second thread. Never pass work that waits for the caller.
    #[cfg(target_arch = "wasm32")]
    pub fn spawn<T>(f: impl FnOnce() -> T) {
        f();
    }
}

/// `std::env::temp_dir`, which panics in a browser.
pub fn temp_dir() -> std::path::PathBuf {
    if WEB {
        "/tmp".into()
    } else {
        std::env::temp_dir()
    }
}

/// `std::process::id`, which panics in a browser.
pub fn process_id() -> u32 {
    if WEB {
        1
    } else {
        std::process::id()
    }
}
