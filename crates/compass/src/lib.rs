// SPDX-License-Identifier: SSPL-1.0
//! MongoDB Compass Online, server half. A limited version, behind the `FEATURE_COMPASS` flag.
//!
//! `GET /api/v1/compass/ws` upgrades to a WebSocket that tunnels MongoDB wire-protocol connections, in the framing the
//! Compass web client uses (see `mux.rs`). The browser never talks to MongoDB: each command is decoded, cleared by the same rules as the playground
//! (see `filter.rs`), run by this process against a throwaway per-session database, and the reply is sent back.
//! The connection string stays on the server. See `docs/adr/0001-compass-licensing.md` for the licensing of this crate.

mod filter;
mod mux;
mod session;
mod wire;

use std::{sync::Arc, time::Duration};

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        State,
    },
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use mongodb::Client;
use playground_core::{
    stats::{Event, Stats},
    Limits,
};
use tokio::sync::Semaphore;

pub use filter::{Filter, KEEPALIVE, VISIBLE_DB};
pub use session::{new_db_name, Session};
pub use wire::{decode, encode_msg, encode_reply, Request};

/// Path of the WebSocket endpoint.
pub const WS_PATH: &str = "/api/v1/compass/ws";
/// Sessions open at once, so a few browsers cannot use up the cluster.
pub const MAX_SESSIONS: usize = 20;
/// A session with no real command for this long is closed (Compass's background heartbeats do not count).
pub const IDLE_SECS: u64 = 300;
/// A session lasts at most this long. Its database is named `pgc_...`, which the sweep job only drops after an hour.
pub const MAX_SESSION_SECS: u64 = 1800;

/// Builds the part of a stats event that comes from the request (client kind, rotating session id, salted address hash,
/// country; never the address). The API supplies it, so these stats follow the same privacy rules as the rest.
pub type EventBase = Arc<dyn Fn(&HeaderMap) -> Event + Send + Sync>;

pub struct Compass {
    client: Client,
    limits: Limits,
    slots: Arc<Semaphore>,
    stats: Stats,
    base: EventBase,
}

impl Compass {
    /// `client` should use a database user of its own (`MONGODB_COMPASS_URI`); it is never exposed to browsers.
    pub fn new(client: Client, limits: Limits, stats: Stats, base: EventBase) -> Arc<Self> {
        Arc::new(Self {
            client,
            limits,
            slots: Arc::new(Semaphore::new(MAX_SESSIONS)),
            stats,
            base,
        })
    }
}

/// The route `/compass/ws`, for merging into the router that is nested under `/api/v1` (so it serves `WS_PATH`).
pub fn router<S: Clone + Send + Sync + 'static>(compass: Arc<Compass>) -> Router<S> {
    Router::new().route("/compass/ws", get(upgrade).with_state(compass))
}

async fn upgrade(
    State(c): State<Arc<Compass>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let base = (c.base)(&headers);
    let Ok(permit) = c.slots.clone().try_acquire_owned() else {
        c.stats.record(Event {
            kind: "compass_busy".into(),
            ok: false,
            err_code: Some("busy".into()),
            ..base
        });
        let mut res = (
            StatusCode::SERVICE_UNAVAILABLE,
            r#"{"error":{"code":"busy","message":"too many Compass sessions are open","hint":"Retry in a few seconds."}}"#,
        )
            .into_response();
        res.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        res.headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from_static("5"));
        return res;
    };
    let max = c.limits.max_payload_bytes;
    ws.max_message_size(max)
        .max_frame_size(max)
        .on_upgrade(move |socket| async move {
            c.stats.record(Event {
                kind: "compass_session_start".into(),
                ok: true,
                ..base.clone()
            });
            let started = std::time::Instant::now();
            let mut session = Session::new(c.client.clone(), c.limits.clone());
            let reason = serve(socket, &mut session, max).await;
            // One summary per session: how long, how many real commands, why it ended, refusals by kind. Counts only:
            // no query text, no documents (see playground_core::stats).
            let (cmds, refused) = session.usage();
            let mut detail = mongodb::bson::Document::new();
            for (kind, n) in refused {
                detail.insert(*kind, *n);
            }
            c.stats.record(Event {
                kind: "compass_session".into(),
                ok: true,
                dur_ms: Some(started.elapsed().as_millis() as i64),
                err_code: Some(reason.into()),
                cmds: Some(cmds),
                detail: Some(detail).filter(|d| !d.is_empty()),
                ..base
            });
            drop(permit);
        })
}

/// Answer the Compass client until it leaves, goes idle, or the session reaches its time limit; then drop the session's
/// database. Frames are the tunnel framing in `mux.rs`; the streams inside carry MongoDB wire messages. The client is told
/// the time left (`mux::session_frame`) at the start, after every real command, and when the session ends.
async fn serve(mut socket: WebSocket, session: &mut Session, max_message: usize) -> &'static str {
    use tokio::time::Instant;
    let mut streams = mux::Streams::new(max_message);
    let deadline = Instant::now() + Duration::from_secs(MAX_SESSION_SECS);
    let mut idle_deadline = Instant::now() + Duration::from_secs(IDLE_SECS);
    let left = |t: Instant| t.saturating_duration_since(Instant::now()).as_millis() as i64;
    let ended: &str;

    let hello = mux::session_frame(left(deadline), left(idle_deadline), None);
    let _ = socket.send(Message::Binary(hello.into())).await;

    'session: loop {
        let until = deadline.min(idle_deadline);
        let wait = until.saturating_duration_since(Instant::now());
        if wait.is_zero() {
            ended = if idle_deadline <= deadline {
                "idle"
            } else {
                "limit"
            };
            break;
        }
        let msg = match tokio::time::timeout(wait, socket.recv()).await {
            Ok(Some(Ok(m))) => m,
            Ok(_) => {
                ended = "closed";
                break;
            }
            Err(_) => continue, // a deadline passed: the check at the top of the loop ends the session
        };
        let bytes = match msg {
            Message::Binary(b) => b,
            Message::Close(_) => {
                ended = "closed";
                break;
            }
            Message::Ping(_) | Message::Pong(_) => continue,
            Message::Text(_) => {
                ended = "closed";
                break;
            }
        };
        let Some((header, payload)) = mux::parse_frame(&bytes) else {
            ended = "closed";
            break; // not our framing: nothing sensible to answer on
        };
        if header.v == -1 {
            streams.close(header.port);
            continue;
        }
        let messages = match streams.push(header.port, payload) {
            Ok(m) => m,
            Err(e) => {
                let _ = socket
                    .send(Message::Binary(mux::error_frame(header.port, &e).into()))
                    .await;
                continue;
            }
        };
        let mut real_command = false;
        for message in messages {
            let (reply, name) = match decode(&message) {
                Ok(Request::Msg {
                    request_id,
                    command,
                }) => {
                    let name = command.keys().next().cloned().unwrap_or_default();
                    (encode_msg(request_id, &session.handle(command).await), name)
                }
                Ok(Request::Query {
                    request_id,
                    db,
                    mut command,
                }) => {
                    let name = command.keys().next().cloned().unwrap_or_default();
                    command.insert("$db", db);
                    (
                        encode_reply(request_id, &session.handle(command).await),
                        name,
                    )
                }
                Err(e) => {
                    let _ = socket
                        .send(Message::Binary(mux::error_frame(header.port, &e.0).into()))
                        .await;
                    streams.close(header.port);
                    continue 'session;
                }
            };
            real_command |= !KEEPALIVE.contains(&name.as_str());
            if socket
                .send(Message::Binary(mux::data_frame(header.port, &reply).into()))
                .await
                .is_err()
            {
                ended = "closed";
                break 'session;
            }
        }
        if real_command {
            idle_deadline = Instant::now() + Duration::from_secs(IDLE_SECS);
            let tick = mux::session_frame(left(deadline), left(idle_deadline), None);
            if socket.send(Message::Binary(tick.into())).await.is_err() {
                ended = "closed";
                break;
            }
        }
    }
    if ended != "closed" {
        let last = mux::session_frame(0, 0, Some(ended));
        let _ = socket.send(Message::Binary(last.into())).await;
    }
    session.close().await;
    let _ = socket.send(Message::Close(None)).await;
    ended
}
