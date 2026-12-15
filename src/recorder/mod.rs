pub mod avi;

use crate::config::{EncoderPreference, QualityPreset};
use crate::recorder::avi::MjpegAviWriter;
use crate::types::RgbaFrame;
use chrono::Local;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, SyncSender};
use std::sync::Arc;
use std::thread;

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

pub struct RecordingSession {
    sender: Option<SyncSender<Arc<RgbaFrame>>>,
    worker: Option<thread::JoinHandle<()>>,
    pub output_path: PathBuf,
    pub wav_path: PathBuf,
    pub backend_label: String,
    uses_ffmpeg: bool,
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

impl RecordingSession {
    pub fn start(
        requested_output_dir: &Path,
        width: u32,
        height: u32,
        fps: u32,
        pref: EncoderPreference,
        quality: QualityPreset,
    ) -> Result<Self, String> {
        let resolved_dir = resolve_writable_output_dir(requested_output_dir)?;
        let output_dir = resolved_dir.as_path();

        let enc_w = ((width / 2) * 2).max(64);
        let enc_h = ((height / 2) * 2).max(64);

        let stamp = Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
        let wav_path = output_dir.join(format!("Rekaman_{}_audio.wav", stamp));

        let use_ffmpeg = pref != EncoderPreference::BuiltinAvi && has_ffmpeg();
        let (tx, rx) = mpsc::sync_channel::<Arc<RgbaFrame>>(8);

        if use_ffmpeg {
            let codec = pick_ffmpeg_codec(pref);
            let raw_mp4 = output_dir.join(format!("Rekaman_{}_video.mp4", stamp));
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
                &fps.to_string(),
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

            let wav_clone = wav_path.clone();
            let final_clone = final_mp4.clone();
            let raw_clone = raw_mp4.clone();

            let worker = thread::Builder::new()
                .name("ffmpeg-recorder".into())
                .spawn(move || {
                    while let Ok(frame) = rx.recv() {
                        if frame.width == enc_w && frame.height == enc_h {
                            if stdin.write_all(&frame.data).is_err() {
                                break;
                            }
                        } else {
                            let resized =
                                crate::compositor::resize_rgba_nearest(&frame, enc_w, enc_h);
                            if stdin.write_all(&resized.data).is_err() {
                                break;
                            }
                        }
                    }
                    drop(stdin);
                    let _ = child.wait();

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
                sender: Some(tx),
                worker: Some(worker),
                output_path: final_mp4,
                wav_path,
                backend_label: format!("FFmpeg ({})", codec),
                uses_ffmpeg: true,
            })
        } else {
            let avi_path = output_dir.join(format!("Rekaman_{}.avi", stamp));
            let mut writer = MjpegAviWriter::create(&avi_path, enc_w, enc_h, fps)
                .map_err(|e| format!("Gagal buat file AVI ({}): {}", avi_path.display(), e))?;

            let worker = thread::Builder::new()
                .name("avi-recorder".into())
                .spawn(move || {
                    while let Ok(frame) = rx.recv() {
                        if frame.width == enc_w && frame.height == enc_h {
                            if writer.write_rgba_frame(&frame.data).is_err() {
                                break;
                            }
                        } else {
                            let resized =
                                crate::compositor::resize_rgba_nearest(&frame, enc_w, enc_h);
                            if writer.write_rgba_frame(&resized.data).is_err() {
                                break;
                            }
                        }
                    }
                    let _ = writer.finalize();
                })
                .map_err(|e| format!("Gagal buat thread AVI: {}", e))?;

            Ok(Self {
                sender: Some(tx),
                worker: Some(worker),
                output_path: avi_path,
                wav_path,
                backend_label: "Built-in MJPEG (.avi + .wav)".to_string(),
                uses_ffmpeg: false,
            })
        }
    }

    pub fn push_frame(&self, frame: Arc<RgbaFrame>) {
        if let Some(tx) = &self.sender {
            let _ = tx.try_send(frame);
        }
    }

    pub fn stop(mut self) -> PathBuf {
        self.sender.take();
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        let _ = self.uses_ffmpeg;
        self.output_path
    }
}
