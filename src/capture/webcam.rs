use crate::types::RgbaFrame;
use nokhwa::pixel_format::RgbAFormat;
use nokhwa::utils::{ApiBackend, CameraIndex, RequestedFormat, RequestedFormatType};
use nokhwa::Camera;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct WebcamInfo {
    pub index: usize,
    pub label: String,
}

pub fn list_webcams() -> Vec<WebcamInfo> {
    match nokhwa::query(ApiBackend::Auto) {
        Ok(list) => list
            .into_iter()
            .enumerate()
            .map(|(index, info)| WebcamInfo {
                index,
                label: format!("Kamera {}: {}", index + 1, info.human_name()),
            })
            .collect(),
        Err(_) => Vec::new(),
    }
}

pub struct WebcamCapturer {
    latest_frame: Arc<Mutex<Option<Arc<RgbaFrame>>>>,
    status: Arc<Mutex<String>>,
    selected_idx: Arc<AtomicUsize>,
    enabled: Arc<AtomicBool>,
    reopen_requested: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl WebcamCapturer {
    pub fn start(initial_idx: usize, initial_enabled: bool) -> Self {
        let latest_frame = Arc::new(Mutex::new(None));
        let status = Arc::new(Mutex::new("Menunggu kamera...".to_string()));
        let selected_idx = Arc::new(AtomicUsize::new(initial_idx));
        let enabled = Arc::new(AtomicBool::new(initial_enabled));
        let reopen_requested = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let lf = Arc::clone(&latest_frame);
        let st = Arc::clone(&status);
        let idx_arc = Arc::clone(&selected_idx);
        let en = Arc::clone(&enabled);
        let reopen = Arc::clone(&reopen_requested);
        let stop = Arc::clone(&stop_flag);

        let handle = thread::Builder::new()
            .name("webcam-capture".into())
            .spawn(move || {
                let mut camera: Option<Camera> = None;

                while !stop.load(Ordering::Relaxed) {
                    if !en.load(Ordering::Relaxed) {
                        if camera.is_some() {
                            camera = None;
                            if let Ok(mut g) = lf.lock() {
                                *g = None;
                            }
                        }
                        if let Ok(mut g) = st.lock() {
                            *g = "Kamera Pemateri Nonaktif".to_string();
                        }
                        thread::sleep(Duration::from_millis(120));
                        continue;
                    }

                    if reopen.swap(false, Ordering::Relaxed) {
                        camera = None;
                    }

                    if camera.is_none() {
                        let idx = idx_arc.load(Ordering::Relaxed) as u32;
                        let requested = RequestedFormat::new::<RgbAFormat>(
                            RequestedFormatType::AbsoluteHighestFrameRate,
                        );
                        match Camera::new(CameraIndex::Index(idx), requested) {
                            Ok(mut cam) => {
                                if let Err(err) = cam.open_stream() {
                                    if let Ok(mut g) = st.lock() {
                                        *g = format!("Gagal buka stream kamera: {}", err);
                                    }
                                    thread::sleep(Duration::from_millis(800));
                                    continue;
                                }
                                let res = cam.resolution();
                                if let Ok(mut g) = st.lock() {
                                    *g = format!("Pemateri Aktif ({}x{})", res.width(), res.height());
                                }
                                camera = Some(cam);
                            }
                            Err(err) => {
                                if let Ok(mut g) = st.lock() {
                                    *g = format!("Kamera tidak tersedia: {}", err);
                                }
                                thread::sleep(Duration::from_millis(1000));
                                continue;
                            }
                        }
                    }

                    if let Some(cam) = camera.as_mut() {
                        match cam.frame() {
                            Ok(buffer) => match buffer.decode_image::<RgbAFormat>() {
                                Ok(img) => {
                                    let w = img.width();
                                    let h = img.height();
                                    let frame = Arc::new(RgbaFrame::new(w, h, img.into_raw()));
                                    if let Ok(mut guard) = lf.lock() {
                                        *guard = Some(frame);
                                    }
                                }
                                Err(err) => {
                                    if let Ok(mut g) = st.lock() {
                                        *g = format!("Decode frame gagal: {}", err);
                                    }
                                }
                            },
                            Err(err) => {
                                if let Ok(mut g) = st.lock() {
                                    *g = format!("Kamera terputus: {}", err);
                                }
                                camera = None;
                                thread::sleep(Duration::from_millis(500));
                            }
                        }
                    }

                    thread::sleep(Duration::from_millis(16));
                }
            })
            .ok();

        Self {
            latest_frame,
            status,
            selected_idx,
            enabled,
            reopen_requested,
            stop_flag,
            handle,
        }
    }

    pub fn set_webcam(&self, idx: usize) {
        self.selected_idx.store(idx, Ordering::Relaxed);
        self.reopen_requested.store(true, Ordering::Relaxed);
    }

    pub fn set_enabled(&self, val: bool) {
        self.enabled.store(val, Ordering::Relaxed);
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

impl Drop for WebcamCapturer {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
