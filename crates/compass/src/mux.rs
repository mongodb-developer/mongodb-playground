// SPDX-License-Identifier: SSPL-1.0
//! The framing the Compass web client uses over its one WebSocket: a TCP-over-WebSocket tunnel. Every binary frame is a
//! BSON header followed by raw bytes of one virtual TCP connection ("stream"):
//!
//! ```text
//! [BSON header {v, sa, sp, da, dp, sz[, er]}][payload: sz bytes of the stream]
//! ```
//!
//! Client to server: `sa`/`sp` name the stream (`sp` is a port the client picked); `da`/`dp` are the MongoDB address the
//! driver dialled, which this proxy ignores (there is only one database). Server to client: `dp` is the client's `sp`.
//! `v: -1` closes a stream (`er` says why). The stream carries ordinary MongoDB wire messages, which can span frames or
//! share one, so each stream is reassembled here before the wire codec sees it. This matches
//! `packages/compass-web/src/multiplex-link.ts` in MongoDB Compass (commit f39797b).

use std::collections::HashMap;

use mongodb::bson::{doc, Document};

/// The header fields the proxy reads.
#[derive(Debug, PartialEq)]
pub struct Header {
    /// 1 for data, -1 for "this stream is closed".
    pub v: i32,
    /// The client's port for the stream (client frames: `sp`; server frames: the same number as `dp`).
    pub port: i32,
    /// The page asked to end the sandbox session for good (the Reset button): `sandbox: {reset: 1}` in the header.
    pub reset: bool,
}

fn int(d: &Document, key: &str) -> Option<i32> {
    match d.get(key)? {
        mongodb::bson::Bson::Int32(n) => Some(*n),
        mongodb::bson::Bson::Int64(n) => i32::try_from(*n).ok(),
        mongodb::bson::Bson::Double(n) if n.fract() == 0.0 => Some(*n as i32),
        _ => None,
    }
}

/// Split a client frame into its header and payload; `None` if it is malformed.
pub fn parse_frame(data: &[u8]) -> Option<(Header, &[u8])> {
    let len = i32::from_le_bytes(data.get(..4)?.try_into().ok()?);
    if len < 5 || len as usize > data.len() {
        return None;
    }
    let (head, payload) = data.split_at(len as usize);
    // the header is flat (a sub-document at most): refuse a deeply nested one before the recursive parser sees it
    if !crate::wire::nesting_ok(head, 4) {
        return None;
    }
    let d = Document::from_reader(head).ok()?;
    let v = int(&d, "v")?;
    let port = int(&d, "sp")?;
    if let Some(sz) = int(&d, "sz") {
        if sz < 0 || sz as usize != payload.len() {
            return None;
        }
    }
    let reset = d.get_document("sandbox").ok().is_some_and(|s| {
        matches!(
            s.get("reset"),
            Some(mongodb::bson::Bson::Boolean(true)) | Some(mongodb::bson::Bson::Int32(1))
        )
    });
    Some((Header { v, port, reset }, payload))
}

fn header_doc(v: i32, client_port: i32, size: usize, error: Option<&str>) -> Document {
    let mut d = doc! { "v": v, "sa": "localhost", "sp": 0, "da": "localhost", "dp": client_port, "sz": size as i32 };
    if let Some(e) = error {
        d.insert("er", e);
    }
    d
}

/// A server-to-client frame carrying `payload` for the stream the client calls `client_port`.
pub fn data_frame(client_port: i32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 80);
    header_doc(1, client_port, payload.len(), None)
        .to_writer(&mut out)
        .expect("a BSON document encodes to a Vec");
    out.extend_from_slice(payload);
    out
}

/// A server-to-client frame about the session itself, not a stream (`dp` 0, which no client stream uses, so Compass ignores
/// it). The page watches for it to show a countdown: `ends_in` is the time left in the session, `idle_in` the time left
/// before it is closed for inactivity, and `ended` is set (`"idle"` or `"limit"`) on the last frame.
pub fn session_frame(ends_in_ms: i64, idle_in_ms: i64, ended: Option<&str>) -> Vec<u8> {
    let mut header = header_doc(1, 0, 0, None);
    let mut sandbox = doc! { "endsInMs": ends_in_ms, "idleInMs": idle_in_ms };
    if let Some(reason) = ended {
        sandbox.insert("ended", reason);
    }
    header.insert("sandbox", sandbox);
    let mut out = Vec::new();
    header
        .to_writer(&mut out)
        .expect("a BSON document encodes to a Vec");
    out
}

/// A server-to-client frame that closes the stream with an error message.
pub fn error_frame(client_port: i32, message: &str) -> Vec<u8> {
    let mut out = Vec::new();
    header_doc(-1, client_port, 0, Some(message))
        .to_writer(&mut out)
        .expect("a BSON document encodes to a Vec");
    out
}

/// Open streams one connection may have (a driver uses a handful).
pub const MAX_STREAMS: usize = 64;

/// Reassembly buffers, one per open stream.
pub struct Streams {
    buffers: HashMap<i32, Vec<u8>>,
    max_message: usize,
}

impl Streams {
    pub fn new(max_message: usize) -> Self {
        Self {
            buffers: HashMap::new(),
            max_message,
        }
    }

    /// Bytes waiting for the rest of their message, over all streams.
    #[cfg(test)]
    pub fn buffered(&self) -> usize {
        self.buffers.values().map(Vec::len).sum()
    }

    pub fn close(&mut self, port: i32) {
        self.buffers.remove(&port);
    }

    /// Add bytes to a stream and return every complete wire message now available. An impossible length closes the
    /// stream and returns an error.
    pub fn push(&mut self, port: i32, bytes: &[u8]) -> Result<Vec<Vec<u8>>, String> {
        if !self.buffers.contains_key(&port) && self.buffers.len() >= MAX_STREAMS {
            return Err(format!("more than {MAX_STREAMS} open streams"));
        }
        // half-sent messages across all streams are bounded too, so many streams cannot add up to a lot of memory
        let held: usize = self.buffers.values().map(Vec::len).sum();
        if held + bytes.len() > self.max_message.saturating_mul(2) {
            self.buffers.remove(&port);
            return Err("too much unfinished data buffered".into());
        }
        let buf = self.buffers.entry(port).or_default();
        buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        loop {
            if buf.len() < 4 {
                break;
            }
            let len = i32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
            if len < 16 || len as usize > self.max_message {
                self.buffers.remove(&port);
                return Err(format!("invalid message length {len}"));
            }
            if buf.len() < len as usize {
                break;
            }
            out.push(buf.drain(..len as usize).collect());
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client_frame(port: i32, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        doc! { "v": 1, "sa": "a", "sp": port, "da": "db.example.com", "dp": 27017, "sz": payload.len() as i32 }
            .to_writer(&mut out)
            .unwrap();
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn a_client_frame_splits_into_header_and_payload() {
        let frame = client_frame(7, b"hello");
        let (h, p) = parse_frame(&frame).unwrap();
        assert_eq!((h.v, h.port, p), (1, 7, &b"hello"[..]));
        // a header-only frame (no payload) is fine
        let frame = client_frame(7, b"");
        let (h, p) = parse_frame(&frame).unwrap();
        assert_eq!((h.port, p.len()), (7, 0));
    }

    #[test]
    fn a_reset_frame_is_recognised() {
        let mut out = Vec::new();
        doc! { "v": 1, "sa": "a", "sp": 0, "da": "x", "dp": 0, "sz": 0, "sandbox": { "reset": 1 } }
            .to_writer(&mut out)
            .unwrap();
        let (h, p) = parse_frame(&out).unwrap();
        assert!(h.reset && p.is_empty());
        let frame = client_frame(1, b"x");
        assert!(!parse_frame(&frame).unwrap().0.reset);
    }

    #[test]
    fn malformed_frames_are_none_not_panics() {
        assert!(parse_frame(&[]).is_none());
        assert!(parse_frame(&[1, 2, 3]).is_none());
        let good = client_frame(1, b"abc");
        for cut in 0..good.len() - 1 {
            // every truncation either fails or is a smaller valid frame; none may panic
            let _ = parse_frame(&good[..cut]);
        }
        assert!(
            parse_frame(&good[..good.len() - 1]).is_none(),
            "size no longer matches"
        );
        let mut bad = good.clone();
        bad[0..4].copy_from_slice(&i32::MAX.to_le_bytes());
        assert!(parse_frame(&bad).is_none());
        let mut no_port = Vec::new();
        doc! { "v": 1 }.to_writer(&mut no_port).unwrap();
        assert!(parse_frame(&no_port).is_none());
    }

    #[test]
    fn a_session_frame_carries_the_countdown_and_is_addressed_to_no_stream() {
        let f = session_frame(90_000, 30_000, None);
        let h = Document::from_reader(&f[..]).unwrap();
        assert_eq!(
            (h.get_i32("v"), h.get_i32("dp"), h.get_i32("sz")),
            (Ok(1), Ok(0), Ok(0))
        );
        let s = h.get_document("sandbox").unwrap();
        assert_eq!(
            (s.get_i64("endsInMs"), s.get_i64("idleInMs")),
            (Ok(90_000), Ok(30_000))
        );
        assert!(s.get_str("ended").is_err());
        let f = session_frame(0, 0, Some("idle"));
        let h = Document::from_reader(&f[..]).unwrap();
        assert_eq!(
            h.get_document("sandbox").unwrap().get_str("ended"),
            Ok("idle")
        );
        // our own parser accepts it (a header with no payload)
        assert!(parse_frame(&f).is_some());
    }

    #[test]
    fn server_frames_address_the_clients_port_in_dp() {
        let f = data_frame(9, b"xyz");
        let (_, rest) = f.split_at(i32::from_le_bytes(f[..4].try_into().unwrap()) as usize);
        assert_eq!(rest, b"xyz");
        let h = Document::from_reader(&f[..f.len() - 3]).unwrap();
        assert_eq!(
            (h.get_i32("dp"), h.get_i32("v"), h.get_i32("sz")),
            (Ok(9), Ok(1), Ok(3))
        );
        assert_eq!(h.get_str("da"), Ok("localhost"));
        let e = Document::from_reader(&error_frame(9, "nope")[..]).unwrap();
        assert_eq!((e.get_i32("v"), e.get_str("er")), (Ok(-1), Ok("nope")));
    }

    fn wire(len: usize) -> Vec<u8> {
        let mut m = vec![0u8; len];
        m[0..4].copy_from_slice(&(len as i32).to_le_bytes());
        m
    }

    #[test]
    fn messages_are_reassembled_across_and_within_frames() {
        let mut s = Streams::new(1 << 20);
        let a = wire(40);
        let b = wire(25);
        // one message split over three frames
        assert!(s.push(1, &a[..3]).unwrap().is_empty());
        assert!(s.push(1, &a[3..30]).unwrap().is_empty());
        assert_eq!(s.push(1, &a[30..]).unwrap(), vec![a.clone()]);
        // two messages in one frame, with a partial third
        let mut both = a.clone();
        both.extend(&b);
        both.extend(&wire(30)[..10]);
        assert_eq!(s.push(1, &both).unwrap(), vec![a, b]);
        assert_eq!(s.push(1, &wire(30)[10..]).unwrap().len(), 1);
    }

    #[test]
    fn streams_are_independent_and_bad_lengths_close_the_stream() {
        let mut s = Streams::new(100);
        let m = wire(30);
        assert!(s.push(1, &m[..10]).unwrap().is_empty());
        assert_eq!(s.push(2, &m).unwrap().len(), 1);
        assert_eq!(s.push(1, &m[10..]).unwrap().len(), 1);
        assert!(s.push(3, &101i32.to_le_bytes()).is_err());
        assert!(s.push(3, &(-5i32).to_le_bytes()).is_err());
        assert!(
            s.push(3, &4i32.to_le_bytes()).is_err(),
            "shorter than a wire header"
        );
        s.push(5, &m[..10]).unwrap();
        s.close(5);
        assert_eq!(
            s.push(5, &m).unwrap().len(),
            1,
            "closing forgets the partial message"
        );
    }
}
