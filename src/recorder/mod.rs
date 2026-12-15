pub mod avi;

use crate::capture::audio::{AudioMixerHandle, MIX_SAMPLE_RATE};
use crate::config::{EncoderPreference, QualityPreset};
use crate::recorder::avi::MjpegAviWriter;
use crate::types::RgbaFrame;
use chrono::Local;
use hound::{SampleFormat, WavSpec, WavWriter};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

pub fn has_ffmpeg() -> bool {
    let mut cmd = Command::new("ffmpeg");
    cmd.arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x08000000);
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

fn pick_ffmpeg_codec(pref: EncoderPreference) -> &'static str {
    match pref {
        EncoderPreference::Nvenc => "h264_nvenc",
        EncoderPreference::Qsv => "h264_qsv",
        EncoderPreference::Amf => "h264_amf",
        EncoderPreference::X264 => "libx264",
        EncoderPreference::Auto => {
            let mut cmd = Command::new("ffmpeg");
            cmd.args(["-hide_banner", "-encoders"])
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            #[cfg(target_os = "windows")]
            cmd.creation_flags(0x08000000);
            if let Ok(out) = cmd.output() {
                let text = String::from_utf8_lossy(&out.stdout);
                if text.contains("h264_nvenc") && test_encoder("h264_nvenc") {
                    return "h264_nvenc";
                }
                if text.contains("h264_qsv") && test_encoder("h264_qsv") {
                    return "h264_qsv";
                }
                if text.contains("h264_amf") && test_encoder("h264_amf") {
                    return "h264_amf";
                }
            }
            "libx264"
        }
        EncoderPreference::BuiltinAvi => "builtin_avi",
    }
}

fn test_encoder(codec: &str) -> bool {
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=c=black:s=64x64:d=0.1",
        "-c:v",
        codec,
        "-f",
        "null",
        "-",
    ])
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x08000000);
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

fn test_dir_writable(dir: &Path) -> bool {
    if dir.as_os_str().is_empty() {
        return false;
    }
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".obs_write_probe");
    match std::fs::File::create(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

pub fn resolve_writable_output_dir(requested: &Path) -> Result<PathBuf, String> {
    if test_dir_writable(requested) {
        return Ok(requested.to_path_buf());
    }

    let mut fallbacks: Vec<PathBuf> = Vec::new();
    if let Some(user_dirs) = directories::UserDirs::new() {
        if let Some(doc) = user_dirs.document_dir() {
            fallbacks.push(doc.join("OBSLitePresenter"));
        }
        fallbacks.push(user_dirs.home_dir().join("OBSLitePresenter"));
    }
    if let Some(local_app) = std::env::var_os("LOCALAPPDATA") {
        fallbacks.push(
            PathBuf::from(local_app)
                .join("OBS-Lite-Presenter")
                .join("Recordings"),
        );
    }
    fallbacks.push(std::env::temp_dir().join("OBS-Lite-Presenter-Recordings"));

    for fb in fallbacks {
        if test_dir_writable(&fb) {
            return Ok(fb);
        }
    }

    Err(format!(
        "Tidak ada folder output yang bisa ditulisi (termasuk: {})",
        requested.display()
    ))
}

pub struct RecordingSession {
    latest_frame: Arc<Mutex<Arc<RgbaFrame>>>,
    paused: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
    pub output_path: PathBuf,
    pub backend_label: String,
}

impl RecordingSession {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        requested_output_dir: &Path,
        initial_frame: Arc<RgbaFrame>,
        fps: u32,
        pref: EncoderPreference,
        quality: QualityPreset,
        audio_mixer: AudioMixerHandle,
    ) -> Result<Self, String> {
        let resolved_dir = resolve_writable_output_dir(requested_output_dir)?;
        let output_dir = resolved_dir.as_path();

        let enc_w = ((initial_frame.width / 2) * 2).max(64);
        let enc_h = ((initial_frame.height / 2) * 2).max(64);
        let target_fps = fps.max(5);
        let samples_per_frame = (MIX_SAMPLE_RATE / target_fps) as usize;

        let stamp = Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
        let use_ffmpeg = pref != EncoderPreference::BuiltinAvi && has_ffmpeg();

        let latest_frame = Arc::new(Mutex::new(initial_frame));
        let paused = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let lf = Arc::clone(&latest_frame);
        let p_flag = Arc::clone(&paused);
        let s_flag = Arc::clone(&stop_flag);

        if use_ffmpeg {
            let codec = pick_ffmpeg_codec(pref);
            let raw_mp4 = output_dir.join(format!("Rekaman_{}_video.mp4", stamp));
            let wav_path = output_dir.join(format!("Rekaman_{}_audio.wav", stamp));
            let final_mp4 = output_dir.join(format!("Rekaman_{}.mp4", stamp));

            let x264_preset = match quality {
                QualityPreset::Potato720p => "ultrafast",
                _ => "veryfast",
            };

            let mut cmd = Command::new("ffmpeg");
            cmd.args([
                "-y",
                "-f",
                "rawvideo",
                "-pixel_format",
                "rgba",
                "-video_size",
                &format!("{}x{}", enc_w, enc_h),
                "-framerate",
                &target_fps.to_string(),
                "-i",
                "-",
                "-c:v",
                codec,
                "-pix_fmt",
                "yuv420p",
            ]);

            match codec {
                "libx264" => {
                    cmd.args(["-preset", x264_preset]);
                }
                "h264_nvenc" => {
                    cmd.args(["-preset", "p4"]);
                }
                "h264_qsv" => {
                    cmd.args(["-preset", "veryfast"]);
                }
                "h264_amf" => {
                    cmd.args(["-quality", "speed"]);
                }
                _ => {}
            }

            cmd.args(["-movflags", "frag_keyframe+empty_moov"])
                .arg(&raw_mp4)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null());

            #[cfg(target_os = "windows")]
            cmd.creation_flags(0x08000000);

            let mut child: Child = cmd
                .spawn()
                .map_err(|e| format!("Gagal jalankan FFmpeg: {}", e))?;
            let mut stdin: ChildStdin = child
                .stdin
                .take()
                .ok_or_else(|| "Gagal buka stdin FFmpeg".to_string())?;

            let wav_spec = WavSpec {
                channels: 1,
                sample_rate: MIX_SAMPLE_RATE,
                bits_per_sample: 16,
                sample_format: SampleFormat::Int,
            };
            let mut wav_writer = WavWriter::create(&wav_path, wav_spec)
                .map_err(|e| format!("Gagal buat WAV: {}", e))?;

            let final_clone = final_mp4.clone();
            let raw_clone = raw_mp4.clone();
            let wav_clone = wav_path.clone();

            let worker = thread::Builder::new()
                .name("ffmpeg-cfr-recorder".into())
                .spawn(move || {
                    let frame_dur = Duration::from_secs_f64(1.0 / target_fps as f64);
                    let mut next_tick = Instant::now();

                    while !s_flag.load(Ordering::Relaxed) {
                        if p_flag.load(Ordering::Relaxed) {
                            let _ = audio_mixer.pull_mixed_i16(samples_per_frame);
                            thread::sleep(Duration::from_millis(30));
                            next_tick = Instant::now();
                            continue;
                        }

                        let frame = lf.lock().ok().map(|g| Arc::clone(&*g));
                        if let Some(frame) = frame {
                            let write_ok = if frame.width == enc_w && frame.height == enc_h {
                                stdin.write_all(&frame.data).is_ok()
                            } else {
                                let resized =
                                    crate::compositor::resize_rgba_nearest(&frame, enc_w, enc_h);
                                stdin.write_all(&resized.data).is_ok()
                            };
                            if !write_ok {
                                break;
                            }
                        }

                        let pcm = audio_mixer.pull_mixed_i16(samples_per_frame);
                        for s in pcm {
                            let _ = wav_writer.write_sample(s);
                        }

                        next_tick += frame_dur;
                        let now = Instant::now();
                        if next_tick > now {
                            thread::sleep(next_tick - now);
                        } else if now.duration_since(next_tick) > Duration::from_millis(250) {
                            // Avoid burst catch-up if system stalled
                            next_tick = now;
                        }
                    }

                    drop(stdin);
                    let _ = child.wait();
                    let _ = wav_writer.finalize();

                    if wav_clone.exists() {
                        let mut mux = Command::new("ffmpeg");
                        mux.args(["-y", "-i"])
                            .arg(&raw_clone)
                            .args(["-i"])
                            .arg(&wav_clone)
                            .args(["-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-shortest"])
                            .arg(&final_clone)
                            .stdout(Stdio::null())
                            .stderr(Stdio::null());
                        #[cfg(target_os = "windows")]
                        mux.creation_flags(0x08000000);

                        if mux.status().map(|s| s.success()).unwrap_or(false) {
                            let _ = std::fs::remove_file(&raw_clone);
                            let _ = std::fs::remove_file(&wav_clone);
                        } else {
                            let _ = std::fs::rename(&raw_clone, &final_clone);
                        }
                    } else {
                        let _ = std::fs::rename(&raw_clone, &final_clone);
                    }
                })
                .map_err(|e| format!("Gagal buat thread recorder: {}", e))?;

            Ok(Self {
                latest_frame,
                paused,
                stop_flag,
                worker: Some(worker),
                output_path: final_mp4,
                backend_label: format!("FFmpeg ({})", codec),
            })
        } else {
            let avi_path = output_dir.join(format!("Rekaman_{}.avi", stamp));
            let mut writer =
                MjpegAviWriter::create(&avi_path, enc_w, enc_h, target_fps, MIX_SAMPLE_RATE)
                    .map_err(|e| format!("Gagal buat file AVI ({}): {}", avi_path.display(), e))?;

            let worker = thread::Builder::new()
                .name("avi-cfr-recorder".into())
                .spawn(move || {
                    let frame_dur = Duration::from_secs_f64(1.0 / target_fps as f64);
                    let mut next_tick = Instant::now();

                    while !s_flag.load(Ordering::Relaxed) {
                        if p_flag.load(Ordering::Relaxed) {
                            let _ = audio_mixer.pull_mixed_i16(samples_per_frame);
                            thread::sleep(Duration::from_millis(30));
                            next_tick = Instant::now();
                            continue;
                        }

                        let frame = lf.lock().ok().map(|g| Arc::clone(&*g));
                        if let Some(frame) = frame {
                            let write_res = if frame.width == enc_w && frame.height == enc_h {
                                writer.write_rgba_frame(&frame.data)
                            } else {
                                let resized =
                                    crate::compositor::resize_rgba_nearest(&frame, enc_w, enc_h);
                                writer.write_rgba_frame(&resized.data)
                            };
                            if write_res.is_err() {
                                break;
                            }
                        }

                        let pcm = audio_mixer.pull_mixed_i16(samples_per_frame);
                        if writer.write_audio_samples(&pcm).is_err() {
                            break;
                        }

                        next_tick += frame_dur;
                        let now = Instant::now();
                        if next_tick > now {
                            thread::sleep(next_tick - now);
                        } else if now.duration_since(next_tick) > Duration::from_millis(250) {
                            next_tick = now;
                        }
                    }

                    let _ = writer.finalize();
                })
                .map_err(|e| format!("Gagal buat thread AVI: {}", e))?;

            Ok(Self {
                latest_frame,
                paused,
                stop_flag,
                worker: Some(worker),
                output_path: avi_path,
                backend_label: "Built-in MJPEG + Audio (.avi)".to_string(),
            })
        }
    }

    pub fn update_frame(&self, frame: Arc<RgbaFrame>) {
        if let Ok(mut guard) = self.latest_frame.lock() {
            *guard = frame;
        }
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    pub fn stop(mut self) -> PathBuf {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        self.output_path
    }
}
