//! The browser host. The page provides `window.dunceHost` (see `web/host.js`).

use crate::memfs::{key, Entry, MemFs};
use js_sys::{Array, Uint8Array};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    /// Every stored entry: `[path, bytes or null for a folder, modified ms]`.
    #[wasm_bindgen(js_namespace = dunceHost, js_name = load, catch)]
    async fn host_load() -> Result<JsValue, JsValue>;
    /// Applies `[path, bytes | null, ms]` writes and path removals in one transaction.
    #[wasm_bindgen(js_namespace = dunceHost, js_name = store)]
    fn host_store(writes: Array, removals: Array);
    #[wasm_bindgen(js_namespace = dunceHost, js_name = download)]
    fn host_download(name: &str, bytes: Uint8Array);
    /// Resolves to `[name, bytes]` pairs; empty when cancelled.
    #[wasm_bindgen(js_namespace = dunceHost, js_name = pick, catch)]
    async fn host_pick(accept: String, several: bool) -> Result<JsValue, JsValue>;
    /// Resolves to the bytes, or null for a 404; rejects on other failures.
    #[wasm_bindgen(js_namespace = dunceHost, js_name = fetchBytes, catch)]
    async fn host_fetch(url: String) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_namespace = dunceHost, js_name = copyText)]
    fn host_copy_text(text: &str);
    #[wasm_bindgen(js_namespace = dunceHost, js_name = copyImage)]
    fn host_copy_image(width: u32, height: u32, rgba: Uint8Array);
    #[wasm_bindgen(js_namespace = dunceHost, js_name = pastedHtml)]
    fn host_pasted_html() -> Option<String>;
    /// Files pasted or dropped since the last call, as `[name, bytes]` pairs.
    #[wasm_bindgen(js_namespace = dunceHost, js_name = takeFiles)]
    fn host_take_files() -> Array;
    /// A storage problem to tell the person about, once.
    #[wasm_bindgen(js_namespace = dunceHost, js_name = takeError)]
    fn host_take_error() -> Option<String>;
    #[wasm_bindgen(js_namespace = dunceHost, js_name = openUrl)]
    fn host_open_url(url: &str);
}

thread_local! {
    static FS: RefCell<MemFs> = RefCell::default();
    static FLUSHING: Cell<bool> = const { Cell::new(false) };
    static WAKE: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

fn text_of(e: &JsValue) -> String {
    js_sys::Reflect::get(e, &"message".into()).ok().and_then(|m| m.as_string()).or_else(|| e.as_string()).unwrap_or_else(|| "unknown error".into())
}

/// Loads the stored files. Call before anything touches [`fs`].
pub async fn start() -> Result<(), String> {
    let stored = host_load().await.map_err(|e| text_of(&e))?;
    FS.with_borrow_mut(|fs| {
        for row in Array::from(&stored).iter() {
            let row = Array::from(&row);
            let Some(path) = row.get(0).as_string() else { continue };
            let entry = match row.get(1) {
                b if b.is_null() => Entry::Dir,
                b => Entry::File(Uint8Array::new(&b).to_vec().into(), row.get(2).as_f64().unwrap_or(0.0) as u64),
            };
            fs.restore(path, entry);
        }
        for dir in ["/tmp", crate::dialog::DOWNLOADS, crate::dialog::UPLOADS] {
            fs.restore(dir.into(), Entry::Dir);
        }
    });
    Ok(())
}

/// Called when an answer arrives between frames (the app repaints).
pub fn set_wake(f: impl Fn() + 'static) {
    WAKE.set(Some(Box::new(f)));
}
fn wake() {
    WAKE.with_borrow(|w| {
        if let Some(w) = w {
            w();
        }
    });
}

fn now_ms() -> u64 {
    js_sys::Date::now() as u64
}

/// Session-only folders are not stored.
fn stored(k: &str) -> bool {
    !["/tmp", crate::dialog::DOWNLOADS, crate::dialog::UPLOADS].iter().any(|d| k.strip_prefix(d).is_some_and(|r| r.is_empty() || r.starts_with('/')))
}

/// Runs a change on the tree, then stores and downloads what it wrote once the current frame ends.
fn change<T>(f: impl FnOnce(&mut MemFs) -> T) -> T {
    let r = FS.with_borrow_mut(f);
    if !FLUSHING.replace(true) {
        wasm_bindgen_futures::spawn_local(async {
            FLUSHING.set(false);
            flush();
        });
    }
    r
}

fn flush() {
    let (writes, removals) = (Array::new(), Array::new());
    FS.with_borrow_mut(|fs| {
        for k in fs.take_changes() {
            let entry = fs.get(&k);
            if stored(&k) {
                match entry {
                    Some(Entry::File(b, ms)) => writes.push(&Array::of3(&k.into(), &Uint8Array::from(&*b), &(ms as f64).into())),
                    Some(Entry::Dir) => writes.push(&Array::of3(&k.into(), &JsValue::NULL, &0.0.into())),
                    None => removals.push(&k.into()),
                };
            } else if let (Some(Entry::File(b, _)), Some(name)) = (entry, k.strip_prefix(crate::dialog::DOWNLOADS)) {
                // half-written files are renamed when they are complete
                if !name.ends_with(".part") && !name.ends_with(".tmp") {
                    host_download(name.trim_start_matches('/'), Uint8Array::from(&*b));
                }
            }
        }
    });
    if writes.length() + removals.length() > 0 {
        host_store(writes, removals);
    }
}

fn add_uploads(files: &Array) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for f in files.iter() {
        let f = Array::from(&f);
        let name = f.get(0).as_string().unwrap_or_default().replace(['/', '\\'], "-");
        let path = Path::new(crate::dialog::UPLOADS).join(if name.is_empty() { "file" } else { &name });
        if fs::write(&path, Uint8Array::new(&f.get(1)).to_vec()).is_ok() {
            paths.push(path);
        }
    }
    paths
}

pub(crate) fn pick(id: &'static str, accept: String, several: bool) {
    wasm_bindgen_futures::spawn_local(async move {
        if let Ok(files) = host_pick(accept, several).await {
            crate::dialog::deliver(id, add_uploads(&Array::from(&files)));
            wake();
        }
    });
}

/// Files pasted or dropped on the page since the last call.
pub fn take_files() -> Vec<PathBuf> {
    add_uploads(&host_take_files())
}

pub fn take_error() -> Option<String> {
    host_take_error()
}

pub fn open_url(url: &str) {
    host_open_url(url);
}

/// Downloads `url`; `Ok(None)` when the server has no such file.
pub async fn fetch(url: &str) -> Result<Option<Vec<u8>>, String> {
    let r = host_fetch(url.to_string()).await;
    wake();
    let v = r.map_err(|e| text_of(&e))?;
    Ok((!v.is_null()).then(|| Uint8Array::new(&v).to_vec()))
}

/// Runs `f` on the page's event loop.
pub fn spawn_local(f: impl std::future::Future<Output = ()> + 'static) {
    wasm_bindgen_futures::spawn_local(f);
}

/// The parts of `std::fs` the editor uses.
pub mod fs {
    use super::*;
    use crate::time::{Duration, SystemTime, UNIX_EPOCH};
    use std::io::{self, Error, ErrorKind, Read, Result, Write};

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct FileType {
        dir: bool,
    }
    impl FileType {
        pub fn is_dir(&self) -> bool {
            self.dir
        }
        pub fn is_file(&self) -> bool {
            !self.dir
        }
        pub fn is_symlink(&self) -> bool {
            false
        }
    }

    #[derive(Clone, Debug)]
    pub struct Metadata {
        kind: FileType,
        len: u64,
        ms: u64,
    }
    impl Metadata {
        fn of(e: &Entry) -> Self {
            match e {
                Entry::Dir => Self { kind: FileType { dir: true }, len: 0, ms: 0 },
                Entry::File(b, ms) => Self { kind: FileType { dir: false }, len: b.len() as u64, ms: *ms },
            }
        }
        pub fn is_dir(&self) -> bool {
            self.kind.dir
        }
        pub fn is_file(&self) -> bool {
            !self.kind.dir
        }
        pub fn file_type(&self) -> FileType {
            self.kind
        }
        #[allow(clippy::len_without_is_empty)]
        pub fn len(&self) -> u64 {
            self.len
        }
        pub fn modified(&self) -> Result<SystemTime> {
            Ok(UNIX_EPOCH + Duration::from_millis(self.ms))
        }
    }

    pub struct DirEntry {
        path: PathBuf,
        meta: Metadata,
    }
    impl DirEntry {
        pub fn path(&self) -> PathBuf {
            self.path.clone()
        }
        pub fn file_name(&self) -> std::ffi::OsString {
            self.path.file_name().unwrap_or_default().to_owned()
        }
        pub fn file_type(&self) -> Result<FileType> {
            Ok(self.meta.kind)
        }
        pub fn metadata(&self) -> Result<Metadata> {
            Ok(self.meta.clone())
        }
    }
    pub type ReadDir = std::vec::IntoIter<Result<DirEntry>>;

    pub fn read(p: impl AsRef<Path>) -> Result<Vec<u8>> {
        FS.with_borrow(|fs| fs.read(p.as_ref())).map(|b| b.to_vec())
    }
    pub fn read_to_string(p: impl AsRef<Path>) -> Result<String> {
        String::from_utf8(read(p)?).map_err(|_| Error::new(ErrorKind::InvalidData, "the file is not valid UTF-8"))
    }
    pub fn write(p: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> Result<()> {
        change(|fs| fs.write(p.as_ref(), bytes.as_ref(), now_ms()))
    }
    pub fn copy(from: impl AsRef<Path>, to: impl AsRef<Path>) -> Result<u64> {
        let b = read(from)?;
        write(to, &b).map(|_| b.len() as u64)
    }
    pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> Result<()> {
        change(|fs| fs.rename(from.as_ref(), to.as_ref()))
    }
    pub fn create_dir(p: impl AsRef<Path>) -> Result<()> {
        change(|fs| fs.create_dir(p.as_ref()))
    }
    pub fn create_dir_all(p: impl AsRef<Path>) -> Result<()> {
        change(|fs| fs.create_dir_all(p.as_ref()))
    }
    pub fn remove_file(p: impl AsRef<Path>) -> Result<()> {
        change(|fs| fs.remove_file(p.as_ref()))
    }
    pub fn remove_dir(p: impl AsRef<Path>) -> Result<()> {
        if read_dir(p.as_ref())?.next().is_some() {
            return Err(Error::other("the folder is not empty"));
        }
        remove_dir_all(p)
    }
    pub fn remove_dir_all(p: impl AsRef<Path>) -> Result<()> {
        change(|fs| fs.remove_dir_all(p.as_ref()))
    }
    pub fn metadata(p: impl AsRef<Path>) -> Result<Metadata> {
        FS.with_borrow(|fs| fs.get(&key(p.as_ref()))).map(|e| Metadata::of(&e)).ok_or_else(|| Error::new(ErrorKind::NotFound, "no such file or folder"))
    }
    pub fn symlink_metadata(p: impl AsRef<Path>) -> Result<Metadata> {
        metadata(p)
    }
    pub fn canonicalize(p: impl AsRef<Path>) -> Result<PathBuf> {
        metadata(p.as_ref())?;
        let k = key(p.as_ref());
        Ok(if k.is_empty() { "/".into() } else { k.into() })
    }
    pub fn read_dir(p: impl AsRef<Path>) -> Result<ReadDir> {
        let list = FS.with_borrow(|fs| fs.read_dir(p.as_ref()))?;
        let v: Vec<_> = list.iter().map(|(k, e)| Ok(DirEntry { path: p.as_ref().join(k.rsplit('/').next().unwrap_or(k)), meta: Metadata::of(e) })).collect();
        Ok(v.into_iter())
    }
    pub fn exists(p: impl AsRef<Path>) -> bool {
        metadata(p).is_ok()
    }
    pub fn is_file(p: impl AsRef<Path>) -> bool {
        metadata(p).is_ok_and(|m| m.is_file())
    }
    pub fn is_dir(p: impl AsRef<Path>) -> bool {
        metadata(p).is_ok_and(|m| m.is_dir())
    }

    /// A whole file in memory: reads see its contents, writes land in the tree at once.
    #[derive(Debug)]
    pub struct File {
        path: PathBuf,
        data: io::Cursor<Vec<u8>>,
    }
    impl File {
        pub fn open(p: impl AsRef<Path>) -> Result<Self> {
            Ok(Self { path: p.as_ref().into(), data: io::Cursor::new(read(p)?) })
        }
        pub fn create(p: impl AsRef<Path>) -> Result<Self> {
            write(p.as_ref(), b"")?;
            Self::open(p)
        }
        pub fn metadata(&self) -> Result<Metadata> {
            metadata(&self.path)
        }
        pub fn sync_all(&self) -> Result<()> {
            Ok(())
        }
        pub fn set_modified(&self, _t: SystemTime) -> Result<()> {
            write(&self.path, self.data.get_ref())
        }
    }
    impl Read for File {
        fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
            self.data.read(buf)
        }
    }
    impl Write for File {
        fn write(&mut self, buf: &[u8]) -> Result<usize> {
            let n = self.data.write(buf)?;
            write(&self.path, self.data.get_ref())?;
            Ok(n)
        }
        fn flush(&mut self) -> Result<()> {
            Ok(())
        }
    }

    #[derive(Default, Clone)]
    pub struct OpenOptions {
        create: bool,
        create_new: bool,
        truncate: bool,
        append: bool,
    }
    impl OpenOptions {
        pub fn new() -> Self {
            Self::default()
        }
        pub fn read(&mut self, _on: bool) -> &mut Self {
            self
        }
        pub fn write(&mut self, _on: bool) -> &mut Self {
            self
        }
        pub fn create(&mut self, on: bool) -> &mut Self {
            self.create = on;
            self
        }
        pub fn create_new(&mut self, on: bool) -> &mut Self {
            self.create_new = on;
            self
        }
        pub fn truncate(&mut self, on: bool) -> &mut Self {
            self.truncate = on;
            self
        }
        pub fn append(&mut self, on: bool) -> &mut Self {
            self.append = on;
            self
        }
        pub fn open(&self, p: impl AsRef<Path>) -> Result<File> {
            let p = p.as_ref();
            let there = exists(p);
            if self.create_new && there {
                return Err(Error::new(ErrorKind::AlreadyExists, "the file already exists"));
            }
            if (self.create || self.create_new) && !there || self.truncate {
                return File::create(p);
            }
            let mut f = File::open(p)?;
            if self.append {
                f.data.set_position(f.data.get_ref().len() as u64);
            }
            Ok(f)
        }
    }
}

/// The parts of the `arboard` crate the editor uses. A page may read the clipboard only while the
/// person pastes, so reading returns what the last paste brought.
pub mod arboard {
    use super::*;
    use std::borrow::Cow;

    pub struct ImageData<'a> {
        pub width: usize,
        pub height: usize,
        pub bytes: Cow<'a, [u8]>,
    }

    pub struct Clipboard;
    impl Clipboard {
        pub fn new() -> Result<Self, String> {
            Ok(Self)
        }
        pub fn get(&mut self) -> Get {
            Get
        }
        /// Pasted text arrives as a paste event instead.
        pub fn get_text(&mut self) -> Result<String, String> {
            Err("not available in a browser".into())
        }
        /// Pasted pictures arrive through [`take_files`] instead.
        pub fn get_image(&mut self) -> Result<ImageData<'static>, String> {
            Err("not available in a browser".into())
        }
        pub fn set_text(&mut self, text: impl AsRef<str>) -> Result<(), String> {
            host_copy_text(text.as_ref());
            Ok(())
        }
        pub fn set_image(&mut self, image: ImageData) -> Result<(), String> {
            host_copy_image(image.width as u32, image.height as u32, Uint8Array::from(&*image.bytes));
            Ok(())
        }
    }

    pub struct Get;
    impl Get {
        pub fn html(self) -> Result<String, String> {
            host_pasted_html().ok_or_else(|| "no formatted text".into())
        }
        pub fn file_list(self) -> Result<Vec<PathBuf>, String> {
            Err("not available in a browser".into())
        }
    }
}
