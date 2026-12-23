//! A small in-memory file tree with the parts of `std::fs` the editor uses. The browser build keeps
//! its files here; every change is also reported in [`MemFs::take_changes`] so they can be stored.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Error, ErrorKind, Result};
use std::path::{Component, Path};
use std::sync::Arc;

#[derive(Clone)]
pub enum Entry {
    Dir,
    /// Contents and the time they were written, in milliseconds since 1970.
    File(Arc<[u8]>, u64),
}

#[derive(Default)]
pub struct MemFs {
    entries: BTreeMap<String, Entry>,
    changed: BTreeSet<String>,
}

/// `/a/b` for any spelling of the path; the root is the empty string.
pub fn key(path: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for c in path.components() {
        match c {
            Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
            Component::ParentDir => {
                parts.pop();
            }
            _ => {}
        }
    }
    parts.iter().map(|p| format!("/{p}")).collect()
}

fn missing(k: &str) -> Error {
    Error::new(ErrorKind::NotFound, format!("no such file or folder: {k}"))
}

impl MemFs {
    /// Puts back a stored entry without reporting it as a change.
    pub fn restore(&mut self, k: String, e: Entry) {
        self.entries.insert(k, e);
    }
    /// Paths written or removed since the last call.
    pub fn take_changes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.changed).into_iter().collect()
    }
    pub fn get(&self, k: &str) -> Option<Entry> {
        if k.is_empty() {
            return Some(Entry::Dir);
        }
        self.entries.get(k).cloned()
    }
    fn set(&mut self, k: String, e: Entry) {
        self.changed.insert(k.clone());
        self.entries.insert(k, e);
    }
    fn unset(&mut self, k: &str) -> Option<Entry> {
        let e = self.entries.remove(k)?;
        self.changed.insert(k.to_string());
        Some(e)
    }
    /// The entry itself and everything below it.
    fn tree(&self, k: &str) -> Vec<String> {
        let below = format!("{k}/");
        let mut v: Vec<String> = self.entries.contains_key(k).then(|| k.to_string()).into_iter().collect();
        v.extend(self.entries.range(below.clone()..).take_while(|(p, _)| p.starts_with(&below)).map(|(p, _)| p.clone()));
        v
    }
    fn need_parent(&self, k: &str) -> Result<()> {
        let parent = k.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
        match self.get(parent) {
            Some(Entry::Dir) => Ok(()),
            _ => Err(missing(parent)),
        }
    }

    pub fn read(&self, p: &Path) -> Result<Arc<[u8]>> {
        let k = key(p);
        match self.get(&k) {
            Some(Entry::File(b, _)) => Ok(b),
            Some(Entry::Dir) => Err(Error::other(format!("{k} is a folder"))),
            None => Err(missing(&k)),
        }
    }
    pub fn write(&mut self, p: &Path, bytes: &[u8], now: u64) -> Result<()> {
        let k = key(p);
        if matches!(self.get(&k), Some(Entry::Dir)) {
            return Err(Error::other(format!("{k} is a folder")));
        }
        self.need_parent(&k)?;
        self.set(k, Entry::File(bytes.into(), now));
        Ok(())
    }
    pub fn create_dir(&mut self, p: &Path) -> Result<()> {
        let k = key(p);
        if self.get(&k).is_some() {
            return Err(Error::new(ErrorKind::AlreadyExists, format!("{k} already exists")));
        }
        self.need_parent(&k)?;
        self.set(k, Entry::Dir);
        Ok(())
    }
    pub fn create_dir_all(&mut self, p: &Path) -> Result<()> {
        let k = key(p);
        let ends: Vec<usize> = k.match_indices('/').map(|(i, _)| i).skip(1).chain([k.len()]).collect();
        for end in ends {
            match self.get(&k[..end]) {
                Some(Entry::Dir) => {}
                Some(Entry::File(..)) => return Err(Error::new(ErrorKind::AlreadyExists, format!("{} is a file", &k[..end]))),
                None => self.set(k[..end].to_string(), Entry::Dir),
            }
        }
        Ok(())
    }
    pub fn remove_file(&mut self, p: &Path) -> Result<()> {
        let k = key(p);
        match self.get(&k) {
            Some(Entry::File(..)) => {
                self.unset(&k);
                Ok(())
            }
            Some(Entry::Dir) => Err(Error::other(format!("{k} is a folder"))),
            None => Err(missing(&k)),
        }
    }
    pub fn remove_dir_all(&mut self, p: &Path) -> Result<()> {
        let k = key(p);
        if !matches!(self.entries.get(&k), Some(Entry::Dir)) {
            return Err(missing(&k));
        }
        for t in self.tree(&k) {
            self.unset(&t);
        }
        Ok(())
    }
    pub fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
        let (a, b) = (key(from), key(to));
        let source = self.entries.get(&a).cloned().ok_or_else(|| missing(&a))?;
        self.need_parent(&b)?;
        if a == b {
            return Ok(());
        }
        if b.starts_with(&format!("{a}/")) {
            return Err(Error::new(ErrorKind::InvalidInput, "cannot move a folder into itself"));
        }
        match (&source, self.get(&b)) {
            (Entry::File(..), Some(Entry::Dir)) | (Entry::Dir, Some(Entry::File(..))) => return Err(Error::other(format!("{b} is in the way"))),
            (Entry::Dir, Some(Entry::Dir)) if self.tree(&b).len() > 1 => return Err(Error::other(format!("{b} is not empty"))),
            _ => {}
        }
        for t in self.tree(&a) {
            let e = self.unset(&t).expect("listed entry");
            self.set(format!("{b}{}", &t[a.len()..]), e);
        }
        Ok(())
    }
    /// Direct children: full path and entry.
    pub fn read_dir(&self, p: &Path) -> Result<Vec<(String, Entry)>> {
        let k = key(p);
        if !matches!(self.get(&k), Some(Entry::Dir)) {
            return Err(missing(&k));
        }
        let below = format!("{k}/");
        Ok(self
            .entries
            .range(below.clone()..)
            .take_while(|(p, _)| p.starts_with(&below))
            .filter(|(p, _)| !p[below.len()..].contains('/'))
            .map(|(p, e)| (p.clone(), e.clone()))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> &Path {
        Path::new(s)
    }

    #[test]
    fn files_need_their_folder_and_report_changes() {
        let mut fs = MemFs::default();
        assert_eq!(fs.write(p("/a/b.txt"), b"x", 1).unwrap_err().kind(), ErrorKind::NotFound);
        fs.create_dir_all(p("/a/c")).unwrap();
        fs.write(p("/a/./c/../b.txt"), b"x", 1).unwrap();
        assert_eq!(&*fs.read(p("/a/b.txt")).unwrap(), b"x");
        assert_eq!(fs.take_changes(), ["/a", "/a/b.txt", "/a/c"]);
        assert!(fs.take_changes().is_empty());
        assert_eq!(fs.read(p("/nope")).unwrap_err().kind(), ErrorKind::NotFound);
        assert_eq!(fs.create_dir(p("/a")).unwrap_err().kind(), ErrorKind::AlreadyExists);
    }

    #[test]
    fn listing_and_removing_do_not_touch_similar_names() {
        let mut fs = MemFs::default();
        for d in ["/lib/x/deep", "/lib/x-2", "/lib/x.old"] {
            fs.create_dir_all(p(d)).unwrap();
        }
        fs.write(p("/lib/x/f"), b"1", 1).unwrap();
        let names = |fs: &MemFs, d: &str| fs.read_dir(p(d)).unwrap().into_iter().map(|e| e.0).collect::<Vec<_>>();
        assert_eq!(names(&fs, "/lib"), ["/lib/x", "/lib/x-2", "/lib/x.old"]);
        assert_eq!(names(&fs, "/lib/x"), ["/lib/x/deep", "/lib/x/f"]);
        fs.remove_dir_all(p("/lib/x")).unwrap();
        assert_eq!(names(&fs, "/lib"), ["/lib/x-2", "/lib/x.old"]);
    }

    #[test]
    fn renaming_moves_whole_folders_and_replaces_files() {
        let mut fs = MemFs::default();
        fs.create_dir_all(p("/a/sub")).unwrap();
        fs.create_dir_all(p("/t")).unwrap();
        fs.write(p("/a/sub/f"), b"1", 1).unwrap();
        fs.take_changes();
        fs.rename(p("/a"), p("/t/b")).unwrap();
        assert_eq!(&*fs.read(p("/t/b/sub/f")).unwrap(), b"1");
        assert!(fs.get("/a/sub/f").is_none());
        assert_eq!(fs.take_changes().len(), 6, "old and new paths are both reported");
        fs.write(p("/t/g.tmp"), b"2", 2).unwrap();
        fs.rename(p("/t/g.tmp"), p("/t/b/sub/f")).unwrap();
        assert_eq!(&*fs.read(p("/t/b/sub/f")).unwrap(), b"2");
        assert!(fs.rename(p("/t"), p("/t/b/in")).is_err());
        assert!(fs.rename(p("/gone"), p("/t/x")).is_err());
    }
}
