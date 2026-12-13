//! Background thumbnail generation and an LRU of GPU-backed egui textures.

use crate::decoder::{self, Thumb};
use crate::utils::pool::JobPool;
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const THUMB_SIZE: u32 = 160;
const MAX_TEXTURES: usize = 512;

enum State {
    Ready(TextureHandle, u64),
    Failed,
}

pub struct Thumbnails {
    pool: JobPool<Result<Thumb, String>>,
    states: HashMap<PathBuf, State>,
    tick: u64,
    last_wanted: Vec<PathBuf>,
}

impl Thumbnails {
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let work: Arc<dyn Fn(&Path) -> Result<Thumb, String> + Send + Sync> =
            Arc::new(|p: &Path| decoder::thumbnail(p, THUMB_SIZE));
        Self { pool: JobPool::new("thumbs", 2, wake, work), states: HashMap::new(), tick: 0, last_wanted: Vec::new() }
    }

    /// Collect finished thumbnails. Returns true if anything changed.
    pub fn poll(&mut self, ctx: &Context) -> bool {
        let mut changed = false;
        for (path, result) in self.pool.drain() {
            self.tick += 1;
            match result {
                Ok(t) => {
                    let img = ColorImage::from_rgba_premultiplied([t.width as usize, t.height as usize], &t.rgba);
                    let handle = ctx.load_texture(format!("thumb:{}", path.display()), img, TextureOptions::LINEAR);
                    self.states.insert(path, State::Ready(handle, self.tick));
                }
                Err(e) => {
                    tracing::debug!("thumbnail failed for {}: {e}", path.display());
                    self.states.insert(path, State::Failed);
                }
            }
            changed = true;
        }
        changed
    }

    /// Declare which thumbnails are needed, most important first.
    pub fn want(&mut self, wanted: Vec<PathBuf>) {
        if wanted == self.last_wanted {
            return;
        }
        let jobs: Vec<(PathBuf, u32)> = wanted
            .iter()
            .enumerate()
            .filter(|(_, p)| !self.states.contains_key(*p))
            .map(|(i, p)| (p.clone(), i as u32))
            .collect();
        self.pool.set_jobs(jobs);
        self.last_wanted = wanted;
        self.evict();
    }

    pub fn get(&mut self, path: &Path) -> Option<TextureHandle> {
        self.tick += 1;
        let t = self.tick;
        match self.states.get_mut(path) {
            Some(State::Ready(h, last)) => {
                *last = t;
                Some(h.clone())
            }
            _ => None,
        }
    }

    pub fn failed(&self, path: &Path) -> bool {
        matches!(self.states.get(path), Some(State::Failed))
    }

    pub fn forget_all(&mut self) {
        self.states.clear();
        self.last_wanted.clear();
    }

    fn evict(&mut self) {
        if self.states.len() <= MAX_TEXTURES {
            return;
        }
        let mut by_age: Vec<_> = self
            .states
            .iter()
            .filter(|(p, _)| !self.last_wanted.contains(p))
            .map(|(p, s)| (p.clone(), if let State::Ready(_, t) = s { *t } else { 0 }))
            .collect();
        by_age.sort_by_key(|(_, t)| *t);
        let excess = self.states.len() - MAX_TEXTURES;
        for (p, _) in by_age.into_iter().take(excess) {
            self.states.remove(&p);
        }
    }
}
