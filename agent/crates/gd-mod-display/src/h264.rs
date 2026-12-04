//! Annex-B H.264 framing: cut the encoder's byte stream into access units
//! (one per frame, each starting with an AUD) and read the SPS for the
//! WebCodecs codec string.

/// Byte offsets of every NAL start code (`00 00 01`, or `00 00 00 01` with the
/// leading zero included) and the NAL's type.
pub fn nals(data: &[u8]) -> Vec<(usize, u8)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 3 < data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            let start = if i > 0 && data[i - 1] == 0 { i - 1 } else { i };
            out.push((start, data[i + 3] & 0x1f));
            i += 3;
        } else {
            i += 1;
        }
    }
    out
}

pub fn is_key(au: &[u8]) -> bool {
    nals(au).iter().any(|&(_, t)| t == 5)
}

/// `avc1.PPCCLL` from the SPS in `au`, if it has one.
pub fn codec_string(au: &[u8]) -> Option<String> {
    let (start, _) = nals(au).into_iter().find(|&(_, t)| t == 7)?;
    let header = start + if au[start] == 0 && au.get(start + 2) == Some(&0) { 4 } else { 3 };
    let b = au.get(header + 1..header + 4)?;
    Some(format!("avc1.{:02X}{:02X}{:02X}", b[0], b[1], b[2]))
}

/// Collects bytes and hands out whole access units. NVENC starts every
/// frame with an AUD (type 9), so a frame ends where the next AUD begins,
/// or when the encoder goes quiet ([`AuSplitter::flush`]).
#[derive(Default)]
pub struct AuSplitter {
    buf: Vec<u8>,
}

impl AuSplitter {
    pub fn push(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
        self.buf.extend_from_slice(data);
        let starts: Vec<usize> =
            nals(&self.buf).into_iter().filter(|&(s, t)| t == 9 && s > 0).map(|(s, _)| s).collect();
        let mut out = Vec::new();
        let mut from = 0;
        for s in starts {
            if s > from {
                out.push(self.buf[from..s].to_vec());
                from = s;
            }
        }
        self.buf.drain(..from);
        out
    }

    /// The pending bytes as one access unit (the encoder has gone quiet).
    pub fn flush(&mut self) -> Option<Vec<u8>> {
        // a lone partial start code is not a frame
        (self.buf.len() > 5).then(|| std::mem::take(&mut self.buf))
    }

    pub fn pending(&self) -> usize {
        self.buf.len()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn au(types: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        for &t in types {
            v.extend_from_slice(&[0, 0, 0, 1, t]);
            if t == 7 {
                v.extend_from_slice(&[0x64, 0x00, 0x2A, 0xAC]);
            } else {
                v.extend_from_slice(&[0x88, 0x84, 0x21]);
            }
        }
        v
    }

    #[test]
    fn splits_on_aud_and_flushes_the_last_frame() {
        let key = au(&[9, 7, 8, 5]);
        let delta = au(&[9, 1]);
        let stream = [key.clone(), delta.clone(), delta.clone()].concat();
        let mut s = AuSplitter::default();
        // feed in awkward pieces
        let mut got = Vec::new();
        for chunk in stream.chunks(7) {
            got.extend(s.push(chunk));
        }
        got.extend(s.flush());
        assert_eq!(got, vec![key.clone(), delta.clone(), delta]);
        assert!(is_key(&got[0]) && !is_key(&got[1]));
        assert_eq!(codec_string(&got[0]).as_deref(), Some("avc1.64002A"));
        assert_eq!(codec_string(&got[1]), None);
        assert!(s.flush().is_none());
    }

    #[test]
    fn three_byte_start_codes() {
        let v = [0u8, 0, 1, 0x67, 0x4D, 0x40, 0x28, 0, 0, 1, 0x65, 1];
        assert_eq!(nals(&v), vec![(0, 7), (7, 5)]);
        assert_eq!(codec_string(&v).as_deref(), Some("avc1.4D4028"));
    }
}
