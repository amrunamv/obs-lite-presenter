use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use hound::{SampleFormat, WavSpec, WavWriter};
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub struct AudioDeviceInfo {
    pub index: usize,
    pub label: String,
}

pub fn list_input_devices() -> Vec<AudioDeviceInfo> {
    let host = cpal::default_host();
    match host.input_devices() {
        Ok(devices) => devices
            .enumerate()
            .map(|(index, d)| {
                let name = d.name().unwrap_or_else(|_| format!("Mikrofon {}", index + 1));
                AudioDeviceInfo { index, label: name }
            })
            .collect(),
        Err(_) => Vec::new(),
    }
}

pub struct AudioCapturer {
    level_bits: Arc<AtomicU32>,
    muted: Arc<AtomicBool>,
    gain_bits: Arc<AtomicU32>,
    writer: Arc<Mutex<Option<WavWriter<BufWriter<File>>>>>,
    status: Arc<Mutex<String>>,
    sample_rate: Arc<AtomicU32>,
    channels: Arc<AtomicU32>,
    _stream: Option<cpal::Stream>,
}

impl AudioCapturer {
    pub fn start(device_idx: usize, muted: bool, gain: f32) -> Self {
        let level_bits = Arc::new(AtomicU32::new(0.0f32.to_bits()));
        let muted_arc = Arc::new(AtomicBool::new(muted));
        let gain_bits = Arc::new(AtomicU32::new(gain.to_bits()));
        let writer = Arc::new(Mutex::new(None));
        let status = Arc::new(Mutex::new("Menunggu mikrofon...".to_string()));
        let sample_rate = Arc::new(AtomicU32::new(48000));
        let channels = Arc::new(AtomicU32::new(1));

        let stream = Self::open_stream(
            device_idx,
            Arc::clone(&level_bits),
            Arc::clone(&muted_arc),
            Arc::clone(&gain_bits),
            Arc::clone(&writer),
            Arc::clone(&status),
            Arc::clone(&sample_rate),
            Arc::clone(&channels),
        );

        Self {
            level_bits,
            muted: muted_arc,
            gain_bits,
            writer,
            status,
            sample_rate,
            channels,
            _stream: stream,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn open_stream(
        device_idx: usize,
        level_bits: Arc<AtomicU32>,
        muted: Arc<AtomicBool>,
        gain_bits: Arc<AtomicU32>,
        writer: Arc<Mutex<Option<WavWriter<BufWriter<File>>>>>,
        status: Arc<Mutex<String>>,
        sample_rate_out: Arc<AtomicU32>,
        channels_out: Arc<AtomicU32>,
    ) -> Option<cpal::Stream> {
        let host = cpal::default_host();
        let mut devices: Vec<cpal::Device> = host.input_devices().ok()?.collect();
        if devices.is_empty() {
            if let Ok(mut g) = status.lock() {
                *g = "Tidak ada mikrofon".to_string();
            }
            return None;
        }
        let idx = device_idx.min(devices.len() - 1);
        let device = devices.remove(idx);
        let dev_name = device.name().unwrap_or_else(|_| "Mikrofon".to_string());
        let config = match device.default_input_config() {
            Ok(c) => c,
            Err(err) => {
                if let Ok(mut g) = status.lock() {
                    *g = format!("Gagal baca konfigurasi mic: {}", err);
                }
                return None;
            }
        };

        let sr = config.sample_rate().0;
        let ch = config.channels() as u32;
        sample_rate_out.store(sr, Ordering::Relaxed);
        channels_out.store(ch, Ordering::Relaxed);

        let err_fn = {
            let st = Arc::clone(&status);
            move |err| {
                if let Ok(mut g) = st.lock() {
                    *g = format!("Audio error: {}", err);
                }
            }
        };

        let stream_res = match config.sample_format() {
            cpal::SampleFormat::F32 => device.build_input_stream(
                &config.into(),
                move |data: &[f32], _| {
                    Self::process_samples_f32(data, &level_bits, &muted, &gain_bits, &writer);
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_input_stream(
                &config.into(),
                move |data: &[i16], _| {
                    let f32_buf: Vec<f32> =
                        data.iter().map(|&s| s as f32 / i16::MAX as f32).collect();
                    Self::process_samples_f32(&f32_buf, &level_bits, &muted, &gain_bits, &writer);
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::U16 => device.build_input_stream(
                &config.into(),
                move |data: &[u16], _| {
                    let f32_buf: Vec<f32> = data
                        .iter()
                        .map(|&s| (s as f32 - 32768.0) / 32768.0)
                        .collect();
                    Self::process_samples_f32(&f32_buf, &level_bits, &muted, &gain_bits, &writer);
                },
                err_fn,
                None,
            ),
            _ => return None,
        };

        match stream_res {
            Ok(stream) => {
                if stream.play().is_ok() {
                    if let Ok(mut g) = status.lock() {
                        *g = format!("Mic Aktif: {}", dev_name);
                    }
                    Some(stream)
                } else {
                    None
                }
            }
            Err(err) => {
                if let Ok(mut g) = status.lock() {
                    *g = format!("Gagal buka mic: {}", err);
                }
                None
            }
        }
    }

    fn process_samples_f32(
        data: &[f32],
        level_bits: &AtomicU32,
        muted: &AtomicBool,
        gain_bits: &AtomicU32,
        writer: &Mutex<Option<WavWriter<BufWriter<File>>>>,
    ) {
        if data.is_empty() {
            return;
        }
        let is_muted = muted.load(Ordering::Relaxed);
        let gain = f32::from_bits(gain_bits.load(Ordering::Relaxed));

        let mut sum_sq = 0.0f32;
        if !is_muted {
            for &s in data {
                let v = (s * gain).clamp(-1.0, 1.0);
                sum_sq += v * v;
            }
        }
        let rms = (sum_sq / data.len() as f32).sqrt();
        // Smooth decay for visual meter
        let prev = f32::from_bits(level_bits.load(Ordering::Relaxed));
        let next = if rms > prev {
            rms
        } else {
            prev * 0.85 + rms * 0.15
        };
        level_bits.store(next.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);

        if let Ok(mut guard) = writer.lock() {
            if let Some(w) = guard.as_mut() {
                for &s in data {
                    let sample = if is_muted {
                        0.0
                    } else {
                        (s * gain).clamp(-1.0, 1.0)
                    };
                    let _ = w.write_sample(sample);
                }
            }
        }
    }

    pub fn select_device(&mut self, device_idx: usize) {
        self._stream = None;
        self._stream = Self::open_stream(
            device_idx,
            Arc::clone(&self.level_bits),
            Arc::clone(&self.muted),
            Arc::clone(&self.gain_bits),
            Arc::clone(&self.writer),
            Arc::clone(&self.status),
            Arc::clone(&self.sample_rate),
            Arc::clone(&self.channels),
        );
    }

    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
    }

    pub fn set_gain(&self, gain: f32) {
        self.gain_bits.store(gain.to_bits(), Ordering::Relaxed);
    }

    pub fn level(&self) -> f32 {
        f32::from_bits(self.level_bits.load(Ordering::Relaxed))
    }

    pub fn status(&self) -> String {
        self.status
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "-".to_string())
    }

    pub fn start_recording_wav(&self, path: &PathBuf) -> bool {
        let spec = WavSpec {
            channels: self.channels.load(Ordering::Relaxed) as u16,
            sample_rate: self.sample_rate.load(Ordering::Relaxed),
            bits_per_sample: 32,
            sample_format: SampleFormat::Float,
        };
        if let Ok(w) = WavWriter::create(path, spec) {
            if let Ok(mut guard) = self.writer.lock() {
                *guard = Some(w);
                return true;
            }
        }
        false
    }

    pub fn stop_recording_wav(&self) {
        if let Ok(mut guard) = self.writer.lock() {
            if let Some(w) = guard.take() {
                let _ = w.finalize();
            }
        }
    }
}
