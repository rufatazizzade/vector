//! Bounded in-memory ring buffer and failure-only disk flush for CDP screencast frames.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use vector_cdp::domains::page::ScreencastFrameMetadata;

/// Default maximum number of JPEG frames kept in memory per screencast session.
pub const DEFAULT_SCREENCAST_CAPACITY: usize = 80;

/// Single captured screencast frame kept in memory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreencastFrame {
    pub seq: u64,
    pub timestamp_ms: u64,
    pub data_base64: String,
    pub metadata: ScreencastFrameMetadata,
}

/// Entry emitted in `manifest.json` when screencast frames are flushed on failure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreencastManifestEntry {
    pub seq: u64,
    pub timestamp_ms: u64,
    pub file: String,
    pub metadata: ScreencastFrameMetadata,
}

/// Bounded ring buffer holding recent CDP screencast frames.
///
/// Consecutive identical payloads are skipped so only pixel changes consume slots.
#[derive(Debug, Clone)]
pub struct ScreencastBuffer {
    capacity: usize,
    next_seq: u64,
    frames: VecDeque<ScreencastFrame>,
}

impl Default for ScreencastBuffer {
    fn default() -> Self {
        Self::new(DEFAULT_SCREENCAST_CAPACITY)
    }
}

impl ScreencastBuffer {
    /// Creates a new ring buffer keeping at most `capacity` frames.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            next_seq: 1,
            frames: VecDeque::with_capacity(capacity.min(128)),
        }
    }

    /// Pushes a frame if non-empty capacity and payload differs from the previous frame.
    ///
    /// Returns `true` if the frame was stored.
    pub fn push(
        &mut self,
        timestamp_ms: u64,
        data_base64: String,
        metadata: ScreencastFrameMetadata,
    ) -> bool {
        if self.capacity == 0 {
            return false;
        }
        if let Some(last) = self.frames.back() {
            if last.data_base64 == data_base64 {
                return false;
            }
        }
        if self.frames.len() >= self.capacity {
            self.frames.pop_front();
        }
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        self.frames.push_back(ScreencastFrame {
            seq,
            timestamp_ms,
            data_base64,
            metadata,
        });
        true
    }

    /// Number of frames currently buffered.
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// Returns `true` if no frames are buffered.
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Returns a slice-ordered view of the buffered frames.
    pub fn frames(&self) -> &VecDeque<ScreencastFrame> {
        &self.frames
    }

    /// Drains all buffered frames in chronological order.
    pub fn drain_all(&mut self) -> Vec<ScreencastFrame> {
        self.frames.drain(..).collect()
    }
}

/// Writes buffered screencast frames as `frame-XXXX.jpg` plus `manifest.json`.
///
/// Returns an empty list without creating `dir` when `frames` is empty.
pub async fn flush_screencast_frames(
    dir: impl AsRef<Path>,
    frames: &[ScreencastFrame],
) -> std::io::Result<Vec<PathBuf>> {
    if frames.is_empty() {
        return Ok(Vec::new());
    }
    let dir = dir.as_ref();
    tokio::fs::create_dir_all(dir).await?;

    let mut written = Vec::with_capacity(frames.len() + 1);
    let mut manifest = Vec::with_capacity(frames.len());
    for (idx, frame) in frames.iter().enumerate() {
        let bytes = decode_base64(&frame.data_base64)
            .map_err(|msg| std::io::Error::new(std::io::ErrorKind::InvalidData, msg))?;
        let filename = format!("frame-{:04}.jpg", idx + 1);
        let path = dir.join(&filename);
        tokio::fs::write(&path, bytes).await?;
        written.push(path);
        manifest.push(ScreencastManifestEntry {
            seq: frame.seq,
            timestamp_ms: frame.timestamp_ms,
            file: filename,
            metadata: frame.metadata.clone(),
        });
    }

    let manifest_path = dir.join("manifest.json");
    let manifest_json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    tokio::fs::write(&manifest_path, manifest_json).await?;
    written.push(manifest_path);

    Ok(written)
}

/// Minimal dependency-free base64 decoder for CDP JPEG payloads.
fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    fn val(b: u8) -> Result<u8, String> {
        match b {
            b'A'..=b'Z' => Ok(b - b'A'),
            b'a'..=b'z' => Ok(b - b'a' + 26),
            b'0'..=b'9' => Ok(b - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("invalid base64 byte: {b}")),
        }
    }
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let (chunks, rem) = clean.as_chunks::<4>();
    if !rem.is_empty() {
        return Err(format!(
            "invalid base64 length: expected multiple of 4, got {} trailing byte(s)",
            rem.len()
        ));
    }
    let mut out = Vec::with_capacity(chunks.len() * 3);
    for chunk in chunks {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2])?;
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3])?;
                out.push((c << 6) | d);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(ts: f64) -> ScreencastFrameMetadata {
        ScreencastFrameMetadata {
            offset_top: 0.0,
            page_scale_factor: 1.0,
            device_width: 1280.0,
            device_height: 720.0,
            scroll_offset_x: 0.0,
            scroll_offset_y: 0.0,
            timestamp: Some(ts),
        }
    }

    #[test]
    fn buffer_evicts_oldest_when_full() {
        let mut buf = ScreencastBuffer::new(2);
        assert!(buf.push(1, "AAAA".to_string(), meta(1.0)));
        assert!(buf.push(2, "BBBB".to_string(), meta(2.0)));
        assert!(buf.push(3, "CCCC".to_string(), meta(3.0)));
        assert_eq!(buf.len(), 2);
        let drained = buf.drain_all();
        assert_eq!(drained[0].data_base64, "BBBB");
        assert_eq!(drained[0].seq, 2);
        assert_eq!(drained[1].data_base64, "CCCC");
        assert_eq!(drained[1].seq, 3);
        assert!(buf.is_empty());
    }

    #[test]
    fn buffer_skips_consecutive_identical_frames() {
        let mut buf = ScreencastBuffer::new(4);
        assert!(buf.push(1, "AAAA".to_string(), meta(1.0)));
        assert!(!buf.push(2, "AAAA".to_string(), meta(2.0)));
        assert!(buf.push(3, "BBBB".to_string(), meta(3.0)));
        assert!(buf.push(4, "AAAA".to_string(), meta(4.0)));
        assert_eq!(buf.len(), 3);
    }

    #[test]
    fn zero_capacity_buffer_stores_nothing() {
        let mut buf = ScreencastBuffer::new(0);
        assert!(!buf.push(1, "AAAA".to_string(), meta(1.0)));
        assert!(buf.is_empty());
    }

    #[tokio::test]
    async fn flush_empty_does_not_create_dir() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("vector-sc-empty-{}", uuid::Uuid::new_v4()));
        let written = flush_screencast_frames(&dir, &[]).await?;
        assert!(written.is_empty());
        assert!(!dir.exists());
        Ok(())
    }

    #[tokio::test]
    async fn flush_writes_frames_and_manifest() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("vector-sc-test-{}", uuid::Uuid::new_v4()));
        let frames = vec![
            ScreencastFrame {
                seq: 1,
                timestamp_ms: 100,
                data_base64: "AQID".to_string(),
                metadata: meta(1.0),
            },
            ScreencastFrame {
                seq: 2,
                timestamp_ms: 200,
                data_base64: "BAUG".to_string(),
                metadata: meta(2.0),
            },
        ];
        let written = flush_screencast_frames(&dir, &frames).await?;
        assert_eq!(written.len(), 3);
        assert_eq!(std::fs::read(dir.join("frame-0001.jpg"))?, vec![1, 2, 3]);
        assert_eq!(std::fs::read(dir.join("frame-0002.jpg"))?, vec![4, 5, 6]);
        let manifest_text = std::fs::read_to_string(dir.join("manifest.json"))?;
        let manifest: Vec<ScreencastManifestEntry> = serde_json::from_str(&manifest_text)?;
        assert_eq!(manifest.len(), 2);
        assert_eq!(manifest[0].file, "frame-0001.jpg");
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
