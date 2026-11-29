//! Lines in, lines out, over any pair of byte streams (stdio, a harness's pipes): one JSON
//! message a line, each bounded, as the ACP SDK's `Lines` takes them.

use std::io;
use std::pin::Pin;

use futures::{Sink, SinkExt, Stream, StreamExt as _};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::codec::{FramedRead, FramedWrite, LinesCodec, LinesCodecError};

/// The outgoing half: each line sent is written with its newline.
pub type LineSink = Pin<Box<dyn Sink<String, Error = io::Error> + Send>>;

/// The incoming half: each line without its newline; a line past the bound, or a read that
/// fails, is an error that ends the connection.
pub type LineStream = Pin<Box<dyn Stream<Item = io::Result<String>> + Send>>;

/// Both halves of one connection.
pub type Lines = (LineSink, LineStream);

/// Lines over `read` and `write`, each at most `most` bytes.
pub fn over<R, W>(read: R, write: W, most: usize) -> Lines
where
    R: AsyncRead + Send + 'static,
    W: AsyncWrite + Send + 'static,
{
    let incoming = FramedRead::new(read, LinesCodec::new_with_max_length(most))
        .map(|line| line.map_err(io_error));
    let outgoing =
        SinkExt::<String>::sink_map_err(FramedWrite::new(write, LinesCodec::new()), io_error);
    (Box::pin(outgoing), Box::pin(incoming))
}

/// Lines over this process's standard input and output (`localixd acp`).
pub fn stdio(most: usize) -> Lines {
    over(tokio::io::stdin(), tokio::io::stdout(), most)
}

fn io_error(error: LinesCodecError) -> io::Error {
    match error {
        LinesCodecError::MaxLineLengthExceeded => io::Error::new(
            io::ErrorKind::InvalidData,
            "a message longer than the daemon takes",
        ),
        LinesCodecError::Io(error) => error,
    }
}
