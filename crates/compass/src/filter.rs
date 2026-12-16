// SPDX-License-Identifier: SSPL-1.0
//! Decides what a Compass client may do. Everything here is pure (no database), so every rule is unit tested.
//!
//! Default deny: only the commands in `ALLOWED` run, only against the session's own database (which clients see as
//! `playground`), after the same BSON walk the playground's runner applies to every query (forbidden operators such as
//! `$where`, `$function`, `$out`, `$merge` and the admin stages, cross-database `$lookup`, regex abuse, nesting depth).
//! The limits that need the database (collection and document counts) are described in the `Plan` and applied by
//! `session.rs`.

use mongodb::bson::{doc, Bson, DateTime, Document};
use playground_core::{check_bson, check_collection_name, Limits, PlaygroundError};

/// The only database name a client can use. The real one (`pg_<time>_<random>`) never leaves the server.
pub const VISIBLE_DB: &str = "playground";

/// What `buildInfo` says the server is.
const FAKE_SERVER_VERSION: &str = "8.0.0";

/// No reply may be bigger than the `maxMessageSizeBytes` advertised in the handshake.
pub const MAX_REPLY_BYTES: usize = 48_000_000;

const ALLOWED: &[&str] = &[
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
];

/// Commands inside `explain` that Compass uses.
const EXPLAINABLE: &[&str] = &[
    "find",
    "aggregate",
    "count",
    "distinct",
    "update",
    "delete",
    "findAndModify",
];

/// Commands that accept `maxTimeMS`; it is clamped to the playground's per-statement limit.
const TIMED: &[&str] = &[
    "find",
    "aggregate",
    "count",
    "distinct",
    "findAndModify",
    "listIndexes",
    "listCollections",
    "createIndexes",
];

/// Fields a driver adds that only make sense on a real deployment; dropped before the command is forwarded.
const STRIPPED: &[&str] = &[
    "lsid",
    "$clusterTime",
    "$readPreference",
    "$db",
    "$audit",
    "$configTime",
    "$topologyTime",
    "apiVersion",
    "apiStrict",
    "apiDeprecationErrors",
    "writeConcern",
    "readConcern",
    // Retryable writes: drivers add these once the handshake advertises sessions. Without them every write still runs
    // once; only the server-side de-duplication of a retried write is lost, which nothing here needs.
    "txnNumber",
    "stmtId",
    "stmtIds",
];

/// Multi-document transactions are refused.
const TRANSACTION_KEYS: &[&str] = &["autocommit", "startTransaction"];

/// Same list the runner uses for user-declared indexes (`validate.rs`), plus `key`.
const INDEX_FIELDS: &[&str] = &[
    "key",
    "name",
    "unique",
    "sparse",
    "expireAfterSeconds",
    "partialFilterExpression",
    "collation",
    "weights",
    "wildcardProjection",
    "default_language",
    "language_override",
    "textIndexVersion",
    "2dsphereIndexVersion",
];

const CREATE_FIELDS: &[&str] = &[
    "create",
    "validator",
    "validationLevel",
    "validationAction",
    "collation",
];

/// Atlas Search and Vector Search: the playground supports them directly (POST /api/v1/run and the home page), but not
/// through Compass, so they are refused with a pointer to where they do work.
const SEARCH_COMMANDS: &[&str] = &[
    "createSearchIndexes",
    "updateSearchIndex",
    "dropSearchIndex",
    "listSearchIndexes",
];
const SEARCH_STAGES: &[&str] = &[
    "$search",
    "$searchMeta",
    "$vectorSearch",
    "$listSearchIndexes",
];

const FIND_REFUSED: &[&str] = &["tailable", "awaitData", "oplogReplay", "noCursorTimeout"];

/// Commands a driver sends on its own, all the time, to see whether the server is alive. They do not keep a session open
/// and are not counted as use.
pub const KEEPALIVE: &[&str] = &[
    "hello",
    "isMaster",
    "ismaster",
    "ping",
    "endSessions",
    "connectionStatus",
];

#[derive(Debug, PartialEq)]
pub struct Rejection {
    /// What kind of refusal this is, for the usage counts: `search`, `limit`, `forbidden`, `unsupported`, `database`,
    /// `invalid` or `unavailable`. Never anything the user typed.
    pub category: &'static str,
    pub code: i32,
    pub code_name: &'static str,
    pub message: String,
    pub hint: String,
}

impl Rejection {
    fn new(
        code: i32,
        code_name: &'static str,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            category: "unsupported",
            code,
            code_name,
            message: message.into(),
            hint: hint.into(),
        }
    }
    pub fn bad(message: impl Into<String>) -> Self {
        Self {
            category: "invalid",
            ..Self::new(
                2,
                "BadValue",
                message,
                "Check the command against the playground limits at GET /api/v1/limits.",
            )
        }
    }
    pub fn limit(message: impl Into<String>) -> Self {
        Self {
            category: "limit",
            ..Self::new(
                8000,
                "PlaygroundLimit",
                message,
                "Limits are at GET /api/v1/limits. Remove data or indexes, or start a new session.",
            )
        }
    }
    /// Atlas Search and Vector Search are a playground feature, not a Compass one.
    pub fn search_unavailable() -> Self {
        Self {
            category: "search",
            ..Self::new(
            13,
            "Unauthorized",
            "Atlas Search and Vector Search are not available in MongoDB Compass Online.",
            "Try them in the MongoDB Playground directly (the home page, /): it supports Atlas Search and Vector Search indexes and queries.",
        )
        }
    }
    /// Like `denied`, with a more specific category for the usage counts.
    fn denied_in(category: &'static str, message: impl Into<String>) -> Self {
        Self {
            category,
            ..Self::denied(message)
        }
    }
    fn denied(message: impl Into<String>) -> Self {
        Self::new(
            13,
            "Unauthorized",
            message,
            "MongoDB Compass Online allows CRUD, aggregation, indexes and explain on one sandbox database. For anything else use POST /api/v1/run.",
        )
    }
    pub fn unavailable() -> Self {
        Self {
            category: "unavailable",
            ..Self::new(
                6,
                "HostUnreachable",
                "the database is temporarily unavailable",
                "Retry in a few seconds.",
            )
        }
    }
    /// The error reply a driver understands.
    pub fn to_reply(&self) -> Document {
        doc! { "ok": 0.0, "errmsg": self.message.clone(), "code": self.code, "codeName": self.code_name, "hint": self.hint.clone() }
    }
}

fn from_core(e: PlaygroundError) -> Rejection {
    match e {
        PlaygroundError::Forbidden(m) => Rejection::denied_in("forbidden", m),
        other => Rejection::bad(other.to_string()),
    }
}

/// A command cleared to run, plus what `session.rs` must check against the database first.
#[derive(Debug, PartialEq)]
pub struct Plan {
    pub command: Document,
    pub collection: Option<String>,
    /// Documents an `insert` adds.
    pub adds_docs: usize,
    /// An update or findAndModify that may insert a document.
    pub upsert: bool,
    /// Indexes a `createIndexes` adds.
    pub new_indexes: usize,
    /// The command may create its collection.
    pub may_create: bool,
}

impl Plan {
    fn new(command: Document) -> Self {
        Self {
            command,
            collection: None,
            adds_docs: 0,
            upsert: false,
            new_indexes: 0,
            may_create: false,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Action {
    /// Answered by the proxy itself (the handshake and a few discovery commands).
    Local(Document),
    Run(Plan),
}

pub struct Filter {
    pub limits: Limits,
}

impl Filter {
    pub fn new(limits: Limits) -> Self {
        Self { limits }
    }

    pub fn plan(&self, mut cmd: Document) -> Result<Action, Rejection> {
        let name = cmd
            .keys()
            .next()
            .cloned()
            .ok_or_else(|| Rejection::bad("empty command"))?;
        if let Some(reply) = local_reply(&name) {
            return Ok(Action::Local(reply));
        }
        if let Some(k) = TRANSACTION_KEYS.iter().find(|k| cmd.contains_key(**k)) {
            return Err(Rejection::bad(format!(
                "`{k}`: transactions are not available in MongoDB Compass Online"
            )));
        }
        let db = cmd.get_str("$db").unwrap_or(VISIBLE_DB).to_string();
        if SEARCH_COMMANDS.contains(&name.as_str()) {
            return Err(Rejection::search_unavailable());
        }
        if !ALLOWED.contains(&name.as_str()) {
            return Err(Rejection::denied(format!(
                "`{name}` is not available in MongoDB Compass Online"
            )));
        }
        if db != VISIBLE_DB {
            return Err(Rejection::denied_in(
                "database",
                format!(
                    "database `{db}` is not available; MongoDB Compass Online has one database, `{VISIBLE_DB}`"
                ),
            ));
        }
        for k in STRIPPED {
            cmd.remove(k);
        }
        if uses_search_stage(&Bson::Document(cmd.clone())) {
            return Err(Rejection::search_unavailable());
        }
        check_bson(&Bson::Document(cmd.clone()), &self.limits).map_err(from_core)?;
        let mut plan = Plan::new(cmd);
        self.shape(&name, &mut plan)?;
        Ok(Action::Run(plan))
    }

    /// Per-command rules. Edits `plan.command` in place (for example the `maxTimeMS` clamp).
    fn shape(&self, name: &str, plan: &mut Plan) -> Result<(), Rejection> {
        match name {
            "find" => {
                plan.collection = Some(coll_arg(&plan.command, name)?);
                if let Some(k) = FIND_REFUSED.iter().find(|k| plan.command.contains_key(**k)) {
                    return Err(Rejection::bad(format!(
                        "`{k}` is not available in MongoDB Compass Online"
                    )));
                }
            }
            "aggregate" => {
                plan.collection = Some(coll_arg(&plan.command, name)?);
                if plan.command.get_array("pipeline").is_err() {
                    return Err(Rejection::bad("aggregate needs a `pipeline` array"));
                }
            }
            "count" | "distinct" | "delete" | "dropIndexes" | "listIndexes" | "drop" => {
                plan.collection = Some(coll_arg(&plan.command, name)?);
            }
            "insert" => {
                plan.collection = Some(coll_arg(&plan.command, name)?);
                plan.adds_docs = plan
                    .command
                    .get_array("documents")
                    .map_err(|_| Rejection::bad("insert needs a `documents` array"))?
                    .len();
                plan.may_create = true;
            }
            "update" => {
                plan.collection = Some(coll_arg(&plan.command, name)?);
                let updates = plan
                    .command
                    .get_array("updates")
                    .map_err(|_| Rejection::bad("update needs an `updates` array"))?;
                plan.upsert = updates
                    .iter()
                    .any(|u| u.as_document().and_then(|u| u.get_bool("upsert").ok()) == Some(true));
                plan.may_create = plan.upsert;
            }
            "findAndModify" => {
                plan.collection = Some(coll_arg(&plan.command, name)?);
                plan.upsert = plan.command.get_bool("upsert").unwrap_or(false);
                plan.may_create = plan.upsert;
            }
            "createIndexes" => {
                plan.collection = Some(coll_arg(&plan.command, name)?);
                let indexes = plan
                    .command
                    .get_array("indexes")
                    .map_err(|_| Rejection::bad("createIndexes needs an `indexes` array"))?;
                for spec in indexes {
                    self.check_index(spec)?;
                }
                plan.new_indexes = indexes.len();
                plan.may_create = true;
            }
            "create" => {
                plan.collection = Some(coll_arg(&plan.command, name)?);
                if let Some(k) = plan
                    .command
                    .keys()
                    .find(|k| !CREATE_FIELDS.contains(&k.as_str()))
                {
                    return Err(Rejection::bad(format!(
                        "`{k}` is not allowed when creating a collection (views, capped and time series collections are not available)"
                    )));
                }
                plan.may_create = true;
            }
            "listCollections" => {}
            "getMore" => {
                if let Ok(c) = plan.command.get_str("collection") {
                    check_collection_name(c).map_err(from_core)?;
                }
            }
            "killCursors" => {
                coll_arg(&plan.command, name)?;
            }
            "explain" => {
                let inner = plan
                    .command
                    .get_document("explain")
                    .map_err(|_| Rejection::bad("explain needs a command document"))?
                    .clone();
                let inner_name = inner.keys().next().cloned().unwrap_or_default();
                if !EXPLAINABLE.contains(&inner_name.as_str()) {
                    return Err(Rejection::denied(format!(
                        "`{inner_name}` cannot be explained here"
                    )));
                }
                let mut scratch = Plan::new(inner);
                self.shape(&inner_name, &mut scratch)?;
                plan.collection = scratch.collection;
                plan.command.insert("explain", scratch.command);
                // Nothing is written by an explain, so no count limits apply to it.
                return Ok(());
            }
            other => {
                return Err(Rejection::denied(format!(
                    "`{other}` is not available in MongoDB Compass Online"
                )))
            }
        }
        if TIMED.contains(&name) {
            self.clamp_time(&mut plan.command);
        }
        Ok(())
    }

    fn check_index(&self, spec: &Bson) -> Result<(), Rejection> {
        let spec = spec
            .as_document()
            .ok_or_else(|| Rejection::bad("each index must be a document"))?;
        let keys = spec
            .get_document("key")
            .map_err(|_| Rejection::bad("each index needs a `key` document"))?;
        if keys.is_empty() || keys.len() > self.limits.max_index_key_fields {
            return Err(Rejection::limit(format!(
                "an index needs 1 to {} key fields",
                self.limits.max_index_key_fields
            )));
        }
        if let Some(k) = spec.keys().find(|k| !INDEX_FIELDS.contains(&k.as_str())) {
            return Err(Rejection::bad(format!(
                "index option `{k}` is not allowed; allowed: {}",
                INDEX_FIELDS.join(", ")
            )));
        }
        Ok(())
    }

    /// `maxTimeMS` never exceeds the per-statement limit, and is set when the client sent none.
    fn clamp_time(&self, cmd: &mut Document) {
        let max = self.limits.max_time_ms as i64;
        let asked = match cmd.get("maxTimeMS") {
            Some(Bson::Int32(n)) => Some(*n as i64),
            Some(Bson::Int64(n)) => Some(*n),
            Some(Bson::Double(n)) => Some(*n as i64),
            _ => None,
        };
        let ms = match asked {
            Some(n) if n > 0 => n.min(max),
            _ => max,
        };
        cmd.insert("maxTimeMS", ms);
    }
}

/// True if `$search`, `$searchMeta` or `$vectorSearch` appears anywhere in the command (nested pipelines included).
fn uses_search_stage(b: &Bson) -> bool {
    match b {
        Bson::Document(d) => d
            .iter()
            .any(|(k, v)| SEARCH_STAGES.contains(&k.as_str()) || uses_search_stage(v)),
        Bson::Array(a) => a.iter().any(uses_search_stage),
        _ => false,
    }
}

/// The collection a command names: a plain string that passes the playground's naming rule.
fn coll_arg(cmd: &Document, name: &str) -> Result<String, Rejection> {
    let c = cmd
        .get_str(name)
        .map_err(|_| Rejection::bad(format!("`{name}` needs a collection name")))?;
    check_collection_name(c).map_err(from_core)?;
    Ok(c.to_string())
}

/// Replies the proxy gives itself. The handshake advertises a standalone, writable server with no compression and no
/// authentication, so a driver needs no credentials. It does advertise sessions (Compass starts explicit ones), so
/// drivers add `lsid` and `txnNumber`, which the filter strips before the command runs.
fn local_reply(name: &str) -> Option<Document> {
    Some(match name {
        "hello" | "isMaster" | "ismaster" => doc! {
            "helloOk": true,
            "ismaster": true,
            "isWritablePrimary": true,
            "maxBsonObjectSize": 16_777_216,
            "maxMessageSizeBytes": MAX_REPLY_BYTES as i32,
            "maxWriteBatchSize": 100_000,
            "localTime": DateTime::now(),
            "connectionId": 1,
            "logicalSessionTimeoutMinutes": 30,
            "minWireVersion": 0,
            "maxWireVersion": 21,
            "readOnly": false,
            "ok": 1.0,
        },
        // Fixed, not forwarded: the real server's version and build details are not for clients. Compass only needs a
        // plausible modern server to decide which features to show.
        "buildInfo" => doc! {
            "version": FAKE_SERVER_VERSION,
            "versionArray": [8, 0, 0, 0],
            "gitVersion": "playground",
            "modules": [],
            "allocator": "system",
            "javascriptEngine": "none",
            "bits": 64,
            "debug": false,
            "maxBsonObjectSize": 16_777_216,
            "storageEngines": ["wiredTiger"],
            "ok": 1.0,
        },
        "ping" | "endSessions" => doc! { "ok": 1.0 },
        "connectionStatus" => doc! {
            "authInfo": { "authenticatedUsers": [], "authenticatedUserRoles": [], "authenticatedUserPrivileges": [] },
            "ok": 1.0,
        },
        "listDatabases" => doc! {
            "databases": [ { "name": VISIBLE_DB, "sizeOnDisk": 0_i64, "empty": false } ],
            "totalSize": 0_i64,
            "ok": 1.0,
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f() -> Filter {
        Filter::new(Limits::default())
    }

    fn run(cmd: Document) -> Plan {
        match f().plan(cmd).expect("allowed") {
            Action::Run(p) => p,
            Action::Local(d) => panic!("answered locally: {d}"),
        }
    }

    fn refused(cmd: Document) -> Rejection {
        f().plan(cmd).expect_err("refused")
    }

    #[test]
    fn the_handshake_is_answered_locally_and_advertises_sessions_but_no_compression_or_auth() {
        for n in ["hello", "isMaster", "ismaster"] {
            let Action::Local(d) = f().plan(doc! { n: 1, "$db": "admin" }).unwrap() else {
                panic!("{n}")
            };
            assert_eq!(d.get_bool("isWritablePrimary"), Ok(true));
            assert_eq!(d.get_i32("logicalSessionTimeoutMinutes"), Ok(30), "{n}");
            for k in ["compression", "setName", "saslSupportedMechs"] {
                assert!(!d.contains_key(k), "{n}: {k}");
            }
        }
        let Action::Local(d) = f()
            .plan(doc! { "listDatabases": 1, "$db": "admin" })
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(d.get_array("databases").unwrap().len(), 1);
        assert!(d.to_string().contains(VISIBLE_DB) && !d.to_string().contains("pgc_"));
    }

    #[test]
    fn only_allowlisted_commands_run_and_everything_else_is_unauthorized() {
        for n in [
            "dropDatabase",
            "renameCollection",
            "createUser",
            "dropUser",
            "grantRolesToUser",
            "serverStatus",
            "currentOp",
            "killOp",
            "collStats",
            "dbStats",
            "getParameter",
            "setParameter",
            "hostInfo",
            "getCmdLineOpts",
            "shutdown",
            "fsync",
            "createSearchIndexes",
            "updateSearchIndex",
            "dropSearchIndex",
            "saslStart",
            "authenticate",
            "commitTransaction",
            "mapReduce",
            "eval",
            "copydb",
            "profile",
            "collMod",
            "reIndex",
            "compact",
            "validate",
            "listCommands",
            "replSetGetStatus",
            "atlasVersion",
        ] {
            let r = refused(doc! { n: "x", "$db": VISIBLE_DB });
            assert_eq!((r.code, r.code_name), (13, "Unauthorized"), "{n}");
        }
        assert_eq!(refused(Document::new()).code_name, "BadValue");
    }

    #[test]
    fn atlas_search_and_vector_search_point_to_the_playground() {
        let cases = [
            doc! { "createSearchIndexes": "p", "indexes": [ { "name": "x", "definition": { "mappings": { "dynamic": true } } } ] },
            doc! { "updateSearchIndex": "p", "name": "x", "definition": {} },
            doc! { "dropSearchIndex": "p", "name": "x" },
            doc! { "aggregate": "p", "pipeline": [ { "$search": { "text": { "query": "a", "path": "b" } } } ], "cursor": {} },
            doc! { "aggregate": "p", "pipeline": [ { "$searchMeta": { "facet": {} } } ], "cursor": {} },
            doc! { "aggregate": "p", "pipeline": [ { "$vectorSearch": { "index": "v" } } ], "cursor": {} },
            doc! { "aggregate": "p", "pipeline": [ { "$listSearchIndexes": {} } ], "cursor": {} },
            doc! { "aggregate": "p", "pipeline": [ { "$facet": { "a": [ { "$vectorSearch": {} } ] } } ], "cursor": {} },
            doc! { "explain": { "aggregate": "p", "pipeline": [ { "$search": {} } ], "cursor": {} } },
        ];
        for mut c in cases {
            c.insert("$db", VISIBLE_DB);
            let r = refused(c.clone());
            assert_eq!(r.code_name, "Unauthorized", "{c}");
            assert!(
                r.message.contains("Atlas Search and Vector Search"),
                "{c}: {}",
                r.message
            );
            assert!(r.hint.contains("MongoDB Playground"), "{c}: {}", r.hint);
        }
        // a field that merely contains the word is not a stage
        assert!(f()
            .plan(doc! { "find": "p", "filter": { "title": "$search" }, "$db": VISIBLE_DB })
            .is_ok());
    }

    #[test]
    fn only_the_playground_database_is_reachable() {
        for db in ["admin", "local", "config", "pgc_1_abc", "other"] {
            let r = refused(doc! { "find": "people", "$db": db });
            assert_eq!(r.code_name, "Unauthorized", "{db}");
        }
        assert!(f()
            .plan(doc! { "find": "people", "$db": VISIBLE_DB })
            .is_ok());
        // buildInfo is answered locally with a fixed reply: nothing about the real server is forwarded
        let Action::Local(d) = f()
            .plan(doc! { "buildInfo": 1, "$db": "admin", "extra": "x" })
            .unwrap()
        else {
            panic!("buildInfo was not answered locally")
        };
        assert_eq!(d.get_str("version"), Ok("8.0.0"));
        assert_eq!(d.get_f64("ok"), Ok(1.0));
        for k in ["openssl", "buildEnvironment", "sysInfo", "ssl"] {
            assert!(!d.contains_key(k), "{k}");
        }
    }

    #[test]
    fn driver_session_and_retry_fields_are_stripped_and_transactions_refused() {
        let p = run(doc! {
            "find": "people", "$db": VISIBLE_DB, "lsid": { "id": 1 }, "$clusterTime": { "t": 1 },
            "$readPreference": { "mode": "primary" }, "writeConcern": { "w": "majority" },
            "readConcern": { "level": "majority" }, "apiVersion": "1", "txnNumber": 3_i64, "stmtIds": [ 0 ],
        });
        for k in [
            "lsid",
            "$clusterTime",
            "$readPreference",
            "$db",
            "writeConcern",
            "readConcern",
            "apiVersion",
            "txnNumber",
            "stmtIds",
        ] {
            assert!(!p.command.contains_key(k), "{k}");
        }
        for k in ["autocommit", "startTransaction"] {
            assert_eq!(
                refused(doc! { "find": "people", "$db": VISIBLE_DB, k: 1 }).code_name,
                "BadValue",
                "{k}"
            );
        }
    }

    #[test]
    fn forbidden_operators_are_refused_anywhere_in_a_command() {
        let cases = [
            doc! { "find": "p", "filter": { "$where": "1" } },
            doc! { "find": "p", "filter": { "$expr": { "$function": { "body": "x", "args": [], "lang": "js" } } } },
            doc! { "aggregate": "p", "pipeline": [ { "$out": "x" } ], "cursor": {} },
            doc! { "aggregate": "p", "pipeline": [ { "$merge": { "into": "x" } } ], "cursor": {} },
            doc! { "aggregate": "p", "pipeline": [ { "$collStats": {} } ], "cursor": {} },
            doc! { "aggregate": "p", "pipeline": [ { "$currentOp": {} } ], "cursor": {} },
            doc! { "aggregate": "p", "pipeline": [ { "$indexStats": {} } ], "cursor": {} },
            doc! { "aggregate": "p", "pipeline": [ { "$documents": [] } ], "cursor": {} },
            doc! { "aggregate": "p", "pipeline": [ { "$changeStream": {} } ], "cursor": {} },
            doc! { "aggregate": "p", "pipeline": [ { "$lookup": { "from": { "db": "admin", "coll": "users" }, "pipeline": [], "as": "x" } } ], "cursor": {} },
            doc! { "aggregate": "p", "pipeline": [ { "$unionWith": { "coll": "x", "pipeline": [ { "$out": "y" } ] } } ], "cursor": {} },
            doc! { "aggregate": "p", "pipeline": [ { "$facet": { "a": [ { "$merge": { "into": "y" } } ] } } ], "cursor": {} },
            doc! { "update": "p", "updates": [ { "q": {}, "u": [ { "$set": { "x": { "$function": { "body": "x", "args": [], "lang": "js" } } } } ] } ] },
            doc! { "explain": { "find": "p", "filter": { "$where": "1" } } },
            doc! { "delete": "p", "deletes": [ { "q": { "$where": "1" }, "limit": 0 } ] },
        ];
        for mut c in cases {
            c.insert("$db", VISIBLE_DB);
            let r = refused(c.clone());
            assert!(
                matches!(r.code_name, "Unauthorized" | "BadValue"),
                "{c}: {r:?}"
            );
        }
    }

    #[test]
    fn deep_nesting_and_huge_regexes_are_refused() {
        let mut deep = doc! { "a": 1 };
        for _ in 0..40 {
            deep = doc! { "a": deep };
        }
        assert!(f()
            .plan(doc! { "find": "p", "filter": deep, "$db": VISIBLE_DB })
            .is_err());
        let big = "a".repeat(300);
        assert!(f()
            .plan(doc! { "find": "p", "filter": { "x": { "$regex": big } }, "$db": VISIBLE_DB })
            .is_err());
    }

    #[test]
    fn collection_names_follow_the_playground_rule() {
        for bad in ["system.users", "a.b", "$cmd", "1abc", "", "ab-c", "a b"] {
            assert!(
                f().plan(doc! { "find": bad, "$db": VISIBLE_DB }).is_err(),
                "{bad:?}"
            );
        }
        assert!(f().plan(doc! { "find": 1, "$db": VISIBLE_DB }).is_err());
        assert_eq!(
            run(doc! { "find": "People_2", "$db": VISIBLE_DB })
                .collection
                .as_deref(),
            Some("People_2")
        );
    }

    #[test]
    fn max_time_is_clamped_to_the_statement_limit() {
        let max = Limits::default().max_time_ms as i64;
        let get = |c: Document| run(c).command.get_i64("maxTimeMS").unwrap();
        assert_eq!(get(doc! { "find": "p", "$db": VISIBLE_DB }), max);
        assert_eq!(
            get(doc! { "find": "p", "maxTimeMS": 5, "$db": VISIBLE_DB }),
            5
        );
        assert_eq!(
            get(doc! { "find": "p", "maxTimeMS": 999_999_i64, "$db": VISIBLE_DB }),
            max
        );
        assert_eq!(
            get(doc! { "aggregate": "p", "pipeline": [], "maxTimeMS": 0, "$db": VISIBLE_DB }),
            max
        );
        assert_eq!(
            get(doc! { "aggregate": "p", "pipeline": [], "maxTimeMS": -4, "$db": VISIBLE_DB }),
            max
        );
        // commands that do not take maxTimeMS are left alone
        assert!(
            !run(doc! { "insert": "p", "documents": [ { "a": 1 } ], "$db": VISIBLE_DB })
                .command
                .contains_key("maxTimeMS")
        );
    }

    #[test]
    fn writes_report_what_the_session_must_check() {
        let p =
            run(doc! { "insert": "p", "documents": [ { "a": 1 }, { "a": 2 } ], "$db": VISIBLE_DB });
        assert_eq!((p.adds_docs, p.may_create, p.upsert), (2, true, false));
        let p = run(
            doc! { "update": "p", "updates": [ { "q": {}, "u": { "$set": { "a": 1 } }, "upsert": true } ], "$db": VISIBLE_DB },
        );
        assert_eq!((p.upsert, p.may_create), (true, true));
        let p = run(
            doc! { "update": "p", "updates": [ { "q": {}, "u": { "$set": { "a": 1 } } } ], "$db": VISIBLE_DB },
        );
        assert_eq!((p.upsert, p.may_create), (false, false));
        let p = run(
            doc! { "findAndModify": "p", "query": {}, "update": { "$set": { "a": 1 } }, "upsert": true, "$db": VISIBLE_DB },
        );
        assert!(p.upsert && p.may_create);
        assert!(f().plan(doc! { "insert": "p", "$db": VISIBLE_DB }).is_err());
    }

    #[test]
    fn indexes_are_limited_in_key_fields_and_options() {
        let ok = doc! { "createIndexes": "p", "indexes": [ { "key": { "a": 1 }, "name": "a_1", "unique": true } ], "$db": VISIBLE_DB };
        let p = run(ok);
        assert_eq!((p.new_indexes, p.may_create), (1, true));
        let five = doc! { "a": 1, "b": 1, "c": 1, "d": 1, "e": 1 };
        let r = refused(
            doc! { "createIndexes": "p", "indexes": [ { "key": five, "name": "x" } ], "$db": VISIBLE_DB },
        );
        assert_eq!(r.code_name, "PlaygroundLimit");
        assert!(f().plan(doc! { "createIndexes": "p", "indexes": [ { "key": {}, "name": "x" } ], "$db": VISIBLE_DB }).is_err());
        for opt in ["storageEngine", "hidden", "background", "buildUuid"] {
            let spec = doc! { "key": { "a": 1 }, "name": "x", opt: true };
            assert!(
                f().plan(doc! { "createIndexes": "p", "indexes": [ spec ], "$db": VISIBLE_DB })
                    .is_err(),
                "{opt}"
            );
        }
    }

    #[test]
    fn collections_are_created_plain_only() {
        assert!(f().plan(doc! { "create": "p", "$db": VISIBLE_DB }).is_ok());
        assert!(f()
            .plan(
                doc! { "create": "p", "validator": { "a": { "$type": "int" } }, "$db": VISIBLE_DB }
            )
            .is_ok());
        for extra in [
            doc! { "viewOn": "q" },
            doc! { "capped": true, "size": 1 },
            doc! { "timeseries": { "timeField": "t" } },
            doc! { "pipeline": [] },
        ] {
            let mut c = doc! { "create": "p", "$db": VISIBLE_DB };
            c.extend(extra);
            assert!(f().plan(c).is_err());
        }
    }

    #[test]
    fn explain_checks_and_clamps_the_inner_command() {
        let p = run(
            doc! { "explain": { "find": "p", "filter": { "a": 1 } }, "verbosity": "queryPlanner", "$db": VISIBLE_DB },
        );
        assert_eq!(p.collection.as_deref(), Some("p"));
        assert_eq!(
            p.command
                .get_document("explain")
                .unwrap()
                .get_i64("maxTimeMS")
                .unwrap(),
            10_000
        );
        assert_eq!(p.command.get_str("verbosity"), Ok("queryPlanner"));
        assert!(!p.may_create && p.adds_docs == 0);
        assert!(f()
            .plan(doc! { "explain": { "insert": "p", "documents": [] }, "$db": VISIBLE_DB })
            .is_err());
        assert!(f()
            .plan(doc! { "explain": { "dropDatabase": 1 }, "$db": VISIBLE_DB })
            .is_err());
        assert!(f()
            .plan(doc! { "explain": "find", "$db": VISIBLE_DB })
            .is_err());
    }

    #[test]
    fn cursors_that_linger_are_refused() {
        for k in ["tailable", "awaitData", "noCursorTimeout", "oplogReplay"] {
            assert!(
                f().plan(doc! { "find": "p", k: true, "$db": VISIBLE_DB })
                    .is_err(),
                "{k}"
            );
        }
        assert!(f()
            .plan(doc! { "getMore": 5_i64, "collection": "p", "$db": VISIBLE_DB })
            .is_ok());
        assert!(f()
            .plan(doc! { "getMore": 5_i64, "collection": "a.b", "$db": VISIBLE_DB })
            .is_err());
        assert!(f()
            .plan(doc! { "killCursors": "p", "cursors": [ 5_i64 ], "$db": VISIBLE_DB })
            .is_ok());
    }

    #[test]
    fn a_rejection_is_a_driver_readable_error_reply_with_a_hint() {
        let d = refused(doc! { "dropDatabase": 1, "$db": VISIBLE_DB }).to_reply();
        assert_eq!(d.get_f64("ok"), Ok(0.0));
        assert!(d.get_str("errmsg").unwrap().contains("dropDatabase"));
        assert!(
            d.get_i32("code").is_ok() && d.get_str("codeName").is_ok() && d.get_str("hint").is_ok()
        );
    }
}
