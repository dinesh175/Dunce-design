//! Background loading of the open-source fonts a document uses.
//!
//! After a document is opened, every family/weight/style it references is
//! resolved through `dunce-fonts` (bundled, disk cache, then Fontsource) on a
//! worker thread. Results are registered with the renderer on the UI thread.

use dunce_doc::Document;
use dunce_fonts::{ensure_fonts_with, FontCache, FontReport, FontRequest};
use std::collections::HashSet;
use std::sync::mpsc::{channel, Receiver};

/// Popular open-source families offered in the font list even when they are not installed: picking one
/// downloads it. Any other Fontsource family a file names is downloaded too, it is just not listed.
#[rustfmt::skip]
const DOWNLOADABLE: &[&str] = &[
    "Abril Fatface", "Alegreya", "Alfa Slab One", "Amatic SC", "Anton", "Archivo", "Archivo Black", "Arimo", "Arvo", "Assistant", "Asap",
    "Barlow", "Barlow Condensed", "Bebas Neue", "Bitter", "Bricolage Grotesque", "Cabin", "Cairo", "Catamaran", "Caveat", "Chakra Petch",
    "Cinzel", "Comfortaa", "Comic Neue", "Cormorant Garamond", "Courier Prime", "Crimson Pro", "DM Mono", "DM Sans", "DM Serif Display",
    "Dancing Script", "Domine", "Dosis", "EB Garamond", "Epilogue", "Exo 2", "Figtree", "Fira Code", "Fira Sans", "Fjalla One", "Fraunces",
    "Fredoka", "Geist", "Geist Mono", "Great Vibes", "Heebo", "Hind", "IBM Plex Mono", "IBM Plex Sans", "IBM Plex Serif", "Inconsolata",
    "Indie Flower", "Instrument Sans", "Instrument Serif", "Inter", "Inter Tight", "JetBrains Mono", "Josefin Sans", "Jost", "Kanit",
    "Karla", "Lato", "Lexend", "Libre Baskerville", "Libre Franklin", "Lobster", "Lora", "Manrope", "Maven Pro", "Merriweather",
    "Merriweather Sans", "Montserrat", "Mukta", "Mulish", "Nanum Gothic", "Newsreader", "Noto Sans", "Noto Serif", "Nunito", "Nunito Sans",
    "Onest", "Open Sans", "Orbitron", "Oswald", "Outfit", "Overpass", "Oxygen", "PT Sans", "PT Serif", "Pacifico", "Permanent Marker",
    "Playfair Display", "Plus Jakarta Sans", "Poppins", "Press Start 2P", "Prompt", "Public Sans", "Quicksand", "Rajdhani", "Raleway",
    "Red Hat Display", "Righteous", "Roboto", "Roboto Condensed", "Roboto Flex", "Roboto Mono", "Roboto Slab", "Rubik", "Satisfy",
    "Schibsted Grotesk", "Sen", "Shadows Into Light", "Signika", "Slabo 27px", "Sora", "Source Code Pro", "Source Sans 3", "Source Serif 4",
    "Space Grotesk", "Space Mono", "Spectral", "Syne", "Tajawal", "Teko", "Tinos", "Titillium Web", "Ubuntu", "Unbounded", "Urbanist",
    "Varela Round", "Vollkorn", "Work Sans", "Yanone Kaffeesatz", "Zilla Slab",
];

/// The font list: installed families and the ones that can be downloaded, by name.
pub fn listed_families(installed: Vec<String>) -> Vec<String> {
    let have: HashSet<String> = installed.iter().map(|f| f.to_lowercase()).collect();
    let mut all = installed;
    all.extend(DOWNLOADABLE.iter().filter(|f| !have.contains(&f.to_lowercase())).map(|f| f.to_string()));
    all.sort_by_key(|f| f.to_lowercase());
    all
}

fn installed_exactly(family: &str) -> bool {
    dunce_render::resolve_font(family, 400, false).is_some_and(|f| f.family.eq_ignore_ascii_case(family))
}

#[derive(Default)]
pub struct FontLoader {
    pending: Option<Receiver<FontReport>>,
}

/// Outcome of a finished load, for the toast.
pub struct FontsLoaded {
    pub loaded: usize,
    pub failed: Vec<String>,
    /// The same fonts as structured requests.
    pub failed_requests: Vec<FontRequest>,
}

impl FontLoader {
    /// Starts resolving the document's fonts; a previous load is abandoned.
    pub fn load_for(&mut self, doc: &Document) {
        // Fonts the text names, plus the Noto fallbacks of the complex scripts it uses (Arabic, Hebrew, Devanagari, CJK).
        let mut requests = dunce_fonts::requests_for(doc);
        requests.extend(dunce_fonts::script_requests_for(doc));
        if requests.is_empty() {
            self.pending = None;
            return;
        }
        // The renderer's font database is thread-local, so check installed
        // families here on the UI thread, not in the worker.
        let installed: HashSet<String> = requests
            .iter()
            .map(|r| r.family.clone())
            .filter(|family| {
                // A script fallback is not needed when the system has a font that covers the
                // script (e.g. Microsoft YaHei for Chinese), so offline users see no failure.
                let alternatives = dunce_fonts::Script::of_family(family).map(|s| s.system_alternatives()).unwrap_or_default();
                std::iter::once(family.as_str()).chain(alternatives.iter().copied()).any(installed_exactly)
            })
            .collect();
        let doc = doc.clone_without_images();
        let (tx, rx) = channel();
        #[cfg(target_arch = "wasm32")]
        web::load(doc, installed, tx);
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(move || {
            let report = ensure_fonts_with(&doc, &FontCache::new(), |family| installed.contains(family));
            let _ = tx.send(report);
        });
        self.pending = Some(rx);
    }

    /// Registers finished fonts with the renderer. Returns `Some` once per load.
    pub fn poll(&mut self) -> Option<FontsLoaded> {
        let report = self.pending.as_ref()?.try_recv().ok()?;
        self.pending = None;
        let loaded = report.loaded.len();
        for f in report.loaded {
            dunce_export::register_font(f.data.clone());
            dunce_render::register_font(f.data);
        }
        let failed = report.failed.iter().map(|(req, err)| format!("{} {}: {err}", req.family, req.weight)).collect();
        let failed_requests = report.failed.into_iter().map(|(req, _)| req).collect();
        Some(FontsLoaded { loaded, failed, failed_requests })
    }

    /// Pretends a load finished with `report` (tests).
    #[cfg(test)]
    pub fn inject(&mut self, report: FontReport) {
        let (tx, rx) = channel();
        let _ = tx.send(report);
        self.pending = Some(rx);
    }

    pub fn is_loading(&self) -> bool {
        self.pending.is_some()
    }
}

/// Fonts in a browser. Downloads answer later, while [`ensure_fonts_with`] wants its bytes at once, so it
/// runs again after each round of downloads until it asks for nothing new. Each font needs two rounds
/// at most: its description, then its file.
#[cfg(target_arch = "wasm32")]
mod web {
    use super::*;
    use dunce_fonts::{Fetch, FontError};
    use std::collections::HashMap;
    use std::sync::{mpsc::Sender, Arc, Mutex};

    type Answer = Result<Option<Vec<u8>>, String>;

    #[derive(Default, Clone)]
    struct Replay {
        answers: Arc<Mutex<HashMap<String, Answer>>>,
        wanted: Arc<Mutex<Vec<String>>>,
    }

    impl Fetch for Replay {
        fn get(&self, url: &str) -> Result<Vec<u8>, FontError> {
            match self.answers.lock().unwrap().get(url) {
                Some(Ok(Some(b))) => Ok(b.clone()),
                Some(Ok(None)) => Err(FontError::NotFound(url.to_string())),
                Some(Err(e)) => Err(FontError::Network(e.clone())),
                None => {
                    self.wanted.lock().unwrap().push(url.to_string());
                    Err(FontError::Network("still downloading".into()))
                }
            }
        }
    }

    pub fn load(doc: Document, installed: HashSet<String>, tx: Sender<FontReport>) {
        dunce_platform::web::spawn_local(async move {
            let replay = Replay::default();
            loop {
                let cache = FontCache::new().with_fetcher(Box::new(replay.clone()));
                let report = ensure_fonts_with(&doc, &cache, |family| installed.contains(family));
                let wanted = std::mem::take(&mut *replay.wanted.lock().unwrap());
                if wanted.is_empty() {
                    let _ = tx.send(report);
                    return;
                }
                for url in wanted {
                    let answer = dunce_platform::web::fetch(&url).await;
                    replay.answers.lock().unwrap().insert(url, answer);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_font_list_adds_downloads_once_and_stays_sorted() {
        let list = listed_families(vec!["lato".into(), "My Font".into()]);
        assert_eq!(list.iter().filter(|f| f.eq_ignore_ascii_case("Lato")).count(), 1);
        assert!(list.iter().any(|f| f == "My Font") && list.iter().any(|f| f == "Lobster"));
        assert!(list.windows(2).all(|w| w[0].to_lowercase() < w[1].to_lowercase()));
    }
}
