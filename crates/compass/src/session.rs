// SPDX-License-Identifier: SSPL-1.0
//! One Compass connection: a throwaway database, the filter, and the limits that need the database.
//!
//! The proxy never forwards the client's bytes. It decodes each command, lets the filter clear (or refuse) it, checks the
//! collection, document and index counts against the real database, then runs the cleaned command itself through the
//! driver, so the connection string and every credential stay in this process.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mongodb::{
    bson::{doc, Bson, Document},
    error::ErrorKind,
    Client,
};
use playground_core::Limits;

use crate::filter::{
    Action, Filter, Plan, Rejection, Target, KEEPALIVE, MAX_REPLY_BYTES, VISIBLE_DB,
};

/// Commands a session may run per minute (Compass is chatty on its own; this only stops a loop).
pub const COMMANDS_PER_MINUTE: u32 = 600;

pub struct Session {
    client: Client,
    filter: Filter,
    real_db: String,
    window_start: Instant,
    in_window: u32,
    /// Usage counts for the stats (numbers only): real commands run, and commands refused by kind.
    cmds: i64,
    refused: std::collections::BTreeMap<&'static str, i64>,
}

/// `pgc_<unix seconds in hex>_<random>`: like the runner's `pg_` names, but a different prefix, because a session lives up
/// to 30 minutes and `Runner::sweep_stale` only treats `pgc_` databases as stale after an hour. So the sweep also cleans up
/// after a crash without ever dropping a live session.
pub fn new_db_name() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!(
        "pgc_{secs:x}_{}",
        &uuid::Uuid::new_v4().simple().to_string()[..12]
    )
}

impl Session {
    pub fn new(client: Client, limits: Limits) -> Self {
        Self::with_db(client, limits, new_db_name())
    }

    pub fn with_db(client: Client, limits: Limits, real_db: String) -> Self {
        Self {
            client,
            filter: Filter::new(limits),
            real_db,
            window_start: Instant::now(),
            in_window: 0,
            cmds: 0,
            refused: std::collections::BTreeMap::new(),
        }
    }

    /// Real commands run so far (the driver's heartbeats are not counted) and refusals by kind, for the usage stats.
    pub fn usage(&self) -> (i64, &std::collections::BTreeMap<&'static str, i64>) {
        (self.cmds, &self.refused)
    }

    pub fn real_db(&self) -> &str {
        &self.real_db
    }

    fn limits(&self) -> &Limits {
        &self.filter.limits
    }

    /// Drop the session's database. Always called when the connection ends.
    pub async fn close(&self) {
        if let Err(e) = self.client.database(&self.real_db).drop().await {
            tracing::warn!(db = %self.real_db, error = %e, "could not drop a compass session database");
        }
    }

    /// The reply for one command. Never returns an error: a refusal or a failure is an `ok: 0` document.
    pub async fn handle(&mut self, cmd: Document) -> Document {
        if cmd
            .keys()
            .next()
            .is_some_and(|k| !KEEPALIVE.contains(&k.as_str()))
        {
            self.cmds += 1;
        }
        let reply = match self.run(cmd).await {
            Ok(d) => d,
            Err(r) => {
                *self.refused.entry(r.category).or_default() += 1;
                r.to_reply()
            }
        };
        self.hide_real_name(reply)
    }

    async fn run(&mut self, cmd: Document) -> Result<Document, Rejection> {
        if self.window_start.elapsed() >= Duration::from_secs(60) {
            self.window_start = Instant::now();
            self.in_window = 0;
        }
        self.in_window += 1;
        if self.in_window > COMMANDS_PER_MINUTE {
            return Err(Rejection::limit(format!(
                "more than {COMMANDS_PER_MINUTE} commands in a minute"
            )));
        }
        match self.filter.plan(cmd)? {
            Action::Local(d) => Ok(d),
            Action::Run(plan) => {
                self.check_counts(&plan).await?;
                self.execute(plan).await
            }
        }
    }

    /// Collection, document and index limits, checked before the command runs.
    async fn check_counts(&self, plan: &Plan) -> Result<(), Rejection> {
        let Some(coll) = plan.collection.as_deref() else {
            return Ok(());
        };
        if !(plan.may_create || plan.adds_docs > 0 || plan.upsert || plan.new_indexes > 0) {
            return Ok(());
        }
        let limits = self.limits();
        let db = self.client.database(&self.real_db);
        let names = db.list_collection_names().await.map_err(unavailable)?;
        let exists = names.iter().any(|n| n == coll);
        if plan.may_create && !exists && names.len() >= limits.max_collections {
            return Err(Rejection::limit(format!(
                "a session has at most {} collections",
                limits.max_collections
            )));
        }
        if plan.adds_docs > 0 || plan.upsert {
            let existing = if exists {
                db.collection::<Document>(coll)
                    .count_documents(doc! {})
                    .limit(limits.max_docs_per_collection as u64 + 1)
                    .await
                    .map_err(unavailable)? as usize
            } else {
                0
            };
            if existing + plan.adds_docs > limits.max_docs_per_collection
                || (plan.upsert && existing >= limits.max_docs_per_collection)
            {
                return Err(Rejection::limit(format!(
                    "`{coll}` can hold at most {} documents",
                    limits.max_docs_per_collection
                )));
            }
        }
        if plan.new_indexes > 0 {
            let existing = if exists {
                db.collection::<Document>(coll)
                    .list_index_names()
                    .await
                    .map_err(unavailable)?
                    .iter()
                    .filter(|n| *n != "_id_")
                    .count()
            } else {
                0
            };
            if existing + plan.new_indexes > limits.max_indexes_per_collection {
                return Err(Rejection::limit(format!(
                    "`{coll}` can have at most {} indexes besides _id",
                    limits.max_indexes_per_collection
                )));
            }
        }
        Ok(())
    }

    async fn execute(&self, plan: Plan) -> Result<Document, Rejection> {
        let db = match plan.target {
            Target::Session => self.client.database(&self.real_db),
            Target::Admin => self.client.database("admin"),
        };
        let budget = Duration::from_millis(self.limits().wall_clock_ms);
        match tokio::time::timeout(budget, db.run_command(plan.command)).await {
            Err(_) => Err(Rejection::limit(format!(
                "the command took longer than {} ms",
                budget.as_millis()
            ))),
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(e)) => match e.kind.as_ref() {
                // A rejection from MongoDB is the user's to see (bad operator, duplicate key, maxTimeMS, ...).
                ErrorKind::Command(c) => Ok(doc! {
                    "ok": 0.0, "errmsg": c.message.clone(), "code": c.code, "codeName": c.code_name.clone(),
                }),
                ErrorKind::Write(_) | ErrorKind::BulkWrite(_) => Ok(doc! {
                    "ok": 0.0, "errmsg": e.to_string(), "code": 8000, "codeName": "WriteError",
                }),
                // Anything else may carry host names or connection details: log it, tell the client nothing.
                _ => Err(unavailable(e)),
            },
        }
    }

    /// Clients know one database name, `playground`; the real one (and any `pg_..` text) never leaves the server.
    fn hide_real_name(&self, reply: Document) -> Document {
        let mut out = rewrite(Bson::Document(reply), &self.real_db);
        if let Bson::Document(d) = &mut out {
            let too_big = {
                let mut n = Vec::new();
                d.to_writer(&mut n).map(|_| n.len()).unwrap_or(0) > MAX_REPLY_BYTES
            };
            if too_big {
                return Rejection::limit(
                    "the reply is larger than 48 MB; narrow the query or add a limit",
                )
                .to_reply();
            }
        }
        match out {
            Bson::Document(d) => d,
            _ => unreachable!("a document rewrites to a document"),
        }
    }
}

fn unavailable(e: impl std::fmt::Display) -> Rejection {
    tracing::warn!(error = %e, "compass proxy: database call failed");
    Rejection::unavailable()
}

/// Replace the real database name with `playground` in every string of a reply (`cursor.ns`, error messages, ...).
pub fn rewrite(b: Bson, real: &str) -> Bson {
    match b {
        Bson::String(s) if s.contains(real) => Bson::String(s.replace(real, VISIBLE_DB)),
        Bson::Document(d) => {
            Bson::Document(d.into_iter().map(|(k, v)| (k, rewrite(v, real))).collect())
        }
        Bson::Array(a) => Bson::Array(a.into_iter().map(|v| rewrite(v, real)).collect()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_names_have_the_shape_the_sweep_job_parses() {
        let n = new_db_name();
        let hex = n
            .strip_prefix("pgc_")
            .and_then(|r| r.split('_').next())
            .unwrap();
        assert!(u64::from_str_radix(hex, 16).is_ok(), "{n}");
        assert_ne!(n, new_db_name());
    }

    #[tokio::test]
    async fn usage_counts_real_commands_and_refusals_by_kind() {
        // never connects: every command below is answered or refused before it would reach the database
        let client = Client::with_uri_str("mongodb://127.0.0.1:1/?serverSelectionTimeoutMS=100")
            .await
            .unwrap();
        let mut s = Session::new(client, Limits::default());
        s.handle(doc! { "hello": 1, "$db": "admin" }).await; // heartbeats: not counted
        s.handle(doc! { "ping": 1, "$db": "admin" }).await;
        s.handle(doc! { "find": "p", "filter": { "$where": "1" }, "$db": VISIBLE_DB })
            .await;
        s.handle(doc! { "dropDatabase": 1, "$db": VISIBLE_DB })
            .await;
        s.handle(doc! { "aggregate": "p", "pipeline": [ { "$search": {} } ], "cursor": {}, "$db": VISIBLE_DB })
            .await;
        s.handle(doc! { "find": "p", "$db": "admin" }).await;
        s.handle(doc! { "listDatabases": 1, "$db": "admin" }).await; // a real command, answered locally
        let (cmds, refused) = s.usage();
        assert_eq!(cmds, 5);
        let counts: Vec<_> = refused.iter().map(|(k, n)| (*k, *n)).collect();
        assert_eq!(
            counts,
            vec![
                ("database", 1),
                ("forbidden", 1),
                ("search", 1),
                ("unsupported", 1)
            ]
        );
    }

    #[test]
    fn the_real_database_name_is_replaced_everywhere_in_a_reply() {
        let real = "pgc_6743a1b2_0123456789ab";
        let reply = doc! {
            "cursor": { "id": 0_i64, "ns": format!("{real}.people"), "firstBatch": [ { "msg": format!("dup key in {real}.people") } ] },
            "list": [ format!("x{real}") ],
            "n": 1,
        };
        let out = rewrite(Bson::Document(reply), real).to_string();
        assert!(!out.contains("pgc_6743"), "{out}");
        assert!(out.contains("playground.people") && out.contains("xplayground"));
    }
}
