// SPDX-License-Identifier: SSPL-1.0
//! Deterministic fuzz and property tests for everything a client controls: the wire parser, the tunnel framing and the
//! command filter. A client sends arbitrary bytes, so none of these may panic, overflow the stack or let a forbidden
//! thing through. Set `FUZZ_ITERATIONS` for a longer run (CI uses 20000).

use mongodb::bson::{
    doc, oid::ObjectId, spec::BinarySubtype, Binary, Bson, DateTime, Document,
    JavaScriptCodeWithScope, Regex, Timestamp,
};
use playground_core::{check_collection_name, Limits};

use crate::{
    filter::{Action, Filter, Plan, VISIBLE_DB},
    mux::{self, Streams, MAX_STREAMS},
    session::rewrite,
    wire::{decode, encode_msg, nesting_ok, MAX_BSON_DEPTH},
};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }
    fn next(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n.max(1)
    }
    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.next(items.len() as u64) as usize]
    }
}

fn iterations() -> u32 {
    std::env::var("FUZZ_ITERATIONS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1500)
}

/// Keys that must never survive the filter anywhere in a command (the runner's FORBIDDEN list plus the search stages).
const NEVER: &[&str] = &[
    "$where",
    "$function",
    "$accumulator",
    "$out",
    "$merge",
    "$currentOp",
    "$listSessions",
    "$listLocalSessions",
    "$listSampledQueries",
    "$listSearchIndexes",
    "$collStats",
    "$indexStats",
    "$planCacheStats",
    "$queryStats",
    "$changeStream",
    "$shardedDataDistribution",
    "$documents",
    "$search",
    "$searchMeta",
    "$vectorSearch",
];

const FIELD_KEYS: &[&str] = &[
    "a", "b", "name", "age", "$and", "$or", "$expr", "$gt", "$in", "$set", "$match", "$project",
    "x.y",
];

fn contains_key(b: &Bson, keys: &[&str]) -> bool {
    match b {
        Bson::Document(d) => d
            .iter()
            .any(|(k, v)| keys.contains(&k.as_str()) || contains_key(v, keys)),
        Bson::Array(a) => a.iter().any(|v| contains_key(v, keys)),
        _ => false,
    }
}

/// A random value, of every BSON type the walker knows, nested up to `depth`.
fn gen_value(r: &mut Rng, depth: u32) -> Bson {
    let kinds = if depth == 0 { 14 } else { 17 };
    match r.next(kinds) {
        0 => Bson::Double(r.next(1000) as f64 / 7.0),
        1 => Bson::String("s".repeat(r.next(40) as usize)),
        2 => Bson::Boolean(r.next(2) == 0),
        3 => Bson::Null,
        4 => Bson::Int32(r.next(1 << 20) as i32),
        5 => Bson::Int64(r.next(1 << 40) as i64),
        6 => Bson::DateTime(DateTime::from_millis(r.next(1 << 40) as i64)),
        7 => Bson::ObjectId(ObjectId::new()),
        8 => Bson::Binary(Binary {
            subtype: BinarySubtype::Generic,
            bytes: (0..r.next(20)).map(|_| r.next(256) as u8).collect(),
        }),
        9 => Bson::RegularExpression(Regex {
            pattern: "a+b".into(),
            options: "i".into(),
        }),
        10 => Bson::Timestamp(Timestamp {
            time: r.next(1 << 30) as u32,
            increment: r.next(100) as u32,
        }),
        11 => Bson::JavaScriptCode("1".repeat(r.next(10) as usize)),
        12 => Bson::MinKey,
        13 => Bson::MaxKey,
        14 => Bson::JavaScriptCodeWithScope(JavaScriptCodeWithScope {
            code: "x".into(),
            scope: gen_doc(r, depth - 1),
        }),
        15 => Bson::Array((0..r.next(4)).map(|_| gen_value(r, depth - 1)).collect()),
        _ => Bson::Document(gen_doc(r, depth - 1)),
    }
}

fn gen_doc(r: &mut Rng, depth: u32) -> Document {
    let mut d = Document::new();
    for i in 0..r.next(4) {
        let key = if r.next(5) == 0 {
            (*r.pick(NEVER)).to_string()
        } else {
            format!("{}{i}", r.pick(FIELD_KEYS))
        };
        d.insert(key, gen_value(r, depth));
    }
    d
}

fn bytes(d: &Document) -> Vec<u8> {
    let mut out = Vec::new();
    d.to_writer(&mut out).unwrap();
    out
}

#[test]
fn the_wire_decoder_never_panics_on_random_or_mutated_messages() {
    let mut r = Rng::new(0x9E37_79B9_7F4A_7C15);
    let valid = encode_msg(
        1,
        &doc! { "find": "p", "filter": { "a": { "$gt": 1 } }, "$db": VISIBLE_DB },
    );
    for _ in 0..iterations() {
        // random bytes, sometimes with a consistent header so the body parser is reached
        let len = r.next(400) as usize;
        let mut b: Vec<u8> = (0..len).map(|_| r.next(256) as u8).collect();
        let _ = decode(&b);
        let _ = nesting_ok(&b, MAX_BSON_DEPTH);
        if len >= 16 {
            b[0..4].copy_from_slice(&(len as i32).to_le_bytes());
            let op = *r.pick(&[2013i32, 2004, 1, 2012]);
            b[12..16].copy_from_slice(&op.to_le_bytes());
            let _ = decode(&b);
        }
        // a valid message with a few bytes flipped, cut or extended
        let mut m = valid.clone();
        for _ in 0..1 + r.next(4) {
            let at = r.next(m.len() as u64) as usize;
            m[at] = r.next(256) as u8;
        }
        match r.next(3) {
            0 => m.truncate(r.next(m.len() as u64) as usize),
            1 => m.extend((0..r.next(30)).map(|_| r.next(256) as u8)),
            _ => {}
        }
        let _ = decode(&m);
        if m.len() >= 4 {
            let n = m.len() as i32;
            m[0..4].copy_from_slice(&n.to_le_bytes()); // keep the length honest so the parser goes deeper
            let _ = decode(&m);
        }
    }
}

#[test]
fn every_valid_document_passes_the_nesting_guard_and_deep_ones_do_not() {
    let mut r = Rng::new(0xDEAD_BEEF_CAFE_F00D);
    for _ in 0..iterations() {
        let d = gen_doc(&mut r, 6);
        let b = bytes(&d);
        assert!(
            nesting_ok(&b, MAX_BSON_DEPTH),
            "refused a valid document: {d}"
        );
        assert_eq!(Document::from_reader(&b[..]).unwrap(), d);
        // truncating or padding it must be refused (never accepted as a different document)
        assert!(!nesting_ok(&b[..b.len() - 1], MAX_BSON_DEPTH));
        let mut padded = b.clone();
        padded.push(0);
        assert!(!nesting_ok(&padded, MAX_BSON_DEPTH));
    }
    // exactly at and just past the limit
    let nest = |levels: usize| {
        let mut d = Document::new();
        for _ in 0..levels {
            d = doc! { "a": d };
        }
        bytes(&d)
    };
    assert!(nesting_ok(&nest(MAX_BSON_DEPTH - 1), MAX_BSON_DEPTH));
    assert!(!nesting_ok(&nest(MAX_BSON_DEPTH + 1), MAX_BSON_DEPTH));
}

#[test]
fn a_deeply_nested_frame_header_is_refused_not_parsed() {
    // {v: 1, sp: 1, a: {a: {a: ...}}} nested far deeper than any real header
    let mut deep = Document::new();
    for _ in 0..90 {
        deep = doc! { "a": deep };
    }
    let mut header = doc! { "v": 1, "sp": 1, "sz": 0 };
    header.insert("x", deep);
    assert!(mux::parse_frame(&bytes(&header)).is_none());
}

#[test]
fn frames_and_streams_hold_up_against_random_input() {
    let mut r = Rng::new(0x1234_5678_9ABC_DEF1);
    for _ in 0..iterations() {
        let len = r.next(200) as usize;
        let b: Vec<u8> = (0..len).map(|_| r.next(256) as u8).collect();
        let _ = mux::parse_frame(&b);
    }
    // random chunks of valid length-prefixed messages on a few streams come out whole, in order, per stream
    for round in 0..(iterations() / 10).max(20) {
        let mut s = Streams::new(4096);
        let mut sent: Vec<Vec<Vec<u8>>> = vec![vec![], vec![], vec![]];
        let mut wire: Vec<(usize, Vec<u8>)> = vec![];
        for _ in 0..1 + r.next(6) {
            let stream = r.next(3) as usize;
            let len = 16 + r.next(300) as usize;
            let mut m: Vec<u8> = (0..len).map(|_| r.next(256) as u8).collect();
            m[0..4].copy_from_slice(&(len as i32).to_le_bytes());
            sent[stream].push(m.clone());
            wire.push((stream, m));
        }
        let mut got: Vec<Vec<Vec<u8>>> = vec![vec![], vec![], vec![]];
        // per stream, cut the concatenation into random pieces; interleave the pieces across streams
        let mut pieces: Vec<Vec<Vec<u8>>> = vec![vec![], vec![], vec![]];
        for (stream, expected) in sent.iter().enumerate() {
            let all: Vec<u8> = expected.concat();
            let mut at = 0;
            while at < all.len() {
                let n = (1 + r.next(90) as usize).min(all.len() - at);
                pieces[stream].push(all[at..at + n].to_vec());
                at += n;
            }
        }
        loop {
            let live: Vec<usize> = (0..3).filter(|i| !pieces[*i].is_empty()).collect();
            if live.is_empty() {
                break;
            }
            let i = *r.pick(&live);
            let piece = pieces[i].remove(0);
            got[i].extend(
                s.push(i as i32, &piece)
                    .unwrap_or_else(|e| panic!("round {round}: {e}")),
            );
            assert!(s.buffered() <= 4096 * 2, "buffering is bounded");
        }
        assert_eq!(got, sent, "round {round}");
    }
    // too many streams, and a message longer than the limit, are refused
    let mut s = Streams::new(1 << 20);
    for port in 0..MAX_STREAMS as i32 {
        s.push(port, &[1]).unwrap();
    }
    assert!(s.push(MAX_STREAMS as i32, &[1]).is_err());
    let mut s = Streams::new(1000);
    assert!(s.push(1, &2000i32.to_le_bytes()).is_err());
    // many streams each holding a big half-message cannot add up to more than twice the limit
    let mut s = Streams::new(1000);
    let mut refused = false;
    for port in 0..MAX_STREAMS as i32 {
        let mut m = vec![0u8; 900];
        m[0..4].copy_from_slice(&1000i32.to_le_bytes());
        refused |= s.push(port, &m).is_err();
        assert!(s.buffered() <= 2000);
    }
    assert!(refused);
}

fn allowed_names() -> Vec<&'static str> {
    vec![
        "find",
        "aggregate",
        "count",
        "distinct",
        "getMore",
        "killCursors",
        "insert",
        "update",
        "delete",
        "findAndModify",
        "createIndexes",
        "dropIndexes",
        "listCollections",
        "listIndexes",
        "create",
        "drop",
        "explain",
    ]
}

/// A random command: mostly well-shaped (so it gets past the shape checks), with random bodies.
fn gen_command(r: &mut Rng) -> Document {
    let names = allowed_names();
    let junk: &[&str] = &[
        "dropDatabase",
        "createUser",
        "serverStatus",
        "collStats",
        "saslStart",
        "shutdown",
        "eval",
        "renameCollection",
        "x",
        "createSearchIndexes",
        "buildInfo",
        "hello",
        "ping",
        "listDatabases",
    ];
    let name = if r.next(4) == 0 {
        *r.pick(junk)
    } else {
        *r.pick(&names)
    };
    let coll = if r.next(6) == 0 {
        (*r.pick(&["system.users", "a.b", "$cmd", "", "1x", "a b", "ok_1"])).to_string()
    } else {
        "people".into()
    };
    let mut c = Document::new();
    c.insert(name, Bson::String(coll));
    c.insert(
        "$db",
        if r.next(8) == 0 {
            *r.pick(&["admin", "local", "pgc_1_x"])
        } else {
            VISIBLE_DB
        },
    );
    match name {
        "find" | "count" | "distinct" | "delete" => {
            c.insert("filter", gen_doc(r, 4));
        }
        "aggregate" => {
            c.insert(
                "pipeline",
                Bson::Array(
                    (0..r.next(4))
                        .map(|_| Bson::Document(gen_doc(r, 4)))
                        .collect(),
                ),
            );
            c.insert("cursor", doc! {});
        }
        "insert" => {
            c.insert(
                "documents",
                Bson::Array(
                    (0..r.next(4))
                        .map(|_| Bson::Document(gen_doc(r, 3)))
                        .collect(),
                ),
            );
        }
        "update" => {
            c.insert(
                "updates",
                Bson::Array(vec![Bson::Document(
                    doc! { "q": gen_doc(r, 3), "u": gen_doc(r, 3), "upsert": r.next(2) == 0 },
                )]),
            );
        }
        "createIndexes" => {
            c.insert(
                "indexes",
                Bson::Array(vec![Bson::Document(
                    doc! { "key": gen_doc(r, 1), "name": "n" },
                )]),
            );
        }
        "explain" => {
            c.insert(
                "explain",
                doc! { "find": "people", "filter": gen_doc(r, 4) },
            );
        }
        _ => {}
    }
    for key in [
        "maxTimeMS",
        "lsid",
        "txnNumber",
        "writeConcern",
        "readConcern",
        "autocommit",
        "tailable",
    ] {
        if r.next(6) == 0 {
            c.insert(key, gen_value(r, 1));
        }
    }
    c
}

fn check_plan(original: &Document, plan: &Plan, limits: &Limits) {
    let cmd = &plan.command;
    let first = cmd.keys().next().unwrap().as_str();
    assert!(allowed_names().contains(&first), "ran {first}");
    assert!(
        !contains_key(&Bson::Document(cmd.clone()), NEVER),
        "forbidden key survived in {cmd}"
    );
    for stripped in [
        "$db",
        "lsid",
        "$clusterTime",
        "txnNumber",
        "stmtId",
        "stmtIds",
        "writeConcern",
        "readConcern",
        "autocommit",
    ] {
        assert!(
            !cmd.contains_key(stripped),
            "{stripped} was forwarded: {cmd}"
        );
    }
    if let Some(c) = &plan.collection {
        assert!(check_collection_name(c).is_ok(), "bad collection {c}");
    }
    assert_eq!(
        original.get_str("$db").unwrap_or(VISIBLE_DB),
        VISIBLE_DB,
        "another database was reachable: {original}"
    );
    let timed = [
        "find",
        "aggregate",
        "count",
        "distinct",
        "findAndModify",
        "listIndexes",
        "listCollections",
        "createIndexes",
    ];
    if timed.contains(&first) {
        let ms = cmd
            .get_i64("maxTimeMS")
            .expect("a time limit is always set");
        assert!(ms > 0 && ms <= limits.max_time_ms as i64, "maxTimeMS {ms}");
    }
}

#[test]
fn whatever_the_filter_lets_through_is_safe() {
    let limits = Limits::default();
    let f = Filter::new(limits.clone());
    let mut r = Rng::new(0xFEED_FACE_0BAD_F00D);
    let mut ran = 0;
    for _ in 0..iterations() * 4 {
        let c = gen_command(&mut r);
        match f.plan(c.clone()) {
            Ok(Action::Run(plan)) => {
                ran += 1;
                check_plan(&c, &plan, &limits);
            }
            Ok(Action::Local(_)) | Err(_) => {}
        }
    }
    assert!(
        ran > 50,
        "the generator should produce plenty of allowed commands (got {ran})"
    );
}

#[test]
fn a_forbidden_key_hidden_in_an_allowed_command_is_always_refused() {
    let f = Filter::new(Limits::default());
    let mut r = Rng::new(0x0123_4567_89AB_CDEF);
    for _ in 0..iterations() {
        let bad = *r.pick(NEVER);
        let mut value = Bson::Document(doc! { bad: r.next(100) as i32 });
        for _ in 0..r.next(8) {
            value = match r.next(4) {
                0 => Bson::Document(doc! { "a": value, "b": 1 }),
                1 => Bson::Array(vec![Bson::Int32(1), value]),
                2 => Bson::Document(doc! { "$expr": { "$and": [ { "$eq": ["$x", 1] }, value ] } }),
                _ => Bson::Document(
                    doc! { "$lookup": { "from": "p", "pipeline": [ { "$match": { "z": value } } ], "as": "o" } },
                ),
            };
        }
        let cmd = match r.next(5) {
            0 => doc! { "find": "people", "filter": value, "$db": VISIBLE_DB },
            1 => {
                doc! { "aggregate": "people", "pipeline": [ { "$match": { "k": value } } ], "cursor": {}, "$db": VISIBLE_DB }
            }
            2 => {
                doc! { "update": "people", "updates": [ { "q": {}, "u": [ { "$set": { "k": value } } ] } ], "$db": VISIBLE_DB }
            }
            3 => {
                doc! { "delete": "people", "deletes": [ { "q": { "k": value }, "limit": 0 } ], "$db": VISIBLE_DB }
            }
            _ => {
                doc! { "explain": { "find": "people", "filter": { "k": value } }, "$db": VISIBLE_DB }
            }
        };
        assert!(f.plan(cmd.clone()).is_err(), "{bad} got through in {cmd}");
    }
}

#[test]
fn the_real_database_name_never_reaches_a_client() {
    let real = "pgc_6b05c801_0123456789ab";
    let mut r = Rng::new(0xABCD_EF01_2345_6789);
    for _ in 0..iterations() {
        fn plant(b: Bson, r: &mut Rng, real: &str) -> Bson {
            match b {
                Bson::String(s) if r.next(3) == 0 => Bson::String(format!("{s}{real}.coll{s}")),
                Bson::Document(d) => Bson::Document(
                    d.into_iter()
                        .map(|(k, v)| {
                            let k = if r.next(4) == 0 {
                                format!("{real}.{k}")
                            } else {
                                k
                            };
                            (k, plant(v, r, real))
                        })
                        .collect(),
                ),
                Bson::Array(a) => Bson::Array(a.into_iter().map(|v| plant(v, r, real)).collect()),
                other => other,
            }
        }
        let mut d = gen_doc(&mut r, 4);
        d.insert("ns", format!("{real}.people"));
        d.insert(format!("{real}.x"), "y");
        let planted = plant(Bson::Document(d), &mut r, real);
        let out = rewrite(planted, real);
        assert!(!out.to_string().contains(real), "{out}");
    }
}
