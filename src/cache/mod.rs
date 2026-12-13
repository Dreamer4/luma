//! Byte-budgeted LRU cache of decoded images (the "RAM tier").

use crate::image::Decoded;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Entry {
    img: Arc<Decoded>,
    tick: u64,
}

pub struct RamCache {
    map: HashMap<PathBuf, Entry>,
    bytes: usize,
    budget: usize,
    tick: u64,
}

impl RamCache {
    pub fn new(budget_bytes: usize) -> Self {
        Self { map: HashMap::new(), bytes: 0, budget: budget_bytes, tick: 0 }
    }

    pub fn set_budget(&mut self, budget_bytes: usize) {
        self.budget = budget_bytes;
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn budget(&self) -> usize {
        self.budget
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Returns the cached image if it is still current on disk.
    pub fn get(&mut self, path: &Path) -> Option<Arc<Decoded>> {
        let stale = {
            let e = self.map.get(path)?;
            is_stale(path, &e.img)
        };
        if stale {
            self.remove(path);
            return None;
        }
        self.tick += 1;
        let tick = self.tick;
        let e = self.map.get_mut(path)?;
        e.tick = tick;
        Some(e.img.clone())
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.map.contains_key(path)
    }

    pub fn insert(&mut self, path: PathBuf, img: Arc<Decoded>) {
        self.tick += 1;
        self.bytes += img.byte_size();
        if let Some(old) = self.map.insert(path, Entry { img, tick: self.tick }) {
            self.bytes -= old.img.byte_size();
        }
    }

    pub fn remove(&mut self, path: &Path) {
        if let Some(e) = self.map.remove(path) {
            self.bytes -= e.img.byte_size();
        }
    }

    /// Evict least-recently-used entries until under budget. Entries in `pinned` are kept
    /// even if that means exceeding the budget (the current image must stay available).
    pub fn evict(&mut self, pinned: &[&Path]) {
        while self.bytes > self.budget {
            let victim = self
                .map
                .iter()
                .filter(|(p, _)| !pinned.iter().any(|k| *k == p.as_path()))
                .min_by_key(|(_, e)| e.tick)
                .map(|(p, _)| p.clone());
            match victim {
                Some(p) => self.remove(&p),
                None => break,
            }
        }
    }
}

fn is_stale(path: &Path, img: &Decoded) -> bool {
    match std::fs::metadata(path) {
        Ok(md) => md.len() != img.meta.file_size || md.modified().ok() != img.meta.modified,
        Err(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{Content, ImageMeta};

    fn fake(path: &Path, bytes: usize) -> Arc<Decoded> {
        let md = std::fs::metadata(path).unwrap();
        Arc::new(Decoded {
            meta: ImageMeta {
                path: path.to_path_buf(),
                file_size: md.len(),
                modified: md.modified().ok(),
                format: "T".into(),
                width: 1,
                height: 1,
                has_alpha: false,
                frames: 1,
                reduced: false,
                color_managed: false,
                exif: vec![],
            },
            tex_width: 1,
            tex_height: 1,
            content: Content::Still { mips: vec![vec![0; bytes]] },
        })
    }

    #[test]
    fn lru_eviction_respects_pins_and_budget() {
        let dir = std::env::temp_dir().join(format!("luma-cache-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths: Vec<PathBuf> = (0..4).map(|i| dir.join(format!("{i}.bin"))).collect();
        for p in &paths {
            std::fs::write(p, b"x").unwrap();
        }
        let mut c = RamCache::new(250);
        for p in &paths {
            c.insert(p.clone(), fake(p, 100));
        }
        c.get(&paths[0]); // 0 becomes most recent
        c.evict(&[paths[1].as_path()]);
        assert!(c.bytes() <= 250);
        assert!(c.contains(&paths[1]), "pinned entry survives");
        assert!(c.contains(&paths[0]), "recently used entry survives");
        assert!(!c.contains(&paths[2]));
        std::fs::write(&paths[0], b"changed on disk").unwrap();
        assert!(c.get(&paths[0]).is_none(), "stale entries are dropped");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
