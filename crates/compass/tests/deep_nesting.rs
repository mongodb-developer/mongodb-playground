// SPDX-License-Identifier: SSPL-1.0
//! A client controls the bytes it sends, so a message nested hundreds of thousands of levels deep must be refused, not
//! parsed recursively until the stack overflows (which would abort the whole server).

use playground_compass::decode;

/// An OP_MSG whose body is `{a: {a: {a: ... {}}}}` nested `depth` levels deep.
fn nested_msg(depth: usize) -> Vec<u8> {
    // each level: type 0x03, "a\0", then the nested document; the innermost document is empty (5 bytes)
    let mut doc: Vec<u8> = vec![5, 0, 0, 0, 0];
    for _ in 0..depth {
        let mut outer = Vec::with_capacity(doc.len() + 9);
        outer.extend_from_slice(&((doc.len() + 4 + 3 + 1) as i32).to_le_bytes()); // length, 0x03, "a\0", doc, terminator
        outer.push(0x03);
        outer.extend_from_slice(b"a\0");
        outer.extend_from_slice(&doc);
        outer.push(0);
        doc = outer;
    }
    let total = 16 + 4 + 1 + doc.len();
    let mut msg = Vec::with_capacity(total);
    msg.extend_from_slice(&(total as i32).to_le_bytes());
    msg.extend_from_slice(&1i32.to_le_bytes());
    msg.extend_from_slice(&0i32.to_le_bytes());
    msg.extend_from_slice(&2013i32.to_le_bytes());
    msg.extend_from_slice(&0u32.to_le_bytes());
    msg.push(0);
    msg.extend_from_slice(&doc);
    msg
}

#[test]
fn deeply_nested_documents_are_refused_without_blowing_the_stack() {
    for depth in [50, 150, 2_000, 100_000] {
        let msg = nested_msg(depth);
        let r = decode(&msg);
        if depth > 100 {
            assert!(r.is_err(), "depth {depth} was accepted");
        }
    }
}
