//! A small prioritized worker pool. The queue can be replaced wholesale, which makes
//! "cancel everything that is no longer relevant" (fast navigation) trivial.

use crossbeam_channel::{unbounded, Receiver, Sender};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

struct State {
    queue: Vec<(PathBuf, u32)>,
    inflight: HashSet<PathBuf>,
    shutdown: bool,
}

struct Shared {
    state: Mutex<State>,
    cv: Condvar,
}

pub struct JobPool<R: Send + 'static> {
    shared: Arc<Shared>,
    rx: Receiver<(PathBuf, R)>,
    handles: Vec<std::thread::JoinHandle<()>>,
}

impl<R: Send + 'static> JobPool<R> {
    pub fn new(
        name: &str,
        threads: usize,
        wake: Arc<dyn Fn() + Send + Sync>,
        work: Arc<dyn Fn(&Path) -> R + Send + Sync>,
    ) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State { queue: Vec::new(), inflight: HashSet::new(), shutdown: false }),
            cv: Condvar::new(),
        });
        let (tx, rx): (Sender<(PathBuf, R)>, _) = unbounded();
        let mut handles = Vec::new();
        for i in 0..threads.max(1) {
            let shared = shared.clone();
            let tx = tx.clone();
            let wake = wake.clone();
            let work = work.clone();
            let handle = std::thread::Builder::new()
                .name(format!("{name}-{i}"))
                .spawn(move || loop {
                    let job = {
                        let mut st = shared.state.lock().unwrap();
                        loop {
                            if st.shutdown {
                                return;
                            }
                            // Lowest priority number first.
                            if let Some(pos) = st
                                .queue
                                .iter()
                                .enumerate()
                                .min_by_key(|(_, (_, p))| *p)
                                .map(|(i, _)| i)
                            {
                                let (path, _) = st.queue.swap_remove(pos);
                                st.inflight.insert(path.clone());
                                break path;
                            }
                            st = shared.cv.wait(st).unwrap();
                        }
                    };
                    let result = work(&job);
                    shared.state.lock().unwrap().inflight.remove(&job);
                    if tx.send((job, result)).is_err() {
                        return;
                    }
                    wake();
                })
                .expect("failed to spawn worker thread");
            handles.push(handle);
        }
        Self { shared, rx, handles }
    }

    /// Replace the pending queue. Jobs already running are left alone and not duplicated.
    pub fn set_jobs(&self, jobs: Vec<(PathBuf, u32)>) {
        let mut st = self.shared.state.lock().unwrap();
        let jobs: Vec<_> = jobs.into_iter().filter(|(p, _)| !st.inflight.contains(p)).collect();
        st.queue = jobs;
        drop(st);
        self.shared.cv.notify_all();
    }

    pub fn is_inflight_or_queued(&self, path: &Path) -> bool {
        let st = self.shared.state.lock().unwrap();
        st.inflight.contains(path) || st.queue.iter().any(|(p, _)| p == path)
    }

    pub fn drain(&self) -> Vec<(PathBuf, R)> {
        self.rx.try_iter().collect()
    }
}

impl<R: Send + 'static> Drop for JobPool<R> {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap().shutdown = true;
        self.shared.cv.notify_all();
        // Do not join: a worker may be in the middle of a long decode and we want to exit now.
        self.handles.clear();
    }
}
