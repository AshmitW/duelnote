//! H.264 decoding and conversion from the length-prefixed (AVC) layout that
//! MKV and MP4 use to the start-code (Annex B) layout the decoder reads.

use std::{sync::Arc, time::Duration};

use openh264::{decoder::Decoder, formats::YUVSource};

use crate::{CaptureError, Frame, Result};

const START: [u8; 4] = [0, 0, 0, 1];

/// The decoder setup stored in an `avcC` record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvcConfig {
    pub nal_length_size: usize,
    pub sps: Vec<Vec<u8>>,
    pub pps: Vec<Vec<u8>>,
}

impl AvcConfig {
    pub fn parse(avcc: &[u8]) -> Result<Self> {
        let bad = || CaptureError::BadAvcConfig;
        if avcc.len() < 7 || avcc[0] != 1 {
            return Err(bad());
        }
        let nal_length_size = (avcc[4] & 0b11) as usize + 1;
        let mut at = 5;
        let read_sets = |count: usize, at: &mut usize| -> Result<Vec<Vec<u8>>> {
            let mut sets = Vec::with_capacity(count);
            for _ in 0..count {
                let len =
                    u16::from_be_bytes(avcc.get(*at..*at + 2).ok_or_else(bad)?.try_into().unwrap())
                        as usize;
                *at += 2;
                sets.push(avcc.get(*at..*at + len).ok_or_else(bad)?.to_vec());
                *at += len;
            }
            Ok(sets)
        };
        let sps_count = (avcc[at] & 0x1f) as usize;
        at += 1;
        let sps = read_sets(sps_count, &mut at)?;
        let pps_count = *avcc.get(at).ok_or_else(bad)? as usize;
        at += 1;
        let pps = read_sets(pps_count, &mut at)?;
        Ok(Self {
            nal_length_size,
            sps,
            pps,
        })
    }

    /// The parameter sets as an Annex B stream, to feed before the first picture.
    pub fn annexb_header(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for set in self.sps.iter().chain(&self.pps) {
            out.extend_from_slice(&START);
            out.extend_from_slice(set);
        }
        out
    }

    /// Rewrites one length-prefixed sample as Annex B.
    pub fn to_annexb(&self, sample: &[u8]) -> Result<Vec<u8>> {
        let n = self.nal_length_size;
        let mut out = Vec::with_capacity(sample.len() + 16);
        let mut at = 0;
        while at < sample.len() {
            let head = sample.get(at..at + n).ok_or(CaptureError::BadPacket)?;
            let len = head.iter().fold(0usize, |acc, b| (acc << 8) | *b as usize);
            at += n;
            let nal = sample.get(at..at + len).ok_or(CaptureError::BadPacket)?;
            out.extend_from_slice(&START);
            out.extend_from_slice(nal);
            at += len;
        }
        Ok(out)
    }
}

/// An encoded picture in Annex B layout with its presentation time.
#[derive(Clone, Debug)]
pub struct Packet {
    pub time: Duration,
    pub data: Vec<u8>,
}

/// Decodes H.264 and converts pictures to RGB only when asked, since the
/// conversion costs more than the decode and most pictures are skipped.
pub struct H264Decoder {
    inner: Decoder,
    count: u64,
}

impl H264Decoder {
    pub fn new() -> Result<Self> {
        Ok(Self {
            inner: Decoder::new().map_err(|e| CaptureError::Decode(e.to_string()))?,
            count: 0,
        })
    }

    /// Decodes one packet. Returns a frame when a picture came out and `want` is true.
    pub fn decode(&mut self, packet: &Packet, want: bool) -> Result<Option<Frame>> {
        let picture = self
            .inner
            .decode(&packet.data)
            .map_err(|e| CaptureError::Decode(e.to_string()))?;
        let Some(yuv) = picture else { return Ok(None) };
        self.count += 1;
        if !want {
            return Ok(None);
        }
        let (w, h) = yuv.dimensions();
        let mut rgb = vec![0u8; w * h * 3];
        yuv.write_rgb8(&mut rgb);
        Ok(Some(Frame {
            width: w as u32,
            height: h as u32,
            rgb: Arc::from(rgb),
            time: packet.time,
            index: self.count - 1,
        }))
    }

    /// Pictures decoded so far.
    pub fn decoded(&self) -> u64 {
        self.count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_avcc() -> Vec<u8> {
        vec![
            1, 0x64, 0, 0x28, 0xff, 0xe1, 0, 3, 0x67, 0xaa, 0xbb, 1, 0, 2, 0x68, 0xcc,
        ]
    }

    /// Encodes a picture that is red on the left and blue on the right, then
    /// decodes it the way every source does.
    #[test]
    fn decodes_what_openh264_encodes() {
        use openh264::{
            encoder::Encoder,
            formats::{RgbSliceU8, YUVBuffer},
        };
        let (w, h) = (64usize, 48usize);
        let mut rgb = vec![0u8; w * h * 3];
        for (i, px) in rgb.chunks_mut(3).enumerate() {
            let left = i % w < w / 2;
            px.copy_from_slice(if left { &[220, 30, 30] } else { &[30, 30, 220] });
        }
        let yuv = YUVBuffer::from_rgb_source(RgbSliceU8::new(&rgb, (w, h)));
        let mut encoder = Encoder::new().unwrap();
        let mut decoder = H264Decoder::new().unwrap();
        let mut frame = None;
        for i in 0..3 {
            let data = encoder.encode(&yuv).unwrap().to_vec();
            let packet = Packet {
                time: Duration::from_millis(i * 33),
                data,
            };
            frame = decoder.decode(&packet, true).unwrap().or(frame);
        }
        let frame = frame.expect("no picture came out");
        assert_eq!((frame.width, frame.height), (64, 48));
        let [r, _, b] = frame.pixel(8, 24);
        assert!(r > 150 && b < 90, "left is {:?}", frame.pixel(8, 24));
        let [r, _, b] = frame.pixel(56, 24);
        assert!(b > 150 && r < 90, "right is {:?}", frame.pixel(56, 24));
    }

    #[test]
    fn parses_avcc() {
        let c = AvcConfig::parse(&sample_avcc()).unwrap();
        assert_eq!(c.nal_length_size, 4);
        assert_eq!(c.sps, vec![vec![0x67, 0xaa, 0xbb]]);
        assert_eq!(c.pps, vec![vec![0x68, 0xcc]]);
        assert_eq!(
            c.annexb_header(),
            vec![0, 0, 0, 1, 0x67, 0xaa, 0xbb, 0, 0, 0, 1, 0x68, 0xcc]
        );
    }

    #[test]
    fn rejects_truncated_avcc() {
        let mut a = sample_avcc();
        a.truncate(10);
        assert!(AvcConfig::parse(&a).is_err());
    }

    #[test]
    fn converts_length_prefixed_samples() {
        let c = AvcConfig::parse(&sample_avcc()).unwrap();
        let sample = [0, 0, 0, 2, 0x65, 0x01, 0, 0, 0, 1, 0x41];
        assert_eq!(
            c.to_annexb(&sample).unwrap(),
            vec![0, 0, 0, 1, 0x65, 0x01, 0, 0, 0, 1, 0x41]
        );
        assert!(c.to_annexb(&[0, 0, 0, 9, 1]).is_err());
    }
}
