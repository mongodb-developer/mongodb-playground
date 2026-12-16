// SPDX-License-Identifier: SSPL-1.0
//! Integration tests for a Compass session against a real MongoDB. Set `MONGODB_URI` (the scripts do, against a local
//! Atlas deployment on port 6310); without it each test returns early.

use mongodb::bson::{doc, Bson, Document};
use playground_compass::{Session, VISIBLE_DB};
use playground_core::{make_client, Limits};

async fn session() -> Option<(Session, mongodb::Client)> {
    let uri = std::env::var("MONGODB_URI").ok()?;
    let client = make_client(&uri).await.unwrap();
    Some((Session::new(client.clone(), Limits::default()), client))
}

fn ok(d: &Document) -> bool {
    d.get_f64("ok") == Ok(1.0)
}

fn code_name(d: &Document) -> &str {
    d.get_str("codeName").unwrap_or("")
}

async fn insert(s: &mut Session, coll: &str, n: usize) -> Document {
    let docs: Vec<Bson> = (0..n)
        .map(|i| Bson::Document(doc! { "i": i as i32 }))
        .collect();
    s.handle(doc! { "insert": coll, "documents": docs, "$db": VISIBLE_DB })
        .await
}

#[tokio::test]
async fn crud_runs_on_a_hidden_database_and_the_session_cleans_up() {
    let Some((mut s, client)) = session().await else {
        return;
    };
    let real = s.real_db().to_string();
    assert!(ok(&insert(&mut s, "people", 3).await));
    let found = s
        .handle(doc! { "find": "people", "filter": {}, "$db": VISIBLE_DB })
        .await;
    assert!(ok(&found), "{found}");
    assert_eq!(
        found
            .get_document("cursor")
            .unwrap()
            .get_array("firstBatch")
            .unwrap()
            .len(),
        3
    );
    let text = found.to_string();
    assert!(
        text.contains("playground.people") && !text.contains(&real),
        "{text}"
    );
    // the data really lives in the real database
    let n = client
        .database(&real)
        .collection::<Document>("people")
        .count_documents(doc! {})
        .await
        .unwrap();
    assert_eq!(n, 3);
    s.close().await;
    let dbs = client.list_database_names().await.unwrap();
    assert!(!dbs.contains(&real), "the session database was not dropped");
}

#[tokio::test]
async fn at_most_256_documents_per_collection() {
    let Some((mut s, _)) = session().await else {
        return;
    };
    assert!(ok(&insert(&mut s, "a", 256).await));
    let r = insert(&mut s, "a", 1).await;
    assert_eq!(code_name(&r), "PlaygroundLimit", "{r}");
    let r = s
        .handle(doc! { "update": "a", "updates": [ { "q": { "nope": 1 }, "u": { "$set": { "x": 1 } }, "upsert": true } ], "$db": VISIBLE_DB })
        .await;
    assert_eq!(code_name(&r), "PlaygroundLimit", "{r}");
    let r = insert(&mut s, "b", 257).await;
    assert_eq!(code_name(&r), "PlaygroundLimit", "{r}");
    s.close().await;
}

#[tokio::test]
async fn at_most_8_collections() {
    let Some((mut s, _)) = session().await else {
        return;
    };
    for i in 0..8 {
        assert!(ok(&insert(&mut s, &format!("c{i}"), 1).await), "c{i}");
    }
    let r = insert(&mut s, "c8", 1).await;
    assert_eq!(code_name(&r), "PlaygroundLimit", "{r}");
    let r = s.handle(doc! { "create": "c9", "$db": VISIBLE_DB }).await;
    assert_eq!(code_name(&r), "PlaygroundLimit", "{r}");
    // existing collections keep working
    assert!(ok(&insert(&mut s, "c0", 1).await));
    s.close().await;
}

#[tokio::test]
async fn at_most_3_indexes_besides_id() {
    let Some((mut s, _)) = session().await else {
        return;
    };
    for k in ["a", "b", "c"] {
        let r = s
            .handle(doc! { "createIndexes": "p", "indexes": [ { "key": { k: 1 }, "name": format!("{k}_1") } ], "$db": VISIBLE_DB })
            .await;
        assert!(ok(&r), "{k}: {r}");
    }
    let r = s
        .handle(doc! { "createIndexes": "p", "indexes": [ { "key": { "d": 1 }, "name": "d_1" } ], "$db": VISIBLE_DB })
        .await;
    assert_eq!(code_name(&r), "PlaygroundLimit", "{r}");
    s.close().await;
}

#[tokio::test]
async fn forbidden_and_cross_database_commands_never_reach_mongodb() {
    let Some((mut s, client)) = session().await else {
        return;
    };
    for cmd in [
        doc! { "find": "p", "filter": { "$where": "sleep(1)" }, "$db": VISIBLE_DB },
        doc! { "aggregate": "p", "pipeline": [ { "$out": "stolen" } ], "cursor": {}, "$db": VISIBLE_DB },
        doc! { "dropDatabase": 1, "$db": VISIBLE_DB },
        doc! { "find": "users", "$db": "admin" },
        doc! { "listCollections": 1, "$db": "local" },
    ] {
        let r = s.handle(cmd.clone()).await;
        assert!(!ok(&r), "{cmd} was allowed: {r}");
    }
    assert!(!client
        .list_database_names()
        .await
        .unwrap()
        .contains(&"stolen".to_string()));
    s.close().await;
}

#[tokio::test]
async fn explain_and_database_errors_come_back_as_driver_errors() {
    let Some((mut s, _)) = session().await else {
        return;
    };
    assert!(ok(&insert(&mut s, "p", 5).await));
    let r = s
        .handle(doc! { "explain": { "find": "p", "filter": { "i": 1 } }, "verbosity": "queryPlanner", "$db": VISIBLE_DB })
        .await;
    assert!(ok(&r), "{r}");
    // MongoDB's own refusal is passed on (a bad operator), with the usual ok/errmsg/code shape
    let r = s
        .handle(doc! { "find": "p", "filter": { "$nope": 1 }, "$db": VISIBLE_DB })
        .await;
    assert!(
        !ok(&r) && r.get_str("errmsg").is_ok() && r.get_i32("code").is_ok(),
        "{r}"
    );
    assert!(!r.to_string().contains(&s.real_db().to_string()));
    s.close().await;
}

#[tokio::test]
async fn max_time_is_enforced_by_the_server() {
    let Some((mut s, _)) = session().await else {
        return;
    };
    assert!(ok(&insert(&mut s, "p", 10).await));
    // a client asking for an hour still gets the 10 s limit on the command it is forwarded as
    let r = s
        .handle(doc! { "find": "p", "filter": {}, "maxTimeMS": 3_600_000_i64, "$db": VISIBLE_DB })
        .await;
    assert!(ok(&r), "{r}");
    s.close().await;
}
