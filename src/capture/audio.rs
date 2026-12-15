use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

pub const MIX_SAMPLE_RATE: u32 = 48_000;
const MAX_RING_SAMPLES: usize = 48_000; // 1 second cap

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
    mic_level_bits: Arc<AtomicU32>,
    mic_muted: Arc<AtomicBool>,
    mic_gain_bits: Arc<AtomicU32>,
    mic_ring: Arc<Mutex<VecDeque<f32>>>,
    mic_status: Arc<Mutex<String>>,
    _mic_stream: Option<cpal::Stream>,

    desktop_level_bits: Arc<AtomicU32>,
    desktop_enabled: Arc<AtomicBool>,
    desktop_muted: Arc<AtomicBool>,
    desktop_gain_bits: Arc<AtomicU32>,
    desktop_ring: Arc<Mutex<VecDeque<f32>>>,
    desktop_status: Arc<Mutex<String>>,
    _desktop_stream: Option<cpal::Stream>,

    recording_active: Arc<AtomicBool>,
}

impl AudioCapturer {
    pub fn start(
        mic_idx: usize,
        mic_muted: bool,
        mic_gain: f32,
        desktop_enabled: bool,
        desktop_muted: bool,
        desktop_gain: f32,
    ) -> Self {
        let mic_level_bits = Arc::new(AtomicU32::new(0.0f32.to_bits()));
        let mic_muted_arc = Arc::new(AtomicBool::new(mic_muted));
        let mic_gain_bits = Arc::new(AtomicU32::new(mic_gain.to_bits()));
        let mic_ring = Arc::new(Mutex::new(VecDeque::with_capacity(MIX_SAMPLE_RATE as usize)));
        let mic_status = Arc::new(Mutex::new("Menunggu mikrofon...".to_string()));

        let desktop_level_bits = Arc::new(AtomicU32::new(0.0f32.to_bits()));
        let desktop_enabled_arc = Arc::new(AtomicBool::new(desktop_enabled));
        let desktop_muted_arc = Arc::new(AtomicBool::new(desktop_muted));
        let desktop_gain_bits = Arc::new(AtomicU32::new(desktop_gain.to_bits()));
        let desktop_ring = Arc::new(Mutex::new(VecDeque::with_capacity(MIX_SAMPLE_RATE as usize)));
        let desktop_status = Arc::new(Mutex::new("Menunggu audio desktop...".to_string()));

        let recording_active = Arc::new(AtomicBool::new(false));

        let mic_stream = Self::open_mic_stream(
            mic_idx,
            Arc::clone(&mic_level_bits),
            Arc::clone(&mic_muted_arc),
            Arc::clone(&mic_gain_bits),
            Arc::clone(&mic_ring),
            Arc::clone(&mic_status),
            Arc::clone(&recording_active),
        );

        let desktop_stream = Self::open_desktop_loopback_stream(
            Arc::clone(&desktop_level_bits),
            Arc::clone(&desktop_enabled_arc),
            Arc::clone(&desktop_muted_arc),
            Arc::clone(&desktop_gain_bits),
            Arc::clone(&desktop_ring),
            Arc::clone(&desktop_status),
            Arc::clone(&recording_active),
        );

        Self {
            mic_level_bits,
            mic_muted: mic_muted_arc,
            mic_gain_bits,
            mic_ring,
            mic_status,
            _mic_stream: mic_stream,
            desktop_level_bits,
            desktop_enabled: desktop_enabled_arc,
            desktop_muted: desktop_muted_arc,
            desktop_gain_bits,
            desktop_ring,
            desktop_status,
            _desktop_stream: desktop_stream,
            recording_active,
        }
    }

    fn open_mic_stream(
        device_idx: usize,
        level_bits: Arc<AtomicU32>,
        muted: Arc<AtomicBool>,
        gain_bits: Arc<AtomicU32>,
        ring: Arc<Mutex<VecDeque<f32>>>,
        status: Arc<Mutex<String>>,
        recording_active: Arc<AtomicBool>,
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

        let src_rate = config.sample_rate().0;
        let src_channels = config.channels() as usize;
        let always_true = Arc::new(AtomicBool::new(true));

        let stream = Self::build_stream_for_device(
            &device,
            &config,
            src_rate,
            src_channels,
            always_true,
            muted,
            gain_bits,
            level_bits,
            ring,
            recording_active,
            Arc::clone(&status),
        );

        if stream.is_some() {
            if let Ok(mut g) = status.lock() {
                *g = format!("Mic: {}", dev_name);
            }
        }
        stream
    }

    fn open_desktop_loopback_stream(
        level_bits: Arc<AtomicU32>,
        enabled: Arc<AtomicBool>,
        muted: Arc<AtomicBool>,
        gain_bits: Arc<AtomicU32>,
        ring: Arc<Mutex<VecDeque<f32>>>,
        status: Arc<Mutex<String>>,
        recording_active: Arc<AtomicBool>,
    ) -> Option<cpal::Stream> {
        let host = cpal::default_host();
        let Some(device) = host.default_output_device() else {
            if let Ok(mut g) = status.lock() {
                *g = "Tidak ada speaker default".to_string();
            }
            return None;
        };
        let dev_name = device.name().unwrap_or_else(|_| "Speaker".to_string());
        let config = match device.default_output_config() {
            Ok(c) => c,
            Err(err) => {
                if let Ok(mut g) = status.lock() {
                    *g = format!("Loopback tidak tersedia: {}", err);
                }
                return None;
            }
        };

        let src_rate = config.sample_rate().0;
        let src_channels = config.channels() as usize;

        let stream = Self::build_stream_for_device(
            &device,
            &config,
            src_rate,
            src_channels,
            enabled,
            muted,
            gain_bits,
            level_bits,
            ring,
            recording_active,
            Arc::clone(&status),
        );

        if stream.is_some() {
            if let Ok(mut g) = status.lock() {
                *g = format!("Desktop: {}", dev_name);
            }
        }
        stream
    }

    #[allow(clippy::too_many_arguments)]
    fn build_stream_for_device(
        device: &cpal::Device,
        config: &cpal::SupportedStreamConfig,
        src_rate: u32,
        src_channels: usize,
        enabled: Arc<AtomicBool>,
        muted: Arc<AtomicBool>,
        gain_bits: Arc<AtomicU32>,
        level_bits: Arc<AtomicU32>,
        ring: Arc<Mutex<VecDeque<f32>>>,
        recording_active: Arc<AtomicBool>,
        status: Arc<Mutex<String>>,
    ) -> Option<cpal::Stream> {
        let err_fn = move |err| {
            if let Ok(mut g) = status.lock() {
                *g = format!("Audio error: {}", err);
            }
        };

        let stream_res = match config.sample_format() {
            cpal::SampleFormat::F32 => device.build_input_stream(
                &config.clone().into(),
                move |data: &[f32], _| {
                    Self::process_interleaved(
                        data,
                        src_rate,
                        src_channels,
                        &enabled,
                        &muted,
                        &gain_bits,
                        &level_bits,
                        &ring,
                        &recording_active,
                    );
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_input_stream(
                &config.clone().into(),
                move |data: &[i16], _| {
                    let f32_buf: Vec<f32> =
                        data.iter().map(|&s| s as f32 / i16::MAX as f32).collect();
                    Self::process_interleaved(
                        &f32_buf,
                        src_rate,
                        src_channels,
                        &enabled,
                        &muted,
                        &gain_bits,
                        &level_bits,
                        &ring,
                        &recording_active,
                    );
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::U16 => device.build_input_stream(
                &config.clone().into(),
                move |data: &[u16], _| {
                    let f32_buf: Vec<f32> = data
                        .iter()
                        .map(|&s| (s as f32 - 32768.0) / 32768.0)
                        .collect();
                    Self::process_interleaved(
                        &f32_buf,
                        src_rate,
                        src_channels,
                        &enabled,
                        &muted,
                        &gain_bits,
                        &level_bits,
                        &ring,
                        &recording_active,
                    );
                },
                err_fn,
                None,
            ),
            _ => return None,
        };

        match stream_res {
            Ok(stream) => {
                if stream.play().is_ok() {
                    Some(stream)
                } else {
                    None
                }
            }
            Err(_) => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn process_interleaved(
        data: &[f32],
        src_rate: u32,
        src_channels: usize,
        enabled: &AtomicBool,
        muted: &AtomicBool,
        gain_bits: &AtomicU32,
        level_bits: &AtomicU32,
        ring: &Mutex<VecDeque<f32>>,
        recording_active: &AtomicBool,
    ) {
        if data.is_empty() || src_channels == 0 {
            return;
        }
        let is_active = enabled.load(Ordering::Relaxed) && !muted.load(Ordering::Relaxed);
        let gain = f32::from_bits(gain_bits.load(Ordering::Relaxed));

        // Downmix to mono
        let frame_count = data.len() / src_channels;
        let mut mono = Vec::with_capacity(frame_count);
        let mut sum_sq = 0.0f32;
        for frame in data.chunks_exact(src_channels) {
            let mut sum = 0.0f32;
            for &s in frame {
                sum += s;
            }
            let avg = if is_active {
                ((sum / src_channels as f32) * gain).clamp(-1.0, 1.0)
            } else {
                0.0
            };
            sum_sq += avg * avg;
            mono.push(avg);
        }

        let rms = (sum_sq / mono.len().max(1) as f32).sqrt();
        let prev = f32::from_bits(level_bits.load(Ordering::Relaxed));
        let next = if rms > prev {
            rms
        } else {
            prev * 0.85 + rms * 0.15
        };
        level_bits.store(next.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);

        if !recording_active.load(Ordering::Relaxed) {
            return;
        }

        // Linear resample to MIX_SAMPLE_RATE (48kHz) if needed
        let resampled: Vec<f32> = if src_rate == MIX_SAMPLE_RATE || mono.len() < 2 {
            mono
        } else {
            let out_len =
                ((mono.len() as u64 * MIX_SAMPLE_RATE as u64) / src_rate.max(1) as u64) as usize;
            let mut out = Vec::with_capacity(out_len);
            let ratio = (mono.len() - 1) as f32 / out_len.max(1) as f32;
            for i in 0..out_len {
                let pos = i as f32 * ratio;
                let idx = (pos as usize).min(mono.len() - 2);
                let frac = pos - idx as f32;
                out.push(mono[idx] * (1.0 - frac) + mono[idx + 1] * frac);
            }
            out
        };

        if let Ok(mut guard) = ring.lock() {
            for s in resampled {
                if guard.len() >= MAX_RING_SAMPLES {
                    guard.pop_front();
                }
                guard.push_back(s);
            }
        }
    }

    pub fn select_mic(&mut self, device_idx: usize) {
        self._mic_stream = None;
        self._mic_stream = Self::open_mic_stream(
            device_idx,
            Arc::clone(&self.mic_level_bits),
            Arc::clone(&self.mic_muted),
            Arc::clone(&self.mic_gain_bits),
            Arc::clone(&self.mic_ring),
            Arc::clone(&self.mic_status),
            Arc::clone(&self.recording_active),
        );
    }

    pub fn set_mic_muted(&self, muted: bool) {
        self.mic_muted.store(muted, Ordering::Relaxed);
    }

    pub fn set_mic_gain(&self, gain: f32) {
        self.mic_gain_bits.store(gain.to_bits(), Ordering::Relaxed);
    }

    pub fn mic_level(&self) -> f32 {
        f32::from_bits(self.mic_level_bits.load(Ordering::Relaxed))
    }

    pub fn mic_status(&self) -> String {
        self.mic_status
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "-".to_string())
    }

    pub fn set_desktop_enabled(&self, enabled: bool) {
        self.desktop_enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn set_desktop_muted(&self, muted: bool) {
        self.desktop_muted.store(muted, Ordering::Relaxed);
    }

    pub fn set_desktop_gain(&self, gain: f32) {
        self.desktop_gain_bits
            .store(gain.to_bits(), Ordering::Relaxed);
    }

    pub fn desktop_level(&self) -> f32 {
        f32::from_bits(self.desktop_level_bits.load(Ordering::Relaxed))
    }

    pub fn desktop_status(&self) -> String {
        self.desktop_status
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "-".to_string())
    }

    pub fn begin_recording(&self) {
        if let Ok(mut g) = self.mic_ring.lock() {
            g.clear();
        }
        if let Ok(mut g) = self.desktop_ring.lock() {
            g.clear();
        }
        self.recording_active.store(true, Ordering::Relaxed);
    }

    pub fn end_recording(&self) {
        self.recording_active.store(false, Ordering::Relaxed);
    }

    pub fn mixer_handle(&self) -> AudioMixerHandle {
        AudioMixerHandle {
            mic_ring: Arc::clone(&self.mic_ring),
            desktop_ring: Arc::clone(&self.desktop_ring),
        }
    }
}

#[derive(Clone)]
pub struct AudioMixerHandle {
    mic_ring: Arc<Mutex<VecDeque<f32>>>,
    desktop_ring: Arc<Mutex<VecDeque<f32>>>,
}

impl AudioMixerHandle {
    /// Pulls exact `sample_count` mixed 16-bit mono PCM samples (Mic + Desktop Audio)
    /// locked to the video frame duration, padding silence if an audio stream hasn't delivered yet.
    pub fn pull_mixed_i16(&self, sample_count: usize) -> Vec<i16> {
        let mut out = vec![0i16; sample_count];

        let mut mic_guard = self.mic_ring.lock().ok();
        let mut desk_guard = self.desktop_ring.lock().ok();

        for sample in out.iter_mut() {
            let m = mic_guard
                .as_mut()
                .and_then(|g| g.pop_front())
                .unwrap_or(0.0);
            let d = desk_guard
                .as_mut()
                .and_then(|g| g.pop_front())
                .unwrap_or(0.0);
            let mixed = (m + d).clamp(-1.0, 1.0);
            *sample = (mixed * i16::MAX as f32) as i16;
        }

        out
    }
}
