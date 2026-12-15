use image::codecs::jpeg::JpegEncoder;
use image::ColorType;
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

struct AviIndexEntry {
    offset: u32,
    size: u32,
}

/// Pure-Rust Motion-JPEG AVI writer (fallback when FFmpeg is not installed).
pub struct MjpegAviWriter {
    writer: BufWriter<File>,
    width: u32,
    height: u32,
    fps: u32,
    movi_list_pos: u64,
    movi_data_start: u64,
    total_frames_pos: u64,
    stream_length_pos: u64,
    entries: Vec<AviIndexEntry>,
}

impl MjpegAviWriter {
    pub fn create(path: &Path, width: u32, height: u32, fps: u32) -> std::io::Result<Self> {
        let file = File::create(path)?;
        let mut w = BufWriter::new(file);

        // RIFF header (patched on finalize)
        w.write_all(b"RIFF")?;
        w.write_all(&0u32.to_le_bytes())?;
        w.write_all(b"AVI ")?;

        // LIST hdrl
        w.write_all(b"LIST")?;
        let hdrl_size_pos = w.stream_position()?;
        w.write_all(&0u32.to_le_bytes())?;
        w.write_all(b"hdrl")?;

        // avih (56 bytes)
        w.write_all(b"avih")?;
        w.write_all(&56u32.to_le_bytes())?;
        let us_per_frame = (1_000_000 / fps.max(1)) as u32;
        w.write_all(&us_per_frame.to_le_bytes())?; // dwMicroSecPerFrame
        w.write_all(&(width * height * 3 * fps.max(1)).to_le_bytes())?; // dwMaxBytesPerSec
        w.write_all(&0u32.to_le_bytes())?; // dwPaddingGranularity
        w.write_all(&0x110u32.to_le_bytes())?; // dwFlags (AVIF_HASINDEX | AVIF_ISINTERLEAVED)
        let total_frames_pos = w.stream_position()?;
        w.write_all(&0u32.to_le_bytes())?; // dwTotalFrames
        w.write_all(&0u32.to_le_bytes())?; // dwInitialFrames
        w.write_all(&1u32.to_le_bytes())?; // dwStreams
        w.write_all(&(width * height * 3).to_le_bytes())?; // dwSuggestedBufferSize
        w.write_all(&width.to_le_bytes())?; // dwWidth
        w.write_all(&height.to_le_bytes())?; // dwHeight
        w.write_all(&[0u8; 16])?; // dwReserved[4]

        // LIST strl
        w.write_all(b"LIST")?;
        let strl_size_pos = w.stream_position()?;
        w.write_all(&0u32.to_le_bytes())?;
        w.write_all(b"strl")?;

        // strh (56 bytes)
        w.write_all(b"strh")?;
        w.write_all(&56u32.to_le_bytes())?;
        w.write_all(b"vids")?; // fccType
        w.write_all(b"MJPG")?; // fccHandler
        w.write_all(&0u32.to_le_bytes())?; // dwFlags
        w.write_all(&0u16.to_le_bytes())?; // wPriority
        w.write_all(&0u16.to_le_bytes())?; // wLanguage
        w.write_all(&0u32.to_le_bytes())?; // dwInitialFrames
        w.write_all(&1u32.to_le_bytes())?; // dwScale
        w.write_all(&fps.max(1).to_le_bytes())?; // dwRate
        w.write_all(&0u32.to_le_bytes())?; // dwStart
        let stream_length_pos = w.stream_position()?;
        w.write_all(&0u32.to_le_bytes())?; // dwLength
        w.write_all(&(width * height * 3).to_le_bytes())?; // dwSuggestedBufferSize
        w.write_all(&10000u32.to_le_bytes())?; // dwQuality
        w.write_all(&0u32.to_le_bytes())?; // dwSampleSize
        w.write_all(&0u16.to_le_bytes())?; // rcFrame.left
        w.write_all(&0u16.to_le_bytes())?; // rcFrame.top
        w.write_all(&(width as u16).to_le_bytes())?; // rcFrame.right
        w.write_all(&(height as u16).to_le_bytes())?; // rcFrame.bottom

        // strf (BITMAPINFOHEADER - 40 bytes)
        w.write_all(b"strf")?;
        w.write_all(&40u32.to_le_bytes())?;
        w.write_all(&40u32.to_le_bytes())?; // biSize
        w.write_all(&(width as i32).to_le_bytes())?;
        w.write_all(&(height as i32).to_le_bytes())?;
        w.write_all(&1u16.to_le_bytes())?; // biPlanes
        w.write_all(&24u16.to_le_bytes())?; // biBitCount
        w.write_all(b"MJPG")?; // biCompression
        w.write_all(&(width * height * 3).to_le_bytes())?; // biSizeImage
        w.write_all(&[0u8; 16])?; // XPels, YPels, ClrUsed, ClrImportant

        // Patch strl and hdrl sizes
        let end_hdrl = w.stream_position()?;
        let strl_size = (end_hdrl - (strl_size_pos + 4)) as u32;
        let hdrl_size = (end_hdrl - (hdrl_size_pos + 4)) as u32;
        w.seek(SeekFrom::Start(strl_size_pos))?;
        w.write_all(&strl_size.to_le_bytes())?;
        w.seek(SeekFrom::Start(hdrl_size_pos))?;
        w.write_all(&hdrl_size.to_le_bytes())?;
        w.seek(SeekFrom::Start(end_hdrl))?;

        // LIST movi
        w.write_all(b"LIST")?;
        let movi_list_pos = w.stream_position()?;
        w.write_all(&0u32.to_le_bytes())?;
        w.write_all(b"movi")?;
        let movi_data_start = w.stream_position()?;

        Ok(Self {
            writer: w,
            width,
            height,
            fps,
            movi_list_pos,
            movi_data_start,
            total_frames_pos,
            stream_length_pos,
            entries: Vec::new(),
        })
    }

    pub fn write_rgba_frame(&mut self, rgba: &[u8]) -> std::io::Result<()> {
        // Convert RGBA to RGB for JPEG encoding
        let mut rgb = Vec::with_capacity((self.width * self.height * 3) as usize);
        for chunk in rgba.chunks_exact(4) {
            rgb.push(chunk[0]);
            rgb.push(chunk[1]);
            rgb.push(chunk[2]);
        }

        let mut jpeg_buf = Vec::new();
        let mut enc = JpegEncoder::new_with_quality(&mut jpeg_buf, 82);
        enc.encode(&rgb, self.width, self.height, ColorType::Rgb8.into())
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;

        let chunk_pos = self.writer.stream_position()?;
        let rel_offset = (chunk_pos - self.movi_data_start + 4) as u32;
        let size = jpeg_buf.len() as u32;

        self.writer.write_all(b"00dc")?;
        self.writer.write_all(&size.to_le_bytes())?;
        self.writer.write_all(&jpeg_buf)?;
        if size % 2 == 1 {
            self.writer.write_all(&[0u8])?;
        }

        self.entries.push(AviIndexEntry {
            offset: rel_offset,
            size,
        });
        Ok(())
    }

    pub fn finalize(mut self) -> std::io::Result<()> {
        let movi_end = self.writer.stream_position()?;
        let movi_size = (movi_end - (self.movi_list_pos + 4)) as u32;

        // Write idx1
        self.writer.write_all(b"idx1")?;
        let idx_size = (self.entries.len() * 16) as u32;
        self.writer.write_all(&idx_size.to_le_bytes())?;
        for e in &self.entries {
            self.writer.write_all(b"00dc")?;
            self.writer.write_all(&0x10u32.to_le_bytes())?; // AVIIF_KEYFRAME
            self.writer.write_all(&e.offset.to_le_bytes())?;
            self.writer.write_all(&e.size.to_le_bytes())?;
        }

        let file_end = self.writer.stream_position()?;
        let riff_size = (file_end - 8) as u32;
        let frame_count = self.entries.len() as u32;

        self.writer.seek(SeekFrom::Start(4))?;
        self.writer.write_all(&riff_size.to_le_bytes())?;

        self.writer.seek(SeekFrom::Start(self.total_frames_pos))?;
        self.writer.write_all(&frame_count.to_le_bytes())?;

        self.writer.seek(SeekFrom::Start(self.stream_length_pos))?;
        self.writer.write_all(&frame_count.to_le_bytes())?;

        self.writer.seek(SeekFrom::Start(self.movi_list_pos))?;
        self.writer.write_all(&movi_size.to_le_bytes())?;

        self.writer.flush()?;
        let _ = self.fps;
        Ok(())
    }
}
