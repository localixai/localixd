//! A frame's plaintext, `flags(1) || body`: bit 0 of the flags says
//! the body is deflate-raw, every other bit is zero. A body of 1 KiB or more is deflated with a
//! fresh context (a compressor reset per message, so what one message holds never shapes the size
//! of another) and sent deflated only when that is smaller. Any valid deflate-raw stream opens,
//! whoever's compressor made it (RFC 1951): the browser's is zlib's, ours is `miniz_oxide`'s.

use std::ops::Deref;

use miniz_oxide::deflate::core::{
    CompressorOxide, TDEFLFlush, TDEFLStatus, compress, create_comp_flags_from_zip_params,
};
use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZFlush, MZStatus};

use crate::error::E2eError;

/// Bit 0 of a message's flags byte: the body is deflate-raw.
pub const FLAG_DEFLATE: u8 = 1;
/// Bodies shorter than this are sent as they are: compressing them gains too little.
pub const COMPRESS_FROM: usize = 1024;
/// zlib's default level, the one the browser's `CompressionStream` uses.
const LEVEL: i32 = 6;
/// What inflating starts with, at most: a body grows its buffer only as it inflates.
const FIRST_INFLATE_BYTES: usize = 64 * 1024;

/// A body opened from a frame: the plaintext after its flags byte, without a copy.
#[derive(Clone, PartialEq, Eq)]
pub struct Body {
    bytes: Vec<u8>,
    start: usize,
}

impl Body {
    /// The body as an owned vector (moves the bytes down when they follow the flags).
    #[must_use]
    pub fn into_vec(mut self) -> Vec<u8> {
        self.bytes.drain(..self.start);
        self.bytes
    }
}

impl Deref for Body {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.bytes.get(self.start..).unwrap_or_default()
    }
}

impl std::fmt::Debug for Body {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Body({} bytes)", self.len())
    }
}

/// One direction's compressor, reused (and reset) across messages: its tables are large.
pub(crate) struct Deflater(Box<CompressorOxide>);

impl Deflater {
    pub(crate) fn new() -> Self {
        // Window bits 0: no zlib header, the raw format; strategy 0: the default.
        Self(Box::new(CompressorOxide::new(
            create_comp_flags_from_zip_params(LEVEL, 0, 0),
        )))
    }

    /// Appends `flags || body` to the empty `out`, deflated when that is smaller.
    pub(crate) fn encode_into(&mut self, body: &[u8], out: &mut Vec<u8>) {
        if body.len() >= COMPRESS_FROM && self.deflate_into(body, out) {
            return;
        }
        out.clear();
        out.push(0);
        out.extend_from_slice(body);
    }

    /// Deflates into `out` after the flags; true only when it came out smaller than `body`.
    fn deflate_into(&mut self, body: &[u8], out: &mut Vec<u8>) -> bool {
        self.0.reset();
        out.clear();
        out.push(FLAG_DEFLATE);
        // Room for one byte less than the body: a stream that does not fit is not smaller.
        out.resize(body.len(), 0);
        let (mut read, mut written) = (0, 1);
        loop {
            let (Some(input), Some(output)) = (body.get(read..), out.get_mut(written..)) else {
                return false;
            };
            let (status, took, wrote) = compress(&mut self.0, input, output, TDEFLFlush::Finish);
            read += took;
            written += wrote;
            match status {
                TDEFLStatus::Done => {
                    out.truncate(written);
                    return true;
                }
                // More to come only while it still makes progress into the room left.
                TDEFLStatus::Okay if took + wrote > 0 && written < out.len() => {}
                // Out of room, or a status miniz_oxide does not give at Finish: the body goes as
                // it is, which the format always allows.
                TDEFLStatus::Okay | TDEFLStatus::BadParam | TDEFLStatus::PutBufFailed => {
                    return false;
                }
            }
        }
    }
}

impl std::fmt::Debug for Deflater {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Deflater")
    }
}

/// One direction's decompressor, reset per message.
pub(crate) struct Inflater(Box<InflateState>);

impl Inflater {
    pub(crate) fn new() -> Self {
        Self(InflateState::new_boxed(DataFormat::Raw))
    }

    /// The body of an opened plaintext: as it is, or inflated to at most `limit` bytes.
    pub(crate) fn decode(&mut self, plaintext: Vec<u8>, limit: usize) -> Result<Body, E2eError> {
        let flags = *plaintext
            .first()
            .ok_or(E2eError::Malformed("a message has no flags"))?;
        if flags & !FLAG_DEFLATE != 0 {
            return Err(E2eError::Malformed("a message has unknown flags"));
        }
        if flags & FLAG_DEFLATE == 0 {
            return Ok(Body {
                bytes: plaintext,
                start: 1,
            });
        }
        let bytes = self.inflate(plaintext.get(1..).unwrap_or_default(), limit)?;
        Ok(Body { bytes, start: 0 })
    }

    /// The whole stream, ended and nothing after it; `TooLarge` as soon as it passes `limit`.
    fn inflate(&mut self, data: &[u8], limit: usize) -> Result<Vec<u8>, E2eError> {
        self.0.reset(DataFormat::Raw);
        let first = data
            .len()
            .saturating_mul(4)
            .clamp(1, FIRST_INFLATE_BYTES.min(limit.saturating_add(1)));
        let mut out = vec![0; first];
        let (mut read, mut written) = (0, 0);
        loop {
            let (Some(input), Some(output)) = (data.get(read..), out.get_mut(written..)) else {
                return Err(E2eError::Inflate);
            };
            let step = inflate(&mut self.0, input, output, MZFlush::None);
            read += step.bytes_consumed;
            written += step.bytes_written;
            if written > limit {
                return Err(E2eError::TooLarge("a body inflates past the limit"));
            }
            match step.status {
                Ok(MZStatus::StreamEnd) if read == data.len() => {
                    out.truncate(written);
                    return Ok(out);
                }
                Ok(MZStatus::Ok) if written == out.len() => {
                    // Room for one byte past the limit, so passing it is seen.
                    let grown = out.len().saturating_mul(2).min(limit.saturating_add(1));
                    if grown <= out.len() {
                        return Err(E2eError::TooLarge("a body inflates past the limit"));
                    }
                    out.resize(grown, 0);
                }
                Ok(MZStatus::Ok) if step.bytes_consumed + step.bytes_written > 0 => {}
                // Bytes after the end of the stream (the browser's `DecompressionStream` refuses
                // them too), or no progress with room left: the input ended before the stream.
                Ok(MZStatus::StreamEnd | MZStatus::Ok | MZStatus::NeedDict) | Err(_) => {
                    return Err(E2eError::Inflate);
                }
            }
        }
    }
}

impl std::fmt::Debug for Inflater {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Inflater")
    }
}
