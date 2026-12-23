//! File dialogs. Saving works the same everywhere: ask for a path, then write to it (in a browser the
//! path is in [`DOWNLOADS`] and writing there downloads the file). Opening is split in two, because
//! a browser only answers later: [`request`] shows the picker and [`take`] returns its answer.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

#[cfg(not(target_arch = "wasm32"))]
pub use rfd::FileDialog;
#[cfg(target_arch = "wasm32")]
pub use web_dialog::FileDialog;

/// Files written here are downloaded by the browser.
pub const DOWNLOADS: &str = "/downloads";
/// Files chosen in the browser's picker, dropped on the page or pasted are copied here.
pub const UPLOADS: &str = "/uploads";

thread_local! {
    static PICKED: RefCell<HashMap<&'static str, Vec<PathBuf>>> = RefCell::default();
}

/// Asks for one file (or several); [`take`] with the same `id` has the answer once there is one.
pub fn request(id: &'static str, dialog: FileDialog, several: bool) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let paths = if several { dialog.pick_files().unwrap_or_default() } else { dialog.pick_file().into_iter().collect() };
        deliver(id, paths);
    }
    #[cfg(target_arch = "wasm32")]
    dialog.pick(id, several);
}

/// The files chosen for `id`, once. Cancelling delivers nothing.
pub fn take(id: &str) -> Option<Vec<PathBuf>> {
    PICKED.with_borrow_mut(|p| p.remove(id))
}

pub(crate) fn deliver(id: &'static str, paths: Vec<PathBuf>) {
    if !paths.is_empty() {
        PICKED.with_borrow_mut(|p| p.insert(id, paths));
    }
}

#[cfg(target_arch = "wasm32")]
mod web_dialog {
    use super::*;

    /// The builder methods of `rfd::FileDialog` that mean something in a browser.
    #[derive(Default)]
    pub struct FileDialog {
        extensions: Vec<String>,
        name: Option<String>,
    }

    impl FileDialog {
        pub fn new() -> Self {
            Self::default()
        }
        pub fn add_filter(mut self, _name: impl Into<String>, extensions: &[impl ToString]) -> Self {
            self.extensions.extend(extensions.iter().map(|e| format!(".{}", e.to_string())));
            self
        }
        pub fn set_file_name(mut self, name: impl Into<String>) -> Self {
            self.name = Some(name.into());
            self
        }
        pub fn set_title(self, _title: impl Into<String>) -> Self {
            self
        }
        pub fn save_file(self) -> Option<PathBuf> {
            let name = self.name.unwrap_or_else(|| "Untitled".into()).replace(['/', '\\'], "-");
            Some(PathBuf::from(DOWNLOADS).join(name))
        }
        pub fn pick_folder(self) -> Option<PathBuf> {
            Some(DOWNLOADS.into())
        }
        pub(super) fn pick(self, id: &'static str, several: bool) {
            crate::web::pick(id, self.extensions.join(","), several);
        }
    }
}
