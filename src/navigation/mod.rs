//! Folder sequence navigation.

use crate::settings::SortOrder;
use std::path::{Path, PathBuf};

pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "jfif", "png", "webp", "avif", "gif", "bmp", "tif", "tiff", "ico", "svg",
];

pub fn is_supported(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| SUPPORTED_EXTENSIONS.iter().any(|s| s.eq_ignore_ascii_case(e)))
        .unwrap_or(false)
}

#[derive(Default)]
pub struct Folder {
    pub sort: SortOrder,
    dir: Option<PathBuf>,
    files: Vec<PathBuf>,
    index: usize,
}

impl Folder {
    pub fn len(&self) -> usize {
        self.files.len()
    }
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
    pub fn index(&self) -> usize {
        self.index
    }
    pub fn files(&self) -> &[PathBuf] {
        &self.files
    }
    pub fn current(&self) -> Option<&Path> {
        self.files.get(self.index).map(|p| p.as_path())
    }
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// Scan a directory; selects the first image. Returns false if none found.
    pub fn open_dir(&mut self, dir: &Path) -> bool {
        self.dir = Some(dir.to_path_buf());
        self.files = scan_dir(dir, self.sort);
        self.index = 0;
        !self.files.is_empty()
    }

    /// Open a file: scans its folder and selects it. The file is included even if its
    /// extension is unknown (the decoder sniffs content).
    pub fn open_file(&mut self, file: &Path) {
        let dir = file.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
        let mut files = scan_dir(&dir, self.sort);
        let pos = files.iter().position(|p| same_file(p, file));
        let index = match pos {
            Some(i) => i,
            None => {
                files.push(file.to_path_buf());
                sort_files(&mut files, self.sort);
                files.iter().position(|p| p == file).unwrap_or(0)
            }
        };
        self.dir = Some(dir);
        self.files = files;
        self.index = index;
    }

    /// Re-read the directory (keeps the current file selected when still present).
    pub fn refresh(&mut self) {
        let Some(dir) = self.dir.clone() else { return };
        let current = self.current().map(|p| p.to_path_buf());
        let files = scan_dir(&dir, self.sort);
        if files == self.files {
            return;
        }
        self.index = current
            .as_ref()
            .and_then(|c| files.iter().position(|p| p == c))
            .unwrap_or_else(|| self.index.min(files.len().saturating_sub(1)));
        self.files = files;
    }

    /// Change the ordering, keeping the current image selected.
    pub fn set_sort(&mut self, sort: SortOrder) {
        if self.sort == sort {
            return;
        }
        self.sort = sort;
        let Some(dir) = self.dir.clone() else { return };
        let current = self.current().map(|p| p.to_path_buf());
        self.files = scan_dir(&dir, sort);
        self.index = current.and_then(|c| self.files.iter().position(|p| *p == c)).unwrap_or(0);
    }

    /// Drop the current file from the list (after it was deleted); the next image (or the
    /// previous one at the end) becomes current. Returns false when the folder is now empty.
    pub fn remove_current(&mut self) -> bool {
        if self.index < self.files.len() {
            self.files.remove(self.index);
        }
        self.index = self.index.min(self.files.len().saturating_sub(1));
        !self.files.is_empty()
    }

    pub fn set_index(&mut self, i: usize) -> bool {
        if i < self.files.len() {
            self.index = i;
            true
        } else {
            false
        }
    }

    /// Index reached by moving `delta` steps, optionally wrapping.
    pub fn offset_index(&self, delta: isize, wrap: bool) -> Option<usize> {
        let n = self.files.len() as isize;
        if n == 0 {
            return None;
        }
        let target = self.index as isize + delta;
        if wrap {
            Some(target.rem_euclid(n) as usize)
        } else if (0..n).contains(&target) {
            Some(target as usize)
        } else {
            None
        }
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    a == b || (a.file_name() == b.file_name() && a.parent() == b.parent())
}

fn name_cmp(a: &Path, b: &Path) -> std::cmp::Ordering {
    let an = a.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let bn = b.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    crate::platform::compare_names(&an, &bn)
}

fn sort_files(files: &mut Vec<PathBuf>, sort: SortOrder) {
    match sort {
        SortOrder::Name => files.sort_by(|a, b| name_cmp(a, b)),
        SortOrder::NameDesc => files.sort_by(|a, b| name_cmp(b, a)),
        SortOrder::Modified | SortOrder::ModifiedDesc | SortOrder::Size => {
            let mut keyed: Vec<(u128, PathBuf)> = files
                .drain(..)
                .map(|p| {
                    let md = std::fs::metadata(&p).ok();
                    let key = match sort {
                        SortOrder::Size => md.as_ref().map(|m| m.len() as u128).unwrap_or(0),
                        _ => md
                            .and_then(|m| m.modified().ok())
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_nanos())
                            .unwrap_or(0),
                    };
                    (key, p)
                })
                .collect();
            keyed.sort_by(|(ka, a), (kb, b)| {
                let o = ka.cmp(kb);
                let o = if sort == SortOrder::ModifiedDesc { o.reverse() } else { o };
                o.then_with(|| name_cmp(a, b))
            });
            files.extend(keyed.into_iter().map(|(_, p)| p));
        }
    }
}

fn scan_dir(dir: &Path, sort: SortOrder) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
            .map(|e| e.path())
            .filter(|p| is_supported(p))
            .collect(),
        Err(e) => {
            tracing::warn!("cannot read {}: {e}", dir.display());
            Vec::new()
        }
    };
    sort_files(&mut files, sort);
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("luma-nav-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for n in ["b10.png", "b2.png", "a.JPG", "notes.txt", "c.svg"] {
            std::fs::write(d.join(n), b"x").unwrap();
        }
        d
    }

    #[test]
    fn scans_and_sorts() {
        let d = make_dir();
        let mut f = Folder::default();
        f.open_file(&d.join("b2.png"));
        let names: Vec<_> = f.files().iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, vec!["a.JPG", "b2.png", "b10.png", "c.svg"]);
        assert_eq!(f.index(), 1);
        assert_eq!(f.offset_index(-2, true), Some(3));
        assert_eq!(f.offset_index(-2, false), None);
        assert_eq!(f.offset_index(1, false), Some(2));
        let _ = std::fs::remove_dir_all(&d);
    }
}
