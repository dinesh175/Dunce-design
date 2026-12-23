//! What happens with files chosen in a file dialog. On the desktop the answer is there at once, in a
//! browser some frames later, so every dialog that opens files is answered here, once per frame.

use crate::app::App;
use dunce_doc::{NodeId, Vec2};
use dunce_platform::dialog;

const PLACE: &str = "place-image";
const REPLACE: &str = "replace-image";
pub const OPEN: &str = "open";
pub const IMPORT: &str = "import";
pub const VARIABLES: &str = "variables";
/// Taken by the colour picker itself (`panels::properties`); dropped here when the picker has closed.
pub const PICKER_IMAGE: &str = "picker-image";

/// Where the answer of an open dialog goes.
#[derive(Default)]
pub struct Picks {
    place_at: Vec2,
    replace: Option<(NodeId, usize)>,
}

impl App {
    /// Asks for an image or video to place at `at` on the page.
    pub fn pick_to_place(&mut self, dialog: dialog::FileDialog, at: Vec2) {
        self.picks.place_at = at;
        dialog::request(PLACE, dialog, false);
    }

    /// Asks for an image to put in fill `index` of `id`.
    pub fn pick_to_replace(&mut self, dialog: dialog::FileDialog, id: NodeId, index: usize) {
        self.picks.replace = Some((id, index));
        dialog::request(REPLACE, dialog, false);
    }

    pub fn poll_picks(&mut self) {
        let one = |id: &str| dialog::take(id).and_then(|v| v.into_iter().next());
        dialog::take(PICKER_IMAGE);
        if let Some(path) = one(OPEN) {
            self.request_open(crate::instance::Open::File(path));
        }
        if let Some(paths) = dialog::take(IMPORT) {
            crate::home::import(self, &paths);
        }
        if let Some(path) = one(VARIABLES) {
            self.import_variables_file(&path);
        }
        if let Some(path) = one(PLACE) {
            crate::canvas::interact::place_image_file(self, self.picks.place_at, &path);
        }
        if let (Some(path), Some((id, index))) = (one(REPLACE), self.picks.replace) {
            let r = dunce_platform::fs::read(path).map_err(|e| e.to_string());
            if let Err(e) = r.and_then(|bytes| crate::panels::properties::replace_image(self, id, index, bytes)) {
                self.show_toast(e, true);
            }
        }
        #[cfg(target_arch = "wasm32")]
        crate::web::poll(self);
    }
}
