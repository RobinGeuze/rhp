//! The `php://output` stream of php's ext/standard/php_fopen_wrapper.c.

use crate::main::streams::ops::{OpsStream, StreamOps};
use crate::{Host, Thrown};

/// `php_stream_output_ops`. Its write is php's output layer, which only the
/// VM reaches: it writes and tells the stream ([`OpsStream::wrote`]).
struct Output;

impl StreamOps for Output {
    fn label(&self) -> &'static str {
        "Output"
    }
    fn read(&mut self, _: &mut [u8], eof: &mut bool, _: &mut Vec<(i64, String)>) -> isize {
        *eof = true;
        -1
    }
    fn write(&mut self, data: &[u8]) -> isize {
        data.len() as isize
    }
    fn close(&mut self, _: &mut dyn Host) -> Result<bool, Thrown> {
        Ok(true)
    }
}

/// The stream of `php://output` (`uri` as the script wrote it).
pub fn output_stream(uri: &[u8]) -> OpsStream {
    let mut s = OpsStream::new(Box::new(Output), b"wb", uri.to_vec());
    s.wrapper_label = Some("PHP");
    s
}
