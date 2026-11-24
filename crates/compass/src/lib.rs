// SPDX-License-Identifier: SSPL-1.0
//! MongoDB Compass Online, server half. WORK IN PROGRESS, behind the `FEATURE_COMPASS` flag.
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
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use mongodb::Client;
use playground_core::Limits;
use tokio::sync::Semaphore;

pub use filter::{Filter, VISIBLE_DB};
pub use session::{new_db_name, Session};
pub use wire::{decode, encode_msg, encode_reply, Request};

/// Path of the WebSocket endpoint.
pub const WS_PATH: &str = "/api/v1/compass/ws";
/// Sessions open at once, so a few browsers cannot use up the cluster.
pub const MAX_SESSIONS: usize = 20;
/// A session with no command for this long is closed.
pub const IDLE_SECS: u64 = 180;
/// A session lasts at most this long. It stays below the 10 minute sweep so a live database is never swept.
pub const MAX_SESSION_SECS: u64 = 480;

pub struct Compass {
    client: Client,
    limits: Limits,
    slots: Arc<Semaphore>,
}

impl Compass {
    /// `client` should use a database user of its own (`MONGODB_COMPASS_URI`); it is never exposed to browsers.
    pub fn new(client: Client, limits: Limits) -> Arc<Self> {
        Arc::new(Self {
            client,
            limits,
            slots: Arc::new(Semaphore::new(MAX_SESSIONS)),
        })
    }
}

/// The route `/compass/ws`, for merging into the router that is nested under `/api/v1` (so it serves `WS_PATH`).
pub fn router<S: Clone + Send + Sync + 'static>(compass: Arc<Compass>) -> Router<S> {
    Router::new().route("/compass/ws", get(upgrade).with_state(compass))
}

async fn upgrade(State(c): State<Arc<Compass>>, ws: WebSocketUpgrade) -> Response {
    let Ok(permit) = c.slots.clone().try_acquire_owned() else {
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
            let session = Session::new(c.client.clone(), c.limits.clone());
            serve(socket, session, max).await;
            drop(permit);
        })
}

/// Answer the Compass client until it leaves, goes quiet, or the session reaches its time limit; then drop the
/// session's database. Frames are the tunnel framing in `mux.rs`; the streams inside carry MongoDB wire messages.
async fn serve(mut socket: WebSocket, mut session: Session, max_message: usize) {
    let mut streams = mux::Streams::new(max_message);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(MAX_SESSION_SECS);
    'session: loop {
        let wait = Duration::from_secs(IDLE_SECS)
            .min(deadline.saturating_duration_since(tokio::time::Instant::now()));
        if wait.is_zero() {
            break;
        }
        let msg = match tokio::time::timeout(wait, socket.recv()).await {
            Ok(Some(Ok(m))) => m,
            _ => break,
        };
        let bytes = match msg {
            Message::Binary(b) => b,
            Message::Close(_) => break,
            Message::Ping(_) | Message::Pong(_) => continue,
            Message::Text(_) => break,
        };
        let Some((header, payload)) = mux::parse_frame(&bytes) else {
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
        for message in messages {
            let reply = match decode(&message) {
                Ok(Request::Msg {
                    request_id,
                    command,
                }) => encode_msg(request_id, &session.handle(command).await),
                Ok(Request::Query {
                    request_id,
                    db,
                    mut command,
                }) => {
                    command.insert("$db", db);
                    encode_reply(request_id, &session.handle(command).await)
                }
                Err(e) => {
                    let _ = socket
                        .send(Message::Binary(mux::error_frame(header.port, &e.0).into()))
                        .await;
                    streams.close(header.port);
                    continue 'session;
                }
            };
            if socket
                .send(Message::Binary(mux::data_frame(header.port, &reply).into()))
                .await
                .is_err()
            {
                break 'session;
            }
        }
    }
    session.close().await;
    let _ = socket.send(Message::Close(None)).await;
}
