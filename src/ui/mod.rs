use crate::capture::audio::{list_input_devices, AudioCapturer, AudioDeviceInfo};
use crate::capture::screen::{list_monitors, MonitorInfo, ScreenCapturer};
use crate::capture::webcam::{list_webcams, WebcamCapturer, WebcamInfo};
use crate::compositor::composite_frames;
use crate::config::{AppConfig, ChromaKeyMode, EncoderPreference, QualityPreset, WebcamShape};
use crate::recorder::{has_ffmpeg, resolve_writable_output_dir, RecordingSession};
use crate::types::RgbaFrame;
use chrono::Local;
use eframe::egui;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct ObsPresenterApp {
    config: AppConfig,
    monitors: Vec<MonitorInfo>,
    webcams: Vec<WebcamInfo>,
    mics: Vec<AudioDeviceInfo>,

    screen: ScreenCapturer,
    webcam: WebcamCapturer,
    audio: AudioCapturer,

    preview_texture: Option<egui::TextureHandle>,
    logo_texture: Option<egui::TextureHandle>,
    last_composite: Option<Arc<RgbaFrame>>,

    recording: Option<RecordingSession>,
    rec_paused: bool,
    rec_started_at: Option<Instant>,
    rec_paused_total: Duration,
    rec_pause_started: Option<Instant>,

    ffmpeg_available: bool,
    show_settings: bool,
    presentation_mode: bool,
    status_toast: Option<(String, Instant)>,
}

impl ObsPresenterApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let config = AppConfig::load();
        let logo_texture = image::load_from_memory(include_bytes!("../../assets/logo.png"))
            .ok()
            .map(|img| {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                let color_image =
                    egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                cc.egui_ctx
                    .load_texture("app_logo", color_image, egui::TextureOptions::LINEAR)
            });
        let monitors = list_monitors();
        let webcams = list_webcams();
        let mics = list_input_devices();

        let screen = ScreenCapturer::start(
            config.selected_monitor_idx,
            config.screen_enabled,
            config.target_fps,
        );
        let webcam = WebcamCapturer::start(config.selected_webcam_idx, config.presenter.enabled);
        let audio = AudioCapturer::start(
            config.selected_mic_idx,
            config.mic_muted,
            config.mic_gain,
            config.desktop_audio_enabled,
            config.desktop_muted,
            config.desktop_gain,
        );

        let ffmpeg_available = has_ffmpeg();

        Self {
            config,
            monitors,
            webcams,
            mics,
            screen,
            webcam,
            audio,
            preview_texture: None,
            logo_texture,
            last_composite: None,
            recording: None,
            rec_paused: false,
            rec_started_at: None,
            rec_paused_total: Duration::ZERO,
            rec_pause_started: None,
            ffmpeg_available,
            show_settings: false,
            presentation_mode: false,
            status_toast: None,
        }
    }

    fn set_toast(&mut self, msg: impl Into<String>) {
        self.status_toast = Some((msg.into(), Instant::now()));
    }

    fn refresh_devices(&mut self) {
        self.monitors = list_monitors();
        self.webcams = list_webcams();
        self.mics = list_input_devices();
        self.ffmpeg_available = has_ffmpeg();
        self.set_toast("Daftar perangkat diperbarui");
    }

    fn start_recording(&mut self) {
        if self.recording.is_some() {
            return;
        }
        let initial_frame = self
            .last_composite
            .clone()
            .unwrap_or_else(|| Arc::new(RgbaFrame::solid(1280, 720, [18, 20, 24, 255])));

        self.audio.begin_recording();

        match RecordingSession::start(
            &self.config.output_dir,
            initial_frame,
            self.config.target_fps,
            self.config.encoder,
            self.config.quality_preset,
            self.audio.mixer_handle(),
        ) {
            Ok(session) => {
                if let Some(parent) = session.output_path.parent() {
                    if parent != self.config.output_dir {
                        self.config.output_dir = parent.to_path_buf();
                        self.config.save();
                    }
                }
                let backend = session.backend_label.clone();
                self.recording = Some(session);
                self.rec_paused = false;
                self.rec_started_at = Some(Instant::now());
                self.rec_paused_total = Duration::ZERO;
                self.rec_pause_started = None;
                self.set_toast(format!("Merekam via {}", backend));
            }
            Err(err) => {
                self.audio.end_recording();
                self.set_toast(format!("Gagal mulai rekam: {}", err));
            }
        }
    }

    fn stop_recording(&mut self) {
        if let Some(session) = self.recording.take() {
            let path = session.stop();
            self.audio.end_recording();
            self.rec_paused = false;
            self.rec_started_at = None;
            self.set_toast(format!("Rekaman disimpan: {}", path.display()));
        }
    }

    fn toggle_pause(&mut self) {
        let Some(rec) = &self.recording else {
            return;
        };
        if self.rec_paused {
            if let Some(p) = self.rec_pause_started.take() {
                self.rec_paused_total += p.elapsed();
            }
            self.rec_paused = false;
        } else {
            self.rec_pause_started = Some(Instant::now());
            self.rec_paused = true;
        }
        rec.set_paused(self.rec_paused);
    }

    fn take_screenshot(&mut self) {
        let Some(frame) = &self.last_composite else {
            self.set_toast("Belum ada frame untuk screenshot");
            return;
        };
        let target_dir = match resolve_writable_output_dir(&self.config.output_dir) {
            Ok(d) => d,
            Err(e) => {
                self.set_toast(format!("Gagal buat folder: {}", e));
                return;
            }
        };
        let stamp = Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
        let path = target_dir.join(format!("Screenshot_{}.png", stamp));
        if let Some(img) =
            image::RgbaImage::from_raw(frame.width, frame.height, frame.data.clone())
        {
            match img.save(&path) {
                Ok(_) => self.set_toast(format!("Screenshot disimpan: {}", path.display())),
                Err(e) => self.set_toast(format!("Gagal simpan screenshot: {}", e)),
            }
        }
    }

    fn recording_elapsed(&self) -> Duration {
        let Some(start) = self.rec_started_at else {
            return Duration::ZERO;
        };
        let extra_pause = self
            .rec_pause_started
            .map(|p| p.elapsed())
            .unwrap_or(Duration::ZERO);
        start
            .elapsed()
            .saturating_sub(self.rec_paused_total + extra_pause)
    }

    fn update_composite_and_record(&mut self, ctx: &egui::Context) {
        let screen_frame = if self.config.screen_enabled {
            self.screen.latest_frame()
        } else {
            None
        };
        let webcam_frame = if self.config.presenter.enabled {
            self.webcam.latest_frame()
        } else {
            None
        };

        let max_w = self.config.quality_preset.max_width();
        let (target_w, target_h) = match &screen_frame {
            Some(sf) => match max_w {
                Some(cap_w) if sf.width > cap_w => {
                    let h = ((sf.height as u64 * cap_w as u64) / sf.width as u64) as u32;
                    (cap_w, (h / 2) * 2)
                }
                _ => ((sf.width / 2) * 2, (sf.height / 2) * 2),
            },
            None => match max_w {
                Some(1280) => (1280, 720),
                _ => (1280, 720),
            },
        };

        let composited = composite_frames(
            screen_frame.as_ref(),
            webcam_frame.as_ref(),
            &self.config.presenter,
            target_w.max(64),
            target_h.max(64),
        );

        if let Some(rec) = &self.recording {
            if !self.rec_paused {
                rec.update_frame(Arc::clone(&composited));
            }
        }

        let color_image = egui::ColorImage::from_rgba_unmultiplied(
            [composited.width as usize, composited.height as usize],
            &composited.data,
        );
        match &mut self.preview_texture {
            Some(tex) => tex.set(color_image, egui::TextureOptions::LINEAR),
            None => {
                self.preview_texture = Some(ctx.load_texture(
                    "obs_preview",
                    color_image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }

        self.last_composite = Some(composited);
    }

    fn draw_top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top_bar")
            .exact_height(44.0)
            .frame(
                egui::Frame::side_top_panel(&ctx.style())
                    .fill(egui::Color32::from_rgb(20, 23, 29))
                    .inner_margin(egui::Margin::symmetric(12, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some(logo) = &self.logo_texture {
                        ui.add(
                            egui::Image::new(logo)
                                .fit_to_exact_size(egui::vec2(24.0, 24.0))
                                .corner_radius(4.0),
                        );
                    }
                    ui.label(
                        egui::RichText::new("OBS Lite Presenter")
                            .strong()
                            .size(15.0)
                            .color(egui::Color32::from_rgb(241, 245, 249)),
                    );
                    ui.separator();

                    let scr_label = if self.config.screen_enabled {
                        "Berbagi Layar: ON"
                    } else {
                        "Berbagi Layar: OFF"
                    };
                    if ui
                        .selectable_label(self.config.screen_enabled, scr_label)
                        .clicked()
                    {
                        self.config.screen_enabled = !self.config.screen_enabled;
                        self.screen.set_enabled(self.config.screen_enabled);
                        self.config.save();
                    }

                    let cam_label = if self.config.presenter.enabled {
                        "Wajah Pemateri: ON"
                    } else {
                        "Wajah Pemateri: OFF"
                    };
                    if ui
                        .selectable_label(self.config.presenter.enabled, cam_label)
                        .clicked()
                    {
                        self.config.presenter.enabled = !self.config.presenter.enabled;
                        self.webcam.set_enabled(self.config.presenter.enabled);
                        self.config.save();
                    }

                    ui.separator();

                    let pres_label = if self.presentation_mode {
                        "Mode Studio"
                    } else {
                        "Mode Presentasi"
                    };
                    if ui
                        .selectable_label(self.presentation_mode, pres_label)
                        .clicked()
                    {
                        self.presentation_mode = !self.presentation_mode;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Pengaturan").clicked() {
                            self.show_settings = !self.show_settings;
                        }

                        ui.separator();

                        if self.recording.is_some() {
                            let elapsed = self.recording_elapsed().as_secs();
                            let h = elapsed / 3600;
                            let m = (elapsed % 3600) / 60;
                            let s = elapsed % 60;
                            let (text, color) = if self.rec_paused {
                                (
                                    format!("JEDA {:02}:{:02}:{:02}", h, m, s),
                                    egui::Color32::from_rgb(245, 158, 11),
                                )
                            } else {
                                (
                                    format!("REC {:02}:{:02}:{:02}", h, m, s),
                                    egui::Color32::from_rgb(239, 68, 68),
                                )
                            };
                            ui.label(
                                egui::RichText::new(text)
                                    .monospace()
                                    .strong()
                                    .color(color),
                            );
                            let (dot_rect, _) =
                                ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                            ui.painter()
                                .circle_filled(dot_rect.center(), 4.5, color);
                        } else {
                            let enc_badge = if self.ffmpeg_available {
                                "FFmpeg Siap (MP4)"
                            } else {
                                "Built-in (AVI+WAV)"
                            };
                            ui.label(
                                egui::RichText::new(enc_badge)
                                    .size(12.0)
                                    .color(egui::Color32::from_rgb(148, 163, 184)),
                            );
                        }
                    });
                });
            });
    }

    fn draw_preview_canvas(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(&ctx.style())
                    .fill(egui::Color32::from_rgb(12, 14, 18))
                    .inner_margin(egui::Margin::same(8)),
            )
            .show(ctx, |ui| {
                let avail = ui.available_size();

                if let Some(tex) = &self.preview_texture {
                    let tex_size = tex.size_vec2();
                    let scale = (avail.x / tex_size.x).min(avail.y / tex_size.y).min(1.0);
                    let draw_size = tex_size * scale;

                    let (rect, _) = ui.allocate_exact_size(avail, egui::Sense::hover());
                    let img_rect = egui::Rect::from_center_size(rect.center(), draw_size);

                    ui.painter().image(
                        tex.id(),
                        img_rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );

                    if self.config.presenter.enabled && !self.presentation_mode {
                        let ov_w = self.config.presenter.width * img_rect.width();
                        let aspect = match self.config.presenter.shape {
                            WebcamShape::Circle => 1.0,
                            _ => 0.5625,
                        };
                        let ov_h = ov_w * aspect;
                        let ov_min = egui::pos2(
                            img_rect.min.x + self.config.presenter.x * img_rect.width(),
                            img_rect.min.y + self.config.presenter.y * img_rect.height(),
                        );
                        let ov_rect = egui::Rect::from_min_size(ov_min, egui::vec2(ov_w, ov_h));

                        let drag_resp = ui.interact(
                            ov_rect,
                            ui.id().with("presenter_drag"),
                            egui::Sense::drag(),
                        );
                        if drag_resp.dragged() {
                            let delta = drag_resp.drag_delta();
                            self.config.presenter.x = (self.config.presenter.x
                                + delta.x / img_rect.width())
                            .clamp(0.0, 1.0 - self.config.presenter.width);
                            self.config.presenter.y = (self.config.presenter.y
                                + delta.y / img_rect.height())
                            .clamp(0.0, 0.90);
                        }
                        if drag_resp.drag_stopped() {
                            self.config.save();
                        }

                        if drag_resp.hovered() || drag_resp.dragged() {
                            ui.painter().rect_stroke(
                                ov_rect,
                                4.0,
                                egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(56, 189, 248)),
                                egui::StrokeKind::Outside,
                            );
                        }
                    }
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.label(
                            egui::RichText::new("Memuat pratinjau layar dan kamera pemateri...")
                                .color(egui::Color32::from_rgb(148, 163, 184)),
                        );
                    });
                }

                if let Some((msg, when)) = &self.status_toast {
                    if when.elapsed() < Duration::from_secs(4) {
                        egui::Area::new(ui.id().with("toast"))
                            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -12.0))
                            .show(ctx, |ui| {
                                egui::Frame::popup(ui.style())
                                    .fill(egui::Color32::from_rgba_unmultiplied(20, 23, 29, 235))
                                    .stroke(egui::Stroke::new(
                                        1.0_f32,
                                        egui::Color32::from_rgb(51, 65, 85),
                                    ))
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(msg)
                                                .size(12.0)
                                                .color(egui::Color32::from_rgb(226, 232, 240)),
                                        );
                                    });
                            });
                    }
                }
            });
    }

    fn draw_bottom_dock(&mut self, ctx: &egui::Context) {
        if self.presentation_mode {
            return;
        }

        egui::TopBottomPanel::bottom("obs_dock")
            .resizable(true)
            .min_height(235.0)
            .default_height(250.0)
            .frame(
                egui::Frame::side_top_panel(&ctx.style())
                    .fill(egui::Color32::from_rgb(20, 23, 29))
                    .inner_margin(egui::Margin::symmetric(14, 10)),
            )
            .show(ctx, |ui| {
                ui.columns(3, |cols| {
                    // Column 1: Sources (Sumber Layar & Pemateri)
                    let ui = &mut cols[0];
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Sumber")
                                .strong()
                                .size(14.0)
                                .color(egui::Color32::from_rgb(241, 245, 249)),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Perbarui Perangkat").clicked() {
                                self.refresh_devices();
                            }
                        });
                    });
                    ui.separator();
                    ui.add_space(4.0);

                    ui.horizontal(|ui| {
                        if ui
                            .checkbox(&mut self.config.screen_enabled, "Layar:")
                            .changed()
                        {
                            self.screen.set_enabled(self.config.screen_enabled);
                            self.config.save();
                        }
                        let current_mon = self
                            .monitors
                            .get(self.config.selected_monitor_idx)
                            .map(|m| m.label.as_str())
                            .unwrap_or("Tidak ada monitor");
                        egui::ComboBox::from_id_salt("mon_combo")
                            .selected_text(current_mon)
                            .width(190.0)
                            .show_ui(ui, |ui| {
                                for m in &self.monitors {
                                    if ui
                                        .selectable_value(
                                            &mut self.config.selected_monitor_idx,
                                            m.index,
                                            &m.label,
                                        )
                                        .changed()
                                    {
                                        self.screen.set_monitor(m.index);
                                        self.config.save();
                                    }
                                }
                            });
                    });

                    ui.horizontal(|ui| {
                        if ui
                            .checkbox(&mut self.config.presenter.enabled, "Pemateri:")
                            .changed()
                        {
                            self.webcam.set_enabled(self.config.presenter.enabled);
                            self.config.save();
                        }
                        let current_cam = self
                            .webcams
                            .get(self.config.selected_webcam_idx)
                            .map(|c| c.label.as_str())
                            .unwrap_or("Tidak ada kamera");
                        egui::ComboBox::from_id_salt("cam_combo")
                            .selected_text(current_cam)
                            .width(190.0)
                            .show_ui(ui, |ui| {
                                for c in &self.webcams {
                                    if ui
                                        .selectable_value(
                                            &mut self.config.selected_webcam_idx,
                                            c.index,
                                            &c.label,
                                        )
                                        .changed()
                                    {
                                        self.webcam.set_webcam(c.index);
                                        self.config.save();
                                    }
                                }
                            });
                    });

                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.label("Bentuk:");
                        for shape in [
                            WebcamShape::RoundedRect,
                            WebcamShape::Circle,
                            WebcamShape::Rectangle,
                        ] {
                            if ui
                                .selectable_value(
                                    &mut self.config.presenter.shape,
                                    shape,
                                    shape.label(),
                                )
                                .changed()
                            {
                                self.config.save();
                            }
                        }
                    });

                    ui.horizontal(|ui| {
                        ui.label("Latar:");
                        egui::ComboBox::from_id_salt("chroma_combo")
                            .selected_text(self.config.presenter.chroma_key.label())
                            .width(150.0)
                            .show_ui(ui, |ui| {
                                for mode in [
                                    ChromaKeyMode::Off,
                                    ChromaKeyMode::Green,
                                    ChromaKeyMode::Blue,
                                ] {
                                    if ui
                                        .selectable_value(
                                            &mut self.config.presenter.chroma_key,
                                            mode,
                                            mode.label(),
                                        )
                                        .changed()
                                    {
                                        self.config.save();
                                    }
                                }
                            });
                        if self.config.presenter.chroma_key != ChromaKeyMode::Off {
                            if ui
                                .add(
                                    egui::Slider::new(
                                        &mut self.config.presenter.chroma_threshold,
                                        0.10..=0.75,
                                    )
                                    .show_value(false),
                                )
                                .changed()
                            {
                                self.config.save();
                            }
                        }
                    });

                    ui.horizontal(|ui| {
                        if ui
                            .checkbox(&mut self.config.presenter.mirror, "Mirror")
                            .changed()
                        {
                            self.config.save();
                        }
                        if ui
                            .checkbox(&mut self.config.presenter.show_border, "Bingkai")
                            .changed()
                        {
                            self.config.save();
                        }
                        ui.label("Ukuran:");
                        if ui
                            .add(
                                egui::Slider::new(&mut self.config.presenter.width, 0.10..=0.50)
                                    .show_value(false),
                            )
                            .changed()
                        {
                            self.config.save();
                        }
                    });

                    ui.label(
                        egui::RichText::new(format!(
                            "{} | {}",
                            self.screen.status(),
                            self.webcam.status()
                        ))
                        .size(11.5)
                        .color(egui::Color32::from_rgb(148, 163, 184)),
                    );

                    // Column 2: Audio Mixer
                    let ui = &mut cols[1];
                    ui.label(
                        egui::RichText::new("Audio Mixer")
                            .strong()
                            .size(14.0)
                            .color(egui::Color32::from_rgb(241, 245, 249)),
                    );
                    ui.separator();
                    ui.add_space(4.0);

                    let current_mic = self
                        .mics
                        .get(self.config.selected_mic_idx)
                        .map(|m| m.label.as_str())
                        .unwrap_or("Tidak ada mikrofon");

                    ui.horizontal(|ui| {
                        ui.label("Mic:");
                        egui::ComboBox::from_id_salt("mic_combo")
                            .selected_text(current_mic)
                            .width(210.0)
                            .show_ui(ui, |ui| {
                                for m in &self.mics {
                                    if ui
                                        .selectable_value(
                                            &mut self.config.selected_mic_idx,
                                            m.index,
                                            &m.label,
                                        )
                                        .changed()
                                    {
                                        self.audio.select_mic(m.index);
                                        self.config.save();
                                    }
                                }
                            });
                    });

                    draw_level_meter(ui, self.audio.mic_level());

                    ui.horizontal(|ui| {
                        let mute_txt = if self.config.mic_muted {
                            "Aktifkan Mic"
                        } else {
                            "Bisukan Mic"
                        };
                        if ui
                            .selectable_label(self.config.mic_muted, mute_txt)
                            .clicked()
                        {
                            self.config.mic_muted = !self.config.mic_muted;
                            self.audio.set_mic_muted(self.config.mic_muted);
                            self.config.save();
                        }
                        ui.label("Gain:");
                        if ui
                            .add(egui::Slider::new(&mut self.config.mic_gain, 0.0..=2.0).show_value(false))
                            .changed()
                        {
                            self.audio.set_mic_gain(self.config.mic_gain);
                            self.config.save();
                        }
                    });

                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui
                            .checkbox(&mut self.config.desktop_audio_enabled, "Audio Desktop (Speaker)")
                            .changed()
                        {
                            self.audio.set_desktop_enabled(self.config.desktop_audio_enabled);
                            self.config.save();
                        }
                    });

                    draw_level_meter(ui, self.audio.desktop_level());

                    ui.horizontal(|ui| {
                        let d_mute = if self.config.desktop_muted {
                            "Aktifkan"
                        } else {
                            "Bisukan"
                        };
                        if ui
                            .selectable_label(self.config.desktop_muted, d_mute)
                            .clicked()
                        {
                            self.config.desktop_muted = !self.config.desktop_muted;
                            self.audio.set_desktop_muted(self.config.desktop_muted);
                            self.config.save();
                        }
                        ui.label("Gain:");
                        if ui
                            .add(egui::Slider::new(&mut self.config.desktop_gain, 0.0..=2.0).show_value(false))
                            .changed()
                        {
                            self.audio.set_desktop_gain(self.config.desktop_gain);
                            self.config.save();
                        }
                    });

                    ui.label(
                        egui::RichText::new(format!(
                            "{} | {}",
                            self.audio.mic_status(),
                            self.audio.desktop_status()
                        ))
                        .size(11.0)
                        .color(egui::Color32::from_rgb(148, 163, 184)),
                    );

                    // Column 3: Controls (Kontrol Rekaman)
                    let ui = &mut cols[2];
                    ui.label(
                        egui::RichText::new("Kontrol")
                            .strong()
                            .size(14.0)
                            .color(egui::Color32::from_rgb(241, 245, 249)),
                    );
                    ui.separator();
                    ui.add_space(4.0);

                    let is_rec = self.recording.is_some();
                    let btn_text = if is_rec {
                        "Berhenti Rekam"
                    } else {
                        "Mulai Rekam"
                    };
                    let btn_fill = if is_rec {
                        egui::Color32::from_rgb(185, 28, 28)
                    } else {
                        egui::Color32::from_rgb(37, 99, 235)
                    };

                    if ui
                        .add_sized(
                            [ui.available_width(), 38.0],
                            egui::Button::new(
                                egui::RichText::new(btn_text)
                                    .strong()
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(btn_fill),
                        )
                        .clicked()
                    {
                        if is_rec {
                            self.stop_recording();
                        } else {
                            self.start_recording();
                        }
                    }

                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        let pause_lbl = if self.rec_paused {
                            "Lanjutkan"
                        } else {
                            "Jeda Rekaman"
                        };
                        if ui
                            .add_enabled(
                                is_rec,
                                egui::Button::new(pause_lbl).min_size(egui::vec2(115.0, 28.0)),
                            )
                            .clicked()
                        {
                            self.toggle_pause();
                        }

                        if ui
                            .add(
                                egui::Button::new("Ambil Screenshot")
                                    .min_size(egui::vec2(125.0, 28.0)),
                            )
                            .clicked()
                        {
                            self.take_screenshot();
                        }
                    });

                    ui.add_space(6.0);

                    if ui
                        .add_sized(
                            [ui.available_width(), 28.0],
                            egui::Button::new("Buka Folder Rekaman"),
                        )
                        .clicked()
                    {
                        let _ = std::fs::create_dir_all(&self.config.output_dir);
                        let _ = open::that(&self.config.output_dir);
                    }

                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "Output: {}",
                            self.config.output_dir.display()
                        ))
                        .size(11.5)
                        .color(egui::Color32::from_rgb(148, 163, 184)),
                    );
                });
            });
    }

    fn draw_settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = self.show_settings;
        egui::Window::new("Pengaturan OBS Lite Presenter")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Kualitas Video:");
                    egui::ComboBox::from_id_salt("quality_combo")
                        .selected_text(self.config.quality_preset.label())
                        .show_ui(ui, |ui| {
                            for q in [
                                QualityPreset::Potato720p,
                                QualityPreset::FullHd1080p,
                                QualityPreset::Native,
                            ] {
                                if ui
                                    .selectable_value(&mut self.config.quality_preset, q, q.label())
                                    .changed()
                                {
                                    self.config.save();
                                }
                            }
                        });
                });

                ui.horizontal(|ui| {
                    ui.label("Target FPS:");
                    for fps in [24u32, 30, 60] {
                        if ui
                            .selectable_value(&mut self.config.target_fps, fps, format!("{} FPS", fps))
                            .changed()
                        {
                            self.screen.set_fps(fps);
                            self.config.save();
                        }
                    }
                });

                ui.horizontal(|ui| {
                    ui.label("Encoder:");
                    egui::ComboBox::from_id_salt("enc_combo")
                        .selected_text(self.config.encoder.label())
                        .show_ui(ui, |ui| {
                            for enc in [
                                EncoderPreference::Auto,
                                EncoderPreference::Nvenc,
                                EncoderPreference::Qsv,
                                EncoderPreference::Amf,
                                EncoderPreference::X264,
                                EncoderPreference::BuiltinAvi,
                            ] {
                                if ui
                                    .selectable_value(&mut self.config.encoder, enc, enc.label())
                                    .changed()
                                {
                                    self.config.save();
                                }
                            }
                        });
                });

                let mut dir_str = self.config.output_dir.to_string_lossy().to_string();
                ui.horizontal(|ui| {
                    ui.label("Folder Output:");
                    if ui.text_edit_singleline(&mut dir_str).changed() {
                        self.config.output_dir = dir_str.into();
                        self.config.save();
                    }
                });

                ui.separator();
                ui.label(
                    egui::RichText::new(
                        "Tips: Seret kotak wajah pemateri langsung di area pratinjau untuk memindahkannya.",
                    )
                    .size(11.5)
                    .color(egui::Color32::from_rgb(148, 163, 184)),
                );
            });
        self.show_settings = open;
    }
}

impl eframe::App for ObsPresenterApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.update_composite_and_record(ctx);
        self.draw_top_bar(ctx);
        self.draw_bottom_dock(ctx);
        self.draw_preview_canvas(ctx);
        self.draw_settings_window(ctx);

        let fps = self.config.target_fps.max(15) as f32;
        ctx.request_repaint_after(Duration::from_secs_f32(1.0 / fps));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stop_recording();
        self.config.save();
    }
}

fn draw_level_meter(ui: &mut egui::Ui, level: f32) {
    let (meter_rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 12.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(meter_rect, 3.0_f32, egui::Color32::from_rgb(30, 34, 42));
    let fill_w = meter_rect.width() * (level * 2.2).clamp(0.0, 1.0);
    let fill_color = if level > 0.65 {
        egui::Color32::from_rgb(239, 68, 68)
    } else if level > 0.35 {
        egui::Color32::from_rgb(234, 179, 8)
    } else {
        egui::Color32::from_rgb(34, 197, 94)
    };
    let fill_rect =
        egui::Rect::from_min_size(meter_rect.min, egui::vec2(fill_w, meter_rect.height()));
    ui.painter().rect_filled(fill_rect, 3.0_f32, fill_color);
}
