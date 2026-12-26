//! Port of mysqlnd_protocol_frame_codec.c (and mysqlnd_read_buffer.c): the
//! frames of the protocol (a 3-byte length and a sequence number), and the
//! compressed envelopes around them.

use flate2::{Decompress, FlushDecompress, Status as ZStatus};

use super::alloc::{self, Block, MndStr};
use super::enum_n_def::*;
use super::statistics::Stats;
use super::structs::{Diags, ErrorInfo, MYSQLND_SERVER_GONE};
use super::tables::*;
use super::vio::Vio;

/// `MYSQLND_HEADER_SIZE`: what a buffer given to [`Pfc::send`] leaves free
/// in front of the payload.
pub(crate) const HEADER_SIZE: usize = 4;
const COMPRESSED_HEADER_SIZE: usize = 3;

/// `MYSQLND_PFC`.
pub(crate) struct Pfc {
    pub(crate) compressed: bool,
    pub(crate) ssl: bool,
    /// `MYSQLND_PROTOCOL_FLAG_USE_COMPRESSION`.
    pub(crate) use_compression: bool,
    pub(crate) sha256_server_public_key: Option<MndStr>,
    /// The packets' numbers wrap at 255.
    pub(crate) packet_no: u8,
    pub(crate) compressed_envelope_packet_no: u8,
    /// `MYSQLND_READ_BUFFER`: a decompressed envelope and how much of it
    /// was read.
    uncompressed_data: Option<ReadBuffer>,
    /// Commands are put together and responses read here, so it bounds a
    /// response's size (rows have their own memory).
    pub(crate) cmd_buffer: Vec<u8>,
    cmd_buffer_block: Block,
    persistent: bool,
    _block: Block,
}

struct ReadBuffer {
    data: Vec<u8>,
    offset: usize,
    _blocks: [Block; 2],
}

fn int3store(b: &mut [u8], v: usize) {
    b[..3].copy_from_slice(&(v as u32).to_le_bytes()[..3]);
}

pub(crate) fn uint3korr(b: &[u8]) -> usize {
    usize::from(b[0]) | usize::from(b[1]) << 8 | usize::from(b[2]) << 16
}

impl Pfc {
    /// `mysqlnd_pfc::init`: `net_cmd_buffer_size` is the ini setting.
    pub(crate) fn new(net_cmd_buffer_size: u32, persistent: bool) -> Pfc {
        let mut pfc = Pfc {
            compressed: false,
            ssl: false,
            use_compression: false,
            sha256_server_public_key: None,
            packet_no: 0,
            compressed_envelope_packet_no: 0,
            uncompressed_data: None,
            cmd_buffer: Vec::new(),
            cmd_buffer_block: Block::default(),
            persistent,
            _block: Block::pecalloc(alloc::SIZEOF_PFC, persistent),
        };
        let _ = pfc.set_net_cmd_buffer_size(net_cmd_buffer_size);
        pfc
    }

    /// `set_client_option(MYSQLND_OPT_NET_CMD_BUFFER_SIZE)`.
    pub(crate) fn set_net_cmd_buffer_size(&mut self, size: u32) -> Status {
        if (size as usize) < MYSQLND_NET_CMD_BUFFER_MIN_SIZE {
            return Err(Fail);
        }
        let size = size as usize;
        if self.cmd_buffer.is_empty() {
            self.cmd_buffer_block = Block::pemalloc(size, self.persistent);
        } else {
            self.cmd_buffer_block.perealloc(size, self.persistent);
        }
        self.cmd_buffer.resize(size, 0);
        Ok(())
    }

    /// `mysqlnd_pfc::reset`: every command starts at packet 0.
    pub(crate) fn reset(&mut self) {
        self.packet_no = 0;
        self.compressed_envelope_packet_no = 0;
    }

    /// `mysqlnd_pfc::free_contents`.
    pub(crate) fn free_contents(&mut self) {
        self.uncompressed_data = None;
        self.sha256_server_public_key = None;
    }

    /// `write_compressed_packet`.
    fn write_compressed_packet(&mut self, vio: &mut Vio, payload: &[u8]) -> isize {
        let mut out = vec![0; HEADER_SIZE + COMPRESSED_HEADER_SIZE];
        match encode(payload) {
            Some(z) => {
                int3store(&mut out[HEADER_SIZE..], payload.len());
                int3store(&mut out, z.len());
                out.extend_from_slice(&z);
            }
            None => {
                int3store(&mut out, payload.len());
                out.extend_from_slice(payload);
            }
        }
        out[3] = self.compressed_envelope_packet_no;
        let sent = vio.network_write(&out);
        self.compressed_envelope_packet_no = self.compressed_envelope_packet_no.wrapping_add(1);
        sent
    }

    /// `mysqlnd_pfc::send`: the payload `buffer[HEADER_SIZE..]` in as many
    /// packets as it takes. The free bytes in front of it (and, for a long
    /// payload, the last ones of the packet before) hold each header while it
    /// is written. 0 is an error, set in `error_info`.
    pub(crate) fn send(
        &mut self,
        vio: &mut Vio,
        buffer: &mut [u8],
        stats: &Stats,
        error_info: &ErrorInfo,
    ) -> usize {
        let count = buffer.len() - HEADER_SIZE;
        let _compress_buf = self.compressed.then(|| {
            let headers = HEADER_SIZE + COMPRESSED_HEADER_SIZE + HEADER_SIZE;
            Block::emalloc(headers + count.min(MYSQLND_MAX_PACKET_SIZE))
        });
        let mut packets_sent = 1u64;
        let mut left = count;
        let mut p = 0;
        let mut bytes_sent;
        loop {
            let to_be_sent = left.min(MYSQLND_MAX_PACKET_SIZE);
            let frame = &mut buffer[p..p + to_be_sent + HEADER_SIZE];
            let mut safe_storage = [0; HEADER_SIZE];
            safe_storage.copy_from_slice(&frame[..HEADER_SIZE]);
            int3store(frame, to_be_sent);
            frame[3] = self.packet_no;
            if self.compressed {
                if to_be_sent <= MYSQLND_MAX_PACKET_SIZE - HEADER_SIZE {
                    bytes_sent = self.write_compressed_packet(vio, frame);
                } else {
                    // The size with the header does not fit an envelope: two
                    // of them, the first of an arbitrary size.
                    let (a, b) = frame.split_at(8192);
                    self.write_compressed_packet(vio, a);
                    bytes_sent = self.write_compressed_packet(vio, b);
                }
            } else {
                bytes_sent = vio.network_write(frame);
                self.compressed_envelope_packet_no =
                    self.compressed_envelope_packet_no.wrapping_add(1);
            }
            frame[..HEADER_SIZE].copy_from_slice(&safe_storage);
            self.packet_no = self.packet_no.wrapping_add(1);
            p += to_be_sent;
            left -= to_be_sent;
            packets_sent += 1;
            // A payload whose last packet is full ends with an empty one.
            if bytes_sent <= 0 || !(left > 0 || to_be_sent == MYSQLND_MAX_PACKET_SIZE) {
                break;
            }
        }
        let overhead = packets_sent * HEADER_SIZE as u64;
        stats.inc_by(STAT_BYTES_SENT, count as u64 + overhead);
        stats.inc_by(STAT_PROTOCOL_OVERHEAD_OUT, overhead);
        stats.inc_by(STAT_PACKETS_SENT, packets_sent);
        if bytes_sent <= 0 {
            error_info.set_client_error(
                CR_SERVER_GONE_ERROR,
                UNKNOWN_SQLSTATE,
                MYSQLND_SERVER_GONE,
            );
            return 0;
        }
        bytes_sent as usize
    }

    /// `read_compressed_packet_from_stream_and_fill_read_buffer`.
    fn read_compressed_packet(
        &mut self,
        vio: &mut Vio,
        net_payload_size: usize,
        stats: &Stats,
    ) -> Status {
        let mut comp_header = [0; COMPRESSED_HEADER_SIZE];
        vio.network_read(&mut comp_header, stats)?;
        let decompressed_size = uint3korr(&comp_header);
        // Both sizes are 3 bytes: at most 16 MB each.
        let mut data = vec![0; net_payload_size];
        // The C reads what is not compressed into the read buffer itself.
        let compressed_data = (decompressed_size != 0).then(|| Block::emalloc(net_payload_size));
        let size = match decompressed_size {
            0 => net_payload_size,
            n => n,
        };
        let read_buffer = || {
            [
                Block::emalloc(alloc::SIZEOF_READ_BUFFER),
                Block::emalloc(size),
            ]
        };
        let mut blocks = compressed_data.is_none().then(read_buffer);
        vio.network_read(&mut data, stats)?;
        let _blocks = blocks.take().unwrap_or_else(read_buffer);
        // 0: the data is not compressed
        if decompressed_size != 0 {
            data = decode(&data, decompressed_size)?;
        }
        self.uncompressed_data = Some(ReadBuffer {
            data,
            offset: 0,
            _blocks,
        });
        Ok(())
    }

    /// `mysqlnd_pfc::receive`: fills `buffer`.
    ///
    /// The C ignores a failure to fill the read buffer and recurses, which
    /// then fails to read the next header, or reads the uninitialized rest
    /// of the buffer; here it fails at once.
    pub(crate) fn receive(
        &mut self,
        vio: &mut Vio,
        buffer: &mut [u8],
        stats: &Stats,
        diags: &mut Diags,
    ) -> Status {
        if !self.compressed {
            return vio.network_read(buffer, stats);
        }
        let mut done = 0;
        loop {
            if let Some(ReadBuffer { data, offset, .. }) = &mut self.uncompressed_data {
                let n = (data.len() - *offset).min(buffer.len() - done);
                buffer[done..done + n].copy_from_slice(&data[*offset..*offset + n]);
                *offset += n;
                done += n;
                if *offset == data.len() {
                    self.uncompressed_data = None;
                }
            }
            if done == buffer.len() {
                return Ok(());
            }
            let mut net_header = [0; HEADER_SIZE];
            vio.network_read(&mut net_header, stats)?;
            let net_payload_size = uint3korr(&net_header);
            let packet_no = net_header[3];
            if self.compressed_envelope_packet_no != packet_no {
                diags.error(format!(
                    "Packets out of order. Expected {} received {packet_no}. Packet size={net_payload_size}",
                    self.compressed_envelope_packet_no
                ));
                return Err(Fail);
            }
            self.compressed_envelope_packet_no = self.compressed_envelope_packet_no.wrapping_add(1);
            self.read_compressed_packet(vio, net_payload_size, stats)?;
        }
    }
}

/// `mysqlnd_pfc::encode`: zlib's `compress()`, or `None` when the result is
/// longer than the data.
fn encode(data: &[u8]) -> Option<Vec<u8>> {
    let mut c = flate2::Compress::new(flate2::Compression::default(), true);
    let mut out = Vec::with_capacity(data.len());
    match c.compress_vec(data, &mut out, flate2::FlushCompress::Finish) {
        Ok(ZStatus::StreamEnd) if out.len() <= data.len() => Some(out),
        _ => None,
    }
}

/// `mysqlnd_pfc::decode`: zlib's `uncompress()` into `size` bytes. A result
/// that is longer fails; the rest of a shorter one reads as zeros.
fn decode(data: &[u8], size: usize) -> Result<Vec<u8>, Fail> {
    let mut out = vec![0; size];
    match Decompress::new(true).decompress(data, &mut out, FlushDecompress::Finish) {
        Ok(ZStatus::StreamEnd) => Ok(out),
        _ => Err(Fail),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compression_round_trip_and_limits() {
        let data = b"abc".repeat(1000);
        let z = encode(&data).expect("shorter");
        assert_eq!(decode(&z, data.len()).unwrap(), data);
        // The size a server announces is a limit, not a hint.
        assert!(decode(&z, data.len() - 1).is_err());
        assert_eq!(decode(&z, data.len() + 2).unwrap().len(), data.len() + 2);
        assert!(decode(&z[..z.len() - 1], data.len()).is_err());
        assert!(decode(b"junk", 10).is_err());
        assert!(encode(b"abc").is_none());
    }
}
