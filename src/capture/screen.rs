use crate::types::RgbaFrame;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct MonitorInfo {
    pub index: usize,
    pub label: String,
}

pub fn list_monitors() -> Vec<MonitorInfo> {
    match xcap::Monitor::all() {
        Ok(monitors) => monitors
            .into_iter()
            .enumerate()
            .map(|(index, m)| {
                let w = m.width().unwrap_or(0);
                let h = m.height().unwrap_or(0);
                let name = m
                    .name()
                    .unwrap_or_else(|_| format!("Monitor {}", index + 1));
                MonitorInfo {
                    index,
                    label: format!("Layar {}: {} ({}x{})", index + 1, name, w, h),
                }
            })
            .collect(),
        Err(_) => Vec::new(),
    }
}

pub struct ScreenCapturer {
    latest_frame: Arc<Mutex<Option<Arc<RgbaFrame>>>>,
    status: Arc<Mutex<String>>,
    selected_monitor: Arc<AtomicUsize>,
    enabled: Arc<AtomicBool>,
    target_fps: Arc<AtomicUsize>,
    stop_flag: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl ScreenCapturer {
    pub fn start(initial_monitor: usize, initial_enabled: bool, initial_fps: u32) -> Self {
        let latest_frame = Arc::new(Mutex::new(None));
        let status = Arc::new(Mutex::new("Siap".to_string()));
        let selected_monitor = Arc::new(AtomicUsize::new(initial_monitor));
        let enabled = Arc::new(AtomicBool::new(initial_enabled));
        let target_fps = Arc::new(AtomicUsize::new(initial_fps.max(5) as usize));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let lf = Arc::clone(&latest_frame);
        let st = Arc::clone(&status);
        let mon_idx = Arc::clone(&selected_monitor);
        let en = Arc::clone(&enabled);
        let fps = Arc::clone(&target_fps);
        let stop = Arc::clone(&stop_flag);

        let handle = thread::Builder::new()
            .name("screen-capture".into())
            .spawn(move || {
                let mut cached_monitors = xcap::Monitor::all().unwrap_or_default();
                let mut last_refresh = Instant::now();

                while !stop.load(Ordering::Relaxed) {
                    let frame_budget = Duration::from_secs_f64(
                        1.0 / (fps.load(Ordering::Relaxed).max(5) as f64),
                    );
                    let start = Instant::now();

                    if !en.load(Ordering::Relaxed) {
                        if let Ok(mut g) = st.lock() {
                            *g = "Berbagi Layar Nonaktif".to_string();
                        }
                        thread::sleep(Duration::from_millis(80));
                        continue;
                    }

                    if cached_monitors.is_empty() || last_refresh.elapsed() > Duration::from_secs(5)
                    {
                        if let Ok(list) = xcap::Monitor::all() {
                            cached_monitors = list;
                        }
                        last_refresh = Instant::now();
                    }

                    let idx = mon_idx.load(Ordering::Relaxed);
                    if let Some(monitor) = cached_monitors.get(idx).or_else(|| cached_monitors.first())
                    {
                        match monitor.capture_image() {
                            Ok(img) => {
                                let w = img.width();
                                let h = img.height();
                                let frame = Arc::new(RgbaFrame::new(w, h, img.into_raw()));
                                if let Ok(mut guard) = lf.lock() {
                                    *guard = Some(frame);
                                }
                                if let Ok(mut g) = st.lock() {
                                    *g = format!("Layar Aktif ({}x{})", w, h);
                                }
                            }
                            Err(err) => {
                                if let Ok(mut g) = st.lock() {
                                    *g = format!("Gagal tangkap layar: {}", err);
                                }
                                thread::sleep(Duration::from_millis(200));
                            }
                        }
                    } else {
                        if let Ok(mut g) = st.lock() {
                            *g = "Tidak ada monitor terdeteksi".to_string();
                        }
                        thread::sleep(Duration::from_millis(250));
                    }

                    let elapsed = start.elapsed();
                    if elapsed < frame_budget {
                        thread::sleep(frame_budget - elapsed);
                    }
                }
            })
            .ok();

        Self {
            latest_frame,
            status,
            selected_monitor,
            enabled,
            target_fps,
            stop_flag,
            handle,
        }
    }

    pub fn set_monitor(&self, idx: usize) {
        self.selected_monitor.store(idx, Ordering::Relaxed);
    }

    pub fn set_enabled(&self, val: bool) {
        self.enabled.store(val, Ordering::Relaxed);
        if !val {
            if let Ok(mut guard) = self.latest_frame.lock() {
                *guard = None;
            }
        }
    }

    pub fn set_fps(&self, fps: u32) {
        self.target_fps.store(fps.max(5) as usize, Ordering::Relaxed);
    }

    pub fn latest_frame(&self) -> Option<Arc<RgbaFrame>> {
        self.latest_frame.lock().ok().and_then(|g| g.clone())
    }

    pub fn status(&self) -> String {
        self.status
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "-".to_string())
    }
}

impl Drop for ScreenCapturer {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
