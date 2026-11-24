// SPDX-License-Identifier: SSPL-1.0
//! The slice of the MongoDB wire protocol the proxy speaks: OP_MSG (what every current driver uses) and, for the very
//! first `isMaster` handshake some drivers still send, OP_QUERY with an OP_REPLY answer. Each WebSocket binary
//! message carries exactly one complete wire message, so there is no stream framing to do.

use mongodb::bson::{Array, Bson, Document};

const OP_REPLY: i32 = 1;
const OP_QUERY: i32 = 2004;
const OP_MSG: i32 = 2013;
const HEADER: usize = 16;

#[derive(Debug, PartialEq)]
pub enum Request {
    /// An OP_MSG command (kind-1 document sequences are folded into arrays on the command).
    Msg { request_id: i32, command: Document },
    /// A legacy OP_QUERY command, for the initial handshake only.
    Query {
        request_id: i32,
        db: String,
        command: Document,
    },
}

impl Request {
    pub fn request_id(&self) -> i32 {
        match self {
            Request::Msg { request_id, .. } | Request::Query { request_id, .. } => *request_id,
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct WireError(pub String);

fn err<T>(m: impl Into<String>) -> Result<T, WireError> {
    Err(WireError(m.into()))
}

fn i32_at(b: &[u8], at: usize) -> Result<i32, WireError> {
    b.get(at..at + 4)
        .map(|s| i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| WireError("message is too short".into()))
}

fn cstring(b: &[u8], at: usize) -> Result<(String, usize), WireError> {
    let rest = b
        .get(at..)
        .ok_or_else(|| WireError("message is too short".into()))?;
    let end = rest
        .iter()
        .position(|c| *c == 0)
        .ok_or_else(|| WireError("unterminated string".into()))?;
    let s = std::str::from_utf8(&rest[..end]).map_err(|_| WireError("invalid UTF-8".into()))?;
    Ok((s.to_string(), at + end + 1))
}

/// Deepest nesting of documents and arrays a message may have (MongoDB's own limit is 100 levels).
pub(crate) const MAX_BSON_DEPTH: usize = 100;

/// Walks a BSON document's structure **without recursion** and says whether it is well formed and nested no deeper than
/// `max_depth`. The BSON parser recurses once per level, so a client that sends hundreds of thousands of levels would
/// overflow the stack and abort the whole server; this check runs first, on the raw bytes, in constant stack.
pub(crate) fn nesting_ok(doc: &[u8], max_depth: usize) -> bool {
    fn i32_at(b: &[u8], at: usize) -> Option<i32> {
        b.get(at..at.checked_add(4)?)
            .map(|s| i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    // open the document at `pos`: its end offset (exclusive) must fit inside the enclosing document
    fn open(doc: &[u8], pos: usize, stack: &mut Vec<usize>) -> Option<usize> {
        let len = i32_at(doc, pos)?;
        if len < 5 {
            return None;
        }
        let end = pos.checked_add(len as usize)?;
        if end > doc.len() || stack.last().is_some_and(|parent| end > *parent) {
            return None;
        }
        stack.push(end);
        Some(pos + 4)
    }
    let mut stack: Vec<usize> = Vec::new();
    let Some(mut pos) = open(doc, 0, &mut stack) else {
        return false;
    };
    while let Some(&end) = stack.last() {
        if pos >= end {
            return false; // ran off the end without a terminator
        }
        let kind = doc[pos];
        if kind == 0 {
            if pos + 1 != end {
                return false;
            }
            stack.pop();
            pos = end;
            continue;
        }
        pos += 1;
        // the element name
        let Some(name_len) = doc[pos..end].iter().position(|b| *b == 0) else {
            return false;
        };
        pos += name_len + 1;
        let skip = match kind {
            0x01 | 0x09 | 0x11 | 0x12 => 8,
            0x10 => 4,
            0x13 => 16,
            0x07 => 12,
            0x08 => 1,
            0x06 | 0x0A | 0x7F | 0xFF => 0,
            0x02 | 0x0D | 0x0E => match i32_at(doc, pos) {
                Some(n) if n >= 1 => 4 + n as usize,
                _ => return false,
            },
            0x05 => match i32_at(doc, pos) {
                Some(n) if n >= 0 => 5 + n as usize,
                _ => return false,
            },
            0x0B => {
                // two C strings: pattern and options
                let mut p = pos;
                for _ in 0..2 {
                    match doc[p..end].iter().position(|b| *b == 0) {
                        Some(n) => p += n + 1,
                        None => return false,
                    }
                }
                p - pos
            }
            0x0C => match i32_at(doc, pos) {
                Some(n) if n >= 1 => 4 + n as usize + 12,
                _ => return false,
            },
            0x03 | 0x04 => {
                if stack.len() >= max_depth {
                    return false;
                }
                match open(doc, pos, &mut stack) {
                    Some(next) => {
                        pos = next;
                        continue;
                    }
                    None => return false,
                }
            }
            0x0F => {
                // code with scope: total length, code string, then the scope document
                let Some(code_len) = i32_at(doc, pos + 4).filter(|n| *n >= 1) else {
                    return false;
                };
                if stack.len() >= max_depth {
                    return false;
                }
                match open(doc, pos + 8 + code_len as usize, &mut stack) {
                    Some(next) => {
                        pos = next;
                        continue;
                    }
                    None => return false,
                }
            }
            _ => return false, // a type this proxy has no use for: refuse it
        };
        match pos.checked_add(skip) {
            Some(next) if next <= end => pos = next,
            _ => return false,
        }
    }
    pos == doc.len()
}

/// One BSON document at `at`; returns it and the offset just after it.
fn document(b: &[u8], at: usize) -> Result<(Document, usize), WireError> {
    let len = i32_at(b, at)?;
    if len < 5 {
        return err("invalid BSON document length");
    }
    let end = at
        .checked_add(len as usize)
        .filter(|e| *e <= b.len())
        .ok_or_else(|| WireError("BSON document runs past the end of the message".into()))?;
    if !nesting_ok(&b[at..end], MAX_BSON_DEPTH) {
        return err(format!(
            "malformed BSON, or nested deeper than {MAX_BSON_DEPTH} levels"
        ));
    }
    let d =
        Document::from_reader(&b[at..end]).map_err(|e| WireError(format!("invalid BSON: {e}")))?;
    Ok((d, end))
}

pub fn decode(buf: &[u8]) -> Result<Request, WireError> {
    if buf.len() < HEADER {
        return err("message is shorter than a wire header");
    }
    if i32_at(buf, 0)? as usize != buf.len() {
        return err("the message length does not match the header");
    }
    let request_id = i32_at(buf, 4)?;
    match i32_at(buf, 12)? {
        OP_MSG => decode_msg(buf, request_id),
        OP_QUERY => decode_query(buf, request_id),
        other => err(format!("opcode {other} is not supported (use OP_MSG)")),
    }
}

fn decode_msg(buf: &[u8], request_id: i32) -> Result<Request, WireError> {
    let flags = i32_at(buf, HEADER)? as u32;
    if flags & 0b10 != 0 {
        return err("moreToCome (fire and forget) is not supported");
    }
    if flags & 0xFFFC != 0 {
        return err("unsupported OP_MSG flag bits");
    }
    let end = buf.len() - if flags & 1 != 0 { 4 } else { 0 }; // optional CRC-32C, not verified
    let mut at = HEADER + 4;
    let mut command: Option<Document> = None;
    let mut sequences: Vec<(String, Array)> = Vec::new();
    while at < end {
        let kind = buf[at];
        at += 1;
        match kind {
            0 => {
                let (d, next) = document(&buf[..end], at)?;
                if command.replace(d).is_some() {
                    return err("an OP_MSG has exactly one body section");
                }
                at = next;
            }
            1 => {
                let size = i32_at(buf, at)?;
                let section_end = at
                    .checked_add(size.max(0) as usize)
                    .filter(|e| *e <= end && size >= 5)
                    .ok_or_else(|| WireError("invalid document sequence size".into()))?;
                let (id, mut p) = cstring(&buf[..section_end], at + 4)?;
                let mut docs = Array::new();
                while p < section_end {
                    let (d, next) = document(&buf[..section_end], p)?;
                    docs.push(Bson::Document(d));
                    p = next;
                }
                sequences.push((id, docs));
                at = section_end;
            }
            k => return err(format!("unknown OP_MSG section kind {k}")),
        }
    }
    let mut command = command.ok_or_else(|| WireError("an OP_MSG needs a body section".into()))?;
    for (id, docs) in sequences {
        command.insert(id, Bson::Array(docs));
    }
    Ok(Request::Msg {
        request_id,
        command,
    })
}

fn decode_query(buf: &[u8], request_id: i32) -> Result<Request, WireError> {
    let (full, at) = cstring(buf, HEADER + 4)?;
    let at = at + 8; // numberToSkip, numberToReturn
    let (command, _) = document(buf, at)?;
    let db = full
        .strip_suffix(".$cmd")
        .ok_or_else(|| WireError("only commands (db.$cmd) are supported".into()))?;
    Ok(Request::Query {
        request_id,
        db: db.to_string(),
        command,
    })
}

fn finish(mut out: Vec<u8>) -> Vec<u8> {
    let len = out.len() as i32;
    out[0..4].copy_from_slice(&len.to_le_bytes());
    out
}

fn header(response_to: i32, opcode: i32) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(&0i32.to_le_bytes()); // length, patched by finish()
    out.extend_from_slice(&0i32.to_le_bytes()); // requestID of the reply
    out.extend_from_slice(&response_to.to_le_bytes());
    out.extend_from_slice(&opcode.to_le_bytes());
    out
}

/// An OP_MSG reply carrying `doc` as its body section.
pub fn encode_msg(response_to: i32, doc: &Document) -> Vec<u8> {
    let mut out = header(response_to, OP_MSG);
    out.extend_from_slice(&0u32.to_le_bytes()); // flags
    out.push(0); // kind 0
    doc.to_writer(&mut out)
        .expect("a BSON document encodes to a Vec");
    finish(out)
}

/// An OP_REPLY (the answer to an OP_QUERY) carrying `doc`.
pub fn encode_reply(response_to: i32, doc: &Document) -> Vec<u8> {
    let mut out = header(response_to, OP_REPLY);
    out.extend_from_slice(&8i32.to_le_bytes()); // AwaitCapable
    out.extend_from_slice(&0i64.to_le_bytes()); // cursorID
    out.extend_from_slice(&0i32.to_le_bytes()); // startingFrom
    out.extend_from_slice(&1i32.to_le_bytes()); // numberReturned
    doc.to_writer(&mut out)
        .expect("a BSON document encodes to a Vec");
    finish(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mongodb::bson::doc;

    fn msg(request_id: i32, sections: &[(u8, Vec<u8>)], flags: u32) -> Vec<u8> {
        let mut out = header(0, OP_MSG);
        out[4..8].copy_from_slice(&request_id.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        for (kind, body) in sections {
            out.push(*kind);
            out.extend_from_slice(body);
        }
        finish(out)
    }

    fn bson(d: &Document) -> Vec<u8> {
        let mut v = Vec::new();
        d.to_writer(&mut v).unwrap();
        v
    }

    #[test]
    fn a_reply_decodes_as_a_request_body() {
        let d = doc! { "ping": 1, "$db": "playground" };
        let wire = encode_msg(7, &d);
        assert_eq!(i32::from_le_bytes(wire[8..12].try_into().unwrap()), 7);
        match decode(&wire).unwrap() {
            Request::Msg { command, .. } => assert_eq!(command, d),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn document_sequences_become_arrays_on_the_command() {
        let body = bson(&doc! { "insert": "people", "$db": "playground" });
        let mut seq = Vec::new();
        seq.extend_from_slice(b"documents\0");
        seq.extend(bson(&doc! { "a": 1 }));
        seq.extend(bson(&doc! { "a": 2 }));
        let mut section = ((seq.len() + 4) as i32).to_le_bytes().to_vec();
        section.extend(seq);
        let wire = msg(3, &[(0, body), (1, section)], 0);
        let Request::Msg {
            request_id,
            command,
        } = decode(&wire).unwrap()
        else {
            panic!("not a msg")
        };
        assert_eq!(request_id, 3);
        assert_eq!(command.get_array("documents").unwrap().len(), 2);
    }

    #[test]
    fn a_checksum_is_skipped_and_more_to_come_is_refused() {
        let body = bson(&doc! { "ping": 1 });
        let mut with_crc = msg(1, &[(0, body.clone())], 1);
        with_crc.extend_from_slice(&[0, 0, 0, 0]);
        let len = with_crc.len() as i32;
        with_crc[0..4].copy_from_slice(&len.to_le_bytes());
        assert!(decode(&with_crc).is_ok());
        assert!(decode(&msg(1, &[(0, body)], 2)).is_err());
    }

    #[test]
    fn malformed_input_is_an_error_not_a_panic() {
        assert!(decode(&[]).is_err());
        assert!(decode(&[0; 15]).is_err());
        let good = encode_msg(1, &doc! { "ping": 1 });
        for cut in 0..good.len() {
            assert!(decode(&good[..cut]).is_err(), "cut at {cut}");
        }
        let mut lie = good.clone();
        lie[0] = lie[0].wrapping_add(1);
        assert!(decode(&lie).is_err());
        let mut bad_len = good.clone();
        bad_len[21..25].copy_from_slice(&i32::MAX.to_le_bytes());
        assert!(decode(&bad_len).is_err());
        let mut opcode = good;
        opcode[12..16].copy_from_slice(&2012i32.to_le_bytes()); // OP_COMPRESSED
        assert!(decode(&opcode).is_err());
    }

    #[test]
    fn a_legacy_handshake_query_decodes_and_replies_with_op_reply() {
        let mut out = header(0, OP_QUERY);
        out[4..8].copy_from_slice(&9i32.to_le_bytes());
        out.extend_from_slice(&0i32.to_le_bytes());
        out.extend_from_slice(b"admin.$cmd\0");
        out.extend_from_slice(&0i32.to_le_bytes());
        out.extend_from_slice(&(-1i32).to_le_bytes());
        out.extend(bson(&doc! { "isMaster": 1 }));
        let wire = finish(out);
        let Request::Query {
            db,
            command,
            request_id,
        } = decode(&wire).unwrap()
        else {
            panic!("not a query")
        };
        assert_eq!((db.as_str(), request_id), ("admin", 9));
        assert!(command.contains_key("isMaster"));
        let reply = encode_reply(9, &doc! { "ok": 1.0 });
        assert_eq!(
            i32::from_le_bytes(reply[12..16].try_into().unwrap()),
            OP_REPLY
        );
        assert_eq!(
            i32::from_le_bytes(reply[0..4].try_into().unwrap()) as usize,
            reply.len()
        );
    }
}
