use crate::config::{ChromaKeyMode, PresenterOverlayConfig, WebcamShape};
use crate::types::RgbaFrame;
use std::sync::Arc;

/// Composites the screen capture frame and the presenter webcam overlay into an Arc<RgbaFrame>.
/// Uses zero-copy fast path when screen matches target dimensions and webcam is disabled.
pub fn composite_frames(
    screen: Option<&Arc<RgbaFrame>>,
    webcam: Option<&Arc<RgbaFrame>>,
    presenter: &PresenterOverlayConfig,
    target_w: u32,
    target_h: u32,
) -> Arc<RgbaFrame> {
    let webcam_active = presenter.enabled
        && webcam
            .map(|c| c.width > 0 && c.height > 0)
            .unwrap_or(false);

    // Zero-copy fast path when only screen share is active at matching resolution
    if !webcam_active {
        if let Some(scr) = screen {
            if scr.width == target_w && scr.height == target_h {
                return Arc::clone(scr);
            }
            return Arc::new(resize_rgba_nearest(scr, target_w, target_h));
        }
        return Arc::new(RgbaFrame::solid(target_w, target_h, [18, 20, 24, 255]));
    }

    let mut canvas = match screen {
        Some(scr) if scr.width == target_w && scr.height == target_h => (**scr).clone(),
        Some(scr) => resize_rgba_nearest(scr, target_w, target_h),
        None => RgbaFrame::solid(target_w, target_h, [18, 20, 24, 255]),
    };

    let cam = webcam.expect("checked above");
    let ov_w = ((presenter.width * target_w as f32).round() as i32).max(64);
    let aspect = cam.height as f32 / cam.width as f32;
    let ov_h = match presenter.shape {
        WebcamShape::Circle => ov_w,
        _ => ((ov_w as f32 * aspect).round() as i32).max(48),
    };

    let ov_x = (presenter.x * target_w as f32).round() as i32;
    let ov_y = (presenter.y * target_h as f32).round() as i32;

    // Disable border automatically when chroma key is active for clean floating presenter look
    let draw_border = presenter.show_border && presenter.chroma_key == ChromaKeyMode::Off;
    let border_px = if draw_border { 2.5f32 } else { 0.0f32 };
    let border_rgb = presenter.border_color;

    let half_w = ov_w as f32 * 0.5;
    let half_h = ov_h as f32 * 0.5;
    let corner_r = (ov_w.min(ov_h) as f32 * 0.10).max(10.0);

    for py in 0..ov_h {
        let dst_y = ov_y + py;
        if dst_y < 0 || dst_y >= target_h as i32 {
            continue;
        }
        for px in 0..ov_w {
            let dst_x = ov_x + px;
            if dst_x < 0 || dst_x >= target_w as i32 {
                continue;
            }

            let sdf = match presenter.shape {
                WebcamShape::Rectangle => {
                    let dx = (px as f32 + 0.5 - half_w).abs() - half_w;
                    let dy = (py as f32 + 0.5 - half_h).abs() - half_h;
                    dx.max(dy)
                }
                WebcamShape::Circle => {
                    let dx = px as f32 + 0.5 - half_w;
                    let dy = py as f32 + 0.5 - half_h;
                    (dx * dx + dy * dy).sqrt() - half_w.min(half_h)
                }
                WebcamShape::RoundedRect => {
                    let qx = (px as f32 + 0.5 - half_w).abs() - (half_w - corner_r);
                    let qy = (py as f32 + 0.5 - half_h).abs() - (half_h - corner_r);
                    let out_x = qx.max(0.0);
                    let out_y = qy.max(0.0);
                    (out_x * out_x + out_y * out_y).sqrt() + qx.max(qy).min(0.0) - corner_r
                }
            };

            if sdf > 0.5 {
                continue;
            }

            let dst_idx = ((dst_y as u32 * target_w + dst_x as u32) * 4) as usize;

            if draw_border && sdf > -border_px {
                canvas.data[dst_idx] = border_rgb[0];
                canvas.data[dst_idx + 1] = border_rgb[1];
                canvas.data[dst_idx + 2] = border_rgb[2];
                canvas.data[dst_idx + 3] = 255;
                continue;
            }

            let u = if presenter.mirror {
                1.0 - (px as f32 / ov_w as f32)
            } else {
                px as f32 / ov_w as f32
            };
            let v = py as f32 / ov_h as f32;

            let (src_x, src_y) = if presenter.shape == WebcamShape::Circle && cam.width > cam.height
            {
                let ratio = cam.height as f32 / cam.width as f32;
                let offset = (1.0 - ratio) * 0.5;
                let sx = ((offset + u * ratio) * cam.width as f32) as u32;
                let sy = (v * cam.height as f32) as u32;
                (sx.min(cam.width - 1), sy.min(cam.height - 1))
            } else {
                let sx = (u * cam.width as f32) as u32;
                let sy = (v * cam.height as f32) as u32;
                (sx.min(cam.width - 1), sy.min(cam.height - 1))
            };

            let src_idx = ((src_y * cam.width + src_x) * 4) as usize;
            let r = cam.data[src_idx];
            let g = cam.data[src_idx + 1];
            let b = cam.data[src_idx + 2];

            // Lightweight CPU Chroma Key (Green / Blue screen removal)
            if presenter.chroma_key != ChromaKeyMode::Off {
                let rf = r as f32 / 255.0;
                let gf = g as f32 / 255.0;
                let bf = b as f32 / 255.0;
                let dominance = match presenter.chroma_key {
                    ChromaKeyMode::Green => gf - rf.max(bf),
                    ChromaKeyMode::Blue => bf - rf.max(gf),
                    ChromaKeyMode::Off => 0.0,
                };
                if dominance > presenter.chroma_threshold {
                    continue;
                }
            }

            canvas.data[dst_idx] = r;
            canvas.data[dst_idx + 1] = g;
            canvas.data[dst_idx + 2] = b;
            canvas.data[dst_idx + 3] = 255;
        }
    }

    Arc::new(canvas)
}

pub fn resize_rgba_nearest(src: &RgbaFrame, dst_w: u32, dst_h: u32) -> RgbaFrame {
    let mut out = vec![0u8; (dst_w * dst_h * 4) as usize];
    if src.width == 0 || src.height == 0 || dst_w == 0 || dst_h == 0 {
        return RgbaFrame::new(dst_w, dst_h, out);
    }
    for y in 0..dst_h {
        let sy = ((y as u64 * src.height as u64) / dst_h as u64) as u32;
        let sy = sy.min(src.height - 1);
        for x in 0..dst_w {
            let sx = ((x as u64 * src.width as u64) / dst_w as u64) as u32;
            let sx = sx.min(src.width - 1);
            let s_idx = ((sy * src.width + sx) * 4) as usize;
            let d_idx = ((y * dst_w + x) * 4) as usize;
            out[d_idx..d_idx + 4].copy_from_slice(&src.data[s_idx..s_idx + 4]);
        }
    }
    RgbaFrame::new(dst_w, dst_h, out)
}
