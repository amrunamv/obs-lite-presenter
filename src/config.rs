use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WebcamShape {
    RoundedRect,
    Circle,
    Rectangle,
}

impl WebcamShape {
    pub fn label(self) -> &'static str {
        match self {
            WebcamShape::RoundedRect => "Rounded",
            WebcamShape::Circle => "Lingkaran",
            WebcamShape::Rectangle => "Kotak",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChromaKeyMode {
    Off,
    Green,
    Blue,
}

impl ChromaKeyMode {
    pub fn label(self) -> &'static str {
        match self {
            ChromaKeyMode::Off => "Normal",
            ChromaKeyMode::Green => "Hapus Latar Hijau",
            ChromaKeyMode::Blue => "Hapus Latar Biru",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QualityPreset {
    Potato720p,
    FullHd1080p,
    Native,
}

impl QualityPreset {
    pub fn label(self) -> &'static str {
        match self {
            QualityPreset::Potato720p => "Mode Hemat / Kentang (Max 720p)",
            QualityPreset::FullHd1080p => "Full HD (Max 1080p)",
            QualityPreset::Native => "Resolusi Asli Layar (2K/4K)",
        }
    }

    pub fn max_width(self) -> Option<u32> {
        match self {
            QualityPreset::Potato720p => Some(1280),
            QualityPreset::FullHd1080p => Some(1920),
            QualityPreset::Native => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EncoderPreference {
    Auto,
    Nvenc,
    Qsv,
    Amf,
    X264,
    BuiltinAvi,
}

impl EncoderPreference {
    pub fn label(self) -> &'static str {
        match self {
            EncoderPreference::Auto => "Auto (GPU / x264 / Built-in)",
            EncoderPreference::Nvenc => "NVIDIA NVENC (H.264)",
            EncoderPreference::Qsv => "Intel QuickSync (H.264)",
            EncoderPreference::Amf => "AMD AMF (H.264)",
            EncoderPreference::X264 => "CPU libx264 (MP4)",
            EncoderPreference::BuiltinAvi => "Built-in MJPEG (Tanpa FFmpeg)",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresenterOverlayConfig {
    /// Whether the presenter webcam is visible on screen.
    pub enabled: bool,
    /// Normalized X position (0.0..1.0) of top-left corner on canvas.
    pub x: f32,
    /// Normalized Y position (0.0..1.0) of top-left corner on canvas.
    pub y: f32,
    /// Normalized width (0.08..0.60) relative to canvas width.
    pub width: f32,
    pub shape: WebcamShape,
    pub mirror: bool,
    pub show_border: bool,
    pub border_color: [u8; 3],
    pub chroma_key: ChromaKeyMode,
    /// Threshold (0.10..0.90) for green/blue background removal.
    pub chroma_threshold: f32,
}

impl Default for PresenterOverlayConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            x: 0.74,
            y: 0.68,
            width: 0.22,
            shape: WebcamShape::RoundedRect,
            mirror: true,
            show_border: true,
            border_color: [56, 189, 248],
            chroma_key: ChromaKeyMode::Off,
            chroma_threshold: 0.35,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub screen_enabled: bool,
    pub selected_monitor_idx: usize,
    pub selected_webcam_idx: usize,
    pub selected_mic_idx: usize,
    pub mic_muted: bool,
    pub mic_gain: f32,
    pub desktop_audio_enabled: bool,
    pub desktop_muted: bool,
    pub desktop_gain: f32,
    pub target_fps: u32,
    pub quality_preset: QualityPreset,
    pub presenter: PresenterOverlayConfig,
    pub encoder: EncoderPreference,
    pub output_dir: PathBuf,
}

impl Default for AppConfig {
    fn default() -> Self {
        let default_output = directories::UserDirs::new()
            .and_then(|u| u.video_dir().map(|p| p.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("recordings"));

        Self {
            screen_enabled: true,
            selected_monitor_idx: 0,
            selected_webcam_idx: 0,
            selected_mic_idx: 0,
            mic_muted: false,
            mic_gain: 1.0,
            desktop_audio_enabled: true,
            desktop_muted: false,
            desktop_gain: 1.0,
            target_fps: 30,
            quality_preset: QualityPreset::FullHd1080p,
            presenter: PresenterOverlayConfig::default(),
            encoder: EncoderPreference::Auto,
            output_dir: default_output,
        }
    }
}

impl AppConfig {
    fn config_path() -> PathBuf {
        directories::ProjectDirs::from("com", "obslite", "obs-lite-presenter")
            .map(|d| d.config_dir().join("config.json"))
            .unwrap_or_else(|| PathBuf::from("obs_lite_presenter_config.json"))
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(content) = std::fs::read_to_string(&path) {
            if let Ok(cfg) = serde_json::from_str::<Self>(&content) {
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }
}
