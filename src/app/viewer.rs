//! Viewer state: current folder/image, loading pipeline, GPU residency, animation.

use crate::cache::RamCache;
use crate::decoder::{self, DecodeLimits};
use crate::image::view::View;
use crate::image::Decoded;
use crate::image::Content;
use crate::navigation::Folder;
use crate::renderer::ImageRenderer;
use crate::settings::Settings;
use crate::utils::pool::JobPool;
use egui::Vec2;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Anim {
    frame: usize,
    next: Instant,
}

pub struct Viewer {
    pub folder: Folder,
    /// Image the user asked for (may still be loading).
    pub wanted: Option<PathBuf>,
    /// Image currently on screen.
    pub shown: Option<Arc<Decoded>>,
    pub view: View,
    pub error: Option<String>,
    pub loading_since: Option<Instant>,
    pub ram: RamCache,
    loader: JobPool<Result<Decoded, String>>,
    limits: Arc<Mutex<DecodeLimits>>,
    anim: Option<Anim>,
    max_side: u32,
    /// Set when a new image has just been swapped in (app resizes window / title).
    pub just_changed: bool,
}

impl Viewer {
    pub fn new(settings: &Settings, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let limits = Arc::new(Mutex::new(DecodeLimits::new(8192, settings.vram_cache_mb, settings.ram_cache_mb)));
        let l2 = limits.clone();
        let work: Arc<dyn Fn(&Path) -> Result<Decoded, String> + Send + Sync> = Arc::new(move |p: &Path| {
            let lim = *l2.lock().unwrap();
            // A panicking decoder must never take the application down.
            std::panic::catch_unwind(|| decoder::decode(p, &lim))
                .unwrap_or_else(|_| Err("The decoder crashed on this file".to_string()))
        });
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(2, 4) - 1;
        Self {
            folder: Folder::default(),
            wanted: None,
            shown: None,
            view: View::default(),
            error: None,
            loading_since: None,
            ram: RamCache::new((settings.ram_cache_mb as usize) << 20),
            loader: JobPool::new("decode", threads.max(2), wake, work),
            limits,
            anim: None,
            max_side: u32::MAX,
            just_changed: false,
        }
    }

    /// Start decoding the first image right away, in parallel with window and GPU start-up.
    /// The texture size limit is not known yet, so assume the common 16384 and discard the
    /// result later if the GPU turns out to support less (see `tick`).
    pub fn prefetch(&self, path: &Path, settings: &Settings) {
        if path.is_file() {
            self.set_limits(16384, settings);
            self.loader.set_jobs(vec![(path.to_path_buf(), 0)]);
        }
    }

    pub fn set_texture_limit(&mut self, max_side: u32) {
        self.max_side = max_side;
    }

    pub fn set_limits(&self, max_side: u32, settings: &Settings) {
        *self.limits.lock().unwrap() = DecodeLimits::new(max_side, settings.vram_cache_mb, settings.ram_cache_mb);
    }

    pub fn open_path(&mut self, path: &Path, gpu: &mut ImageRenderer, device: &wgpu::Device, settings: &Settings) -> bool {
        self.folder.sort = settings.sort_order;
        if path.is_dir() {
            if !self.folder.open_dir(path) {
                self.error = Some("No supported images in this folder".into());
                return false;
            }
        } else {
            self.folder.open_file(path);
        }
        self.request_current(gpu, device, settings);
        true
    }

    pub fn goto(&mut self, index: usize, gpu: &mut ImageRenderer, device: &wgpu::Device, settings: &Settings) {
        if self.folder.set_index(index) {
            self.request_current(gpu, device, settings);
        }
    }

    pub fn step(&mut self, delta: isize, gpu: &mut ImageRenderer, device: &wgpu::Device, settings: &Settings) {
        if let Some(i) = self.folder.offset_index(delta, settings.loop_navigation) {
            self.goto(i, gpu, device, settings);
        }
    }

    fn request_current(&mut self, gpu: &mut ImageRenderer, device: &wgpu::Device, settings: &Settings) {
        let Some(path) = self.folder.current().map(|p| p.to_path_buf()) else { return };
        self.error = None;
        self.wanted = Some(path.clone());
        if let Some(img) = self.ram.get(&path) {
            if !gpu.contains(&path) {
                gpu.begin_upload(device, path.clone(), img);
            }
            gpu.touch(&path);
            self.loading_since = None;
        } else {
            self.loading_since = Some(Instant::now());
        }
        self.schedule(gpu, device, settings);
    }

    /// Paths of the images around the current one, nearest first.
    fn neighbours(&self, settings: &Settings) -> Vec<PathBuf> {
        let mut out = Vec::new();
        if !settings.preload {
            return out;
        }
        let files = self.folder.files();
        let n = files.len() as isize;
        let cur = self.folder.index() as isize;
        for k in 1..=settings.preload_count as isize {
            for d in [k, -k] {
                let i = cur + d;
                let i = if settings.loop_navigation { i.rem_euclid(n.max(1)) } else { i };
                if (0..n).contains(&i) && i != cur {
                    let p = files[i as usize].clone();
                    if !out.contains(&p) {
                        out.push(p);
                    }
                }
            }
        }
        out
    }

    fn schedule(&mut self, gpu: &mut ImageRenderer, device: &wgpu::Device, settings: &Settings) {
        let Some(cur) = self.wanted.clone() else { return };
        let neighbours = self.neighbours(settings);
        let mut jobs = Vec::new();
        if !self.ram.contains(&cur) {
            jobs.push((cur.clone(), 0));
        }
        // Memory-aware: do not preload when the RAM cache is nearly full.
        let room = (self.ram.bytes() as f64) < self.ram.budget() as f64 * 0.85;
        // While the very first image is still decoding, give it every core and all the memory
        // bandwidth: neighbours are queued as soon as it has arrived.
        let first_load = self.shown.is_none() && !self.ram.contains(&cur);
        for (i, p) in neighbours.iter().enumerate() {
            if first_load {
                break;
            }
            if let Some(img) = self.ram.get(p) {
                // Keep the nearest neighbours resident on the GPU for instant switching.
                if i < 2 && !gpu.contains(p) {
                    gpu.begin_upload(device, p.clone(), img);
                }
            } else if room {
                jobs.push((p.clone(), 1 + i as u32));
            }
        }
        self.loader.set_jobs(jobs);
        let mut pinned: Vec<&Path> = vec![cur.as_path()];
        if let Some(s) = &self.shown {
            pinned.push(s.meta.path.as_path());
        }
        for p in neighbours.iter().take(2) {
            pinned.push(p.as_path());
        }
        gpu.evict(&pinned);
        self.ram.evict(&pinned);
    }

    /// Collect finished decodes, stream uploads and swap in the wanted image when ready.
    /// Returns how long until the next animation frame is due, if any.
    pub fn tick(
        &mut self,
        gpu: &mut ImageRenderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        settings: &Settings,
        viewport: Vec2,
    ) -> Option<Duration> {
        let results = self.loader.drain();
        let had_results = !results.is_empty();
        for (path, res) in results {
            match res {
                Ok(img) if img.tex_width > self.max_side || img.tex_height > self.max_side => {
                    // Decoded for a larger texture limit than this GPU has: decode again.
                    tracing::debug!("discarding oversize prefetch {}", path.display());
                    if self.wanted.as_deref() == Some(path.as_path()) {
                        self.schedule(gpu, device, settings);
                    }
                }
                Ok(img) => {
                    let img = Arc::new(img);
                    self.ram.insert(path.clone(), img.clone());
                    let near = self.wanted.as_deref() == Some(path.as_path())
                        || self.neighbours(settings).iter().take(2).any(|p| *p == path);
                    if near && !gpu.contains(&path) {
                        gpu.begin_upload(device, path, img);
                    }
                }
                Err(e) => {
                    if self.wanted.as_deref() == Some(path.as_path()) {
                        tracing::warn!("failed to open {}: {e}", path.display());
                        self.error = Some(e);
                        self.loading_since = None;
                    }
                }
            }
        }
        if had_results {
            self.schedule(gpu, device, settings);
        }
        gpu.pump_uploads(device, queue);

        if let Some(w) = self.wanted.clone() {
            let shown_is_w = self.shown.as_ref().map(|s| s.meta.path == w).unwrap_or(false);
            if !shown_is_w && gpu.is_ready(&w) {
                if let Some(img) = self.ram.get(&w) {
                    self.view.reset_for_image((img.meta.width, img.meta.height), viewport, settings.enlarge_small_images);
                    self.anim = match &img.content {
                        Content::Animated { frames } if frames.len() > 1 => {
                            Some(Anim { frame: 0, next: Instant::now() + frames[0].delay })
                        }
                        _ => None,
                    };
                    self.shown = Some(img);
                    self.loading_since = None;
                    self.just_changed = true;
                    gpu.touch(&w);
                }
            }
        }

        // Animation.
        let (Some(anim), Some(shown)) = (self.anim.as_mut(), self.shown.as_ref()) else { return None };
        let Content::Animated { frames } = &shown.content else { return None };
        let now = Instant::now();
        if now >= anim.next {
            anim.frame = (anim.frame + 1) % frames.len();
            gpu.write_frame(queue, &shown.meta.path, &frames[anim.frame].rgba);
            anim.next = now + frames[anim.frame].delay;
        }
        Some(anim.next.saturating_duration_since(now))
    }

    pub fn is_busy(&self) -> bool {
        self.loading_since.is_some()
    }

    /// The current image was deleted from disk: drop it from the list and show its neighbour.
    pub fn after_delete(&mut self, gpu: &mut ImageRenderer, device: &wgpu::Device, settings: &Settings) {
        if self.folder.remove_current() {
            self.request_current(gpu, device, settings);
        } else {
            self.shown = None;
            self.wanted = None;
            self.anim = None;
            self.error = None;
            self.loading_since = None;
        }
    }

    pub fn refresh_folder(&mut self) {
        self.folder.refresh();
    }

    pub fn shown_path(&self) -> Option<&Path> {
        self.shown.as_ref().map(|s| s.meta.path.as_path())
    }
}
