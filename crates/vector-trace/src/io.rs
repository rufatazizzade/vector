//! Append-only JSONL readers and writers for Vector traces (sync and async).

use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::Path;

use tokio::fs::{File as AsyncFile, OpenOptions as AsyncOpenOptions};
use tokio::io::{AsyncWriteExt, BufWriter as AsyncBufWriter};

use crate::error::TraceError;
use crate::schema::{TraceDocument, TraceEvent, TraceHeader, TraceStep};

/// Synchronous append-only JSONL trace writer.
#[derive(Debug)]
pub struct TraceWriter {
    writer: BufWriter<File>,
}

impl TraceWriter {
    /// Creates or truncates a trace file at `path`, writes the header event, and flushes.
    pub fn create(path: impl AsRef<Path>, header: &TraceHeader) -> Result<Self, TraceError> {
        header.validate_schema_version()?;
        let file = File::create(path)?;
        let mut this = Self {
            writer: BufWriter::new(file),
        };
        this.append_event(&TraceEvent::Header(header.clone()))?;
        Ok(this)
    }

    /// Opens an existing trace file in append mode without rewriting the header.
    pub fn open_append(path: impl AsRef<Path>) -> Result<Self, TraceError> {
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self {
            writer: BufWriter::new(file),
        })
    }

    /// Appends a single [`TraceEvent`] as one JSON line and flushes the buffer.
    pub fn append_event(&mut self, event: &TraceEvent) -> Result<(), TraceError> {
        let line = serde_json::to_string(event)?;
        self.writer.write_all(line.as_bytes())?;
        self.writer.write_all(b"\n")?;
        self.writer.flush()?;
        Ok(())
    }

    /// Appends a single [`TraceStep`] event as one JSON line and flushes the buffer.
    pub fn append_step(&mut self, step: &TraceStep) -> Result<(), TraceError> {
        self.append_event(&TraceEvent::Step(step.clone()))
    }

    /// Flushes any buffered data to the underlying file.
    pub fn flush(&mut self) -> Result<(), TraceError> {
        self.writer.flush()?;
        Ok(())
    }
}

/// Asynchronous append-only JSONL trace writer backed by Tokio.
#[derive(Debug)]
pub struct AsyncTraceWriter {
    writer: AsyncBufWriter<AsyncFile>,
}

impl AsyncTraceWriter {
    /// Creates or truncates a trace file at `path`, writes the header event, and flushes.
    pub async fn create(path: impl AsRef<Path>, header: &TraceHeader) -> Result<Self, TraceError> {
        header.validate_schema_version()?;
        let file = AsyncFile::create(path).await?;
        let mut this = Self {
            writer: AsyncBufWriter::new(file),
        };
        this.append_event(&TraceEvent::Header(header.clone()))
            .await?;
        Ok(this)
    }

    /// Opens an existing trace file in append mode without rewriting the header.
    pub async fn open_append(path: impl AsRef<Path>) -> Result<Self, TraceError> {
        let file = AsyncOpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .await?;
        Ok(Self {
            writer: AsyncBufWriter::new(file),
        })
    }

    /// Appends a single [`TraceEvent`] as one JSON line and flushes the buffer.
    pub async fn append_event(&mut self, event: &TraceEvent) -> Result<(), TraceError> {
        let line = serde_json::to_string(event)?;
        self.writer.write_all(line.as_bytes()).await?;
        self.writer.write_all(b"\n").await?;
        self.writer.flush().await?;
        Ok(())
    }

    /// Appends a single [`TraceStep`] event as one JSON line and flushes the buffer.
    pub async fn append_step(&mut self, step: &TraceStep) -> Result<(), TraceError> {
        self.append_event(&TraceEvent::Step(step.clone())).await
    }

    /// Flushes any buffered data to the underlying file.
    pub async fn flush(&mut self) -> Result<(), TraceError> {
        self.writer.flush().await?;
        Ok(())
    }
}

/// Parses a JSONL trace string into a validated [`TraceDocument`].
///
/// Blank lines are ignored. The first non-empty line must be a header event whose
/// `schema_version` equals [`crate::schema::SCHEMA_VERSION`]. Subsequent lines must
/// be step events.
pub fn parse_trace_jsonl(content: &str) -> Result<TraceDocument, TraceError> {
    let mut header: Option<TraceHeader> = None;
    let mut steps: Vec<TraceStep> = Vec::new();

    for (idx, raw_line) in content.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let event: TraceEvent =
            serde_json::from_str(trimmed).map_err(|source| TraceError::MalformedLine {
                line: line_no,
                source,
            })?;

        match event {
            TraceEvent::Header(hdr) => {
                if header.is_some() {
                    return Err(TraceError::UnexpectedHeader { line: line_no });
                }
                hdr.validate_schema_version()?;
                header = Some(hdr);
            }
            TraceEvent::Step(step) => {
                if header.is_none() {
                    return Err(TraceError::InvalidRecord {
                        line: line_no,
                        message: "step record appeared before header record".to_string(),
                    });
                }
                steps.push(step);
            }
        }
    }

    let hdr = header.ok_or(TraceError::MissingHeader)?;
    Ok(TraceDocument { header: hdr, steps })
}

/// Serializes a [`TraceDocument`] into newline-delimited JSON.
pub fn serialize_trace_jsonl(doc: &TraceDocument) -> Result<String, TraceError> {
    doc.header.validate_schema_version()?;

    let mut out = String::new();
    let header_line = serde_json::to_string(&TraceEvent::Header(doc.header.clone()))?;
    out.push_str(&header_line);
    out.push('\n');

    for step in &doc.steps {
        let step_line = serde_json::to_string(&TraceEvent::Step(step.clone()))?;
        out.push_str(&step_line);
        out.push('\n');
    }

    Ok(out)
}

/// Reads and parses a JSONL trace file synchronously.
pub fn read_trace_jsonl(path: impl AsRef<Path>) -> Result<TraceDocument, TraceError> {
    let content = std::fs::read_to_string(path)?;
    parse_trace_jsonl(&content)
}

/// Serializes and writes a complete [`TraceDocument`] to a JSONL file synchronously.
pub fn write_trace_jsonl(path: impl AsRef<Path>, doc: &TraceDocument) -> Result<(), TraceError> {
    let serialized = serialize_trace_jsonl(doc)?;
    std::fs::write(path, serialized)?;
    Ok(())
}

/// Reads and parses a JSONL trace file asynchronously.
pub async fn read_trace_jsonl_async(path: impl AsRef<Path>) -> Result<TraceDocument, TraceError> {
    let content = tokio::fs::read_to_string(path).await?;
    parse_trace_jsonl(&content)
}

/// Serializes and writes a complete [`TraceDocument`] to a JSONL file asynchronously.
pub async fn write_trace_jsonl_async(
    path: impl AsRef<Path>,
    doc: &TraceDocument,
) -> Result<(), TraceError> {
    let serialized = serialize_trace_jsonl(doc)?;
    tokio::fs::write(path, serialized).await?;
    Ok(())
}
