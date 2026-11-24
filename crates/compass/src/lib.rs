// SPDX-License-Identifier: SSPL-1.0
//! MongoDB Compass Online, server half. A limited version, behind the `FEATURE_COMPASS` flag.
//!
//! `GET /api/v1/compass/ws` upgrades to a WebSocket that tunnels MongoDB wire-protocol connections, in the framing the
//! Compass web client uses (see `mux.rs`). The browser never talks to MongoDB: each command is decoded, cleared by the same
//! rules as the playground (see `filter.rs`), run by this process against a throwaway per-session database, and the reply is
//! sent back. The connection string stays on the server.
//!
//! A page refresh does not reset the sandbox: the page sends a random token (`?session=`, kept in the tab's session storage),
//! and when the connection drops the session is parked for two minutes instead of dropped, so the reconnecting page picks it
//! up again with its data and its clocks. Pressing Reset (a `reset` frame) or a session that goes idle or reaches its time
//! limit drops it for good. See `docs/adr/0001-compass-licensing.md` for the licensing of this crate.

mod filter;
#[cfg(test)]
mod fuzz_tests;
mod mux;
mod session;
mod wire;

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Query, State,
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
use tokio::{
    sync::{oneshot, Semaphore},
    time::Instant,
};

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
/// After the connection drops (a page refresh, a network blip) the session waits this long for its page to come back.
pub const GRACE_SECS: u64 = 120;
/// The three clocks of a sandbox session. The defaults are the constants above; the API can shorten them (for tests, with
/// `COMPASS_IDLE_SECS`, `COMPASS_MAX_SESSION_SECS` and `COMPASS_GRACE_SECS`) so expiry can be exercised in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timers {
    /// Closed after this long with no real command.
    pub idle: Duration,
    /// Closed this long after it started, whatever happens.
    pub max: Duration,
    /// How long a dropped connection's session waits for its page to come back.
    pub grace: Duration,
}

impl Default for Timers {
    fn default() -> Self {
        Self {
            idle: Duration::from_secs(IDLE_SECS),
            max: Duration::from_secs(MAX_SESSION_SECS),
            grace: Duration::from_secs(GRACE_SECS),
        }
    }
}

/// Sessions waiting for their page at once; past this a dropped connection ends its session straight away.
pub const MAX_PARKED: usize = 100;

/// Builds the part of a stats event that comes from the request (client kind, rotating session id, salted address hash,
/// country; never the address). The API supplies it, so these stats follow the same privacy rules as the rest.
pub type EventBase = Arc<dyn Fn(&HeaderMap) -> Event + Send + Sync>;

/// A sandbox session: the database, the clocks and the usage counts. It outlives a single connection.
struct Live {
    session: Session,
    started: Instant,
    deadline: Instant,
    idle_deadline: Instant,
    /// From the first connection's request (client kind, rotating id, salted hash, country).
    base: Event,
    /// How long a real command keeps the session open.
    idle: Duration,
}

impl Live {
    fn new(client: Client, limits: Limits, base: Event, timers: Timers) -> Self {
        let now = Instant::now();
        Self {
            session: Session::new(client, limits),
            started: now,
            deadline: now + timers.max,
            idle_deadline: now + timers.idle,
            base,
            idle: timers.idle,
        }
    }

    /// Past its time limit or idle limit (checked when a page comes back to a parked session).
    fn expired(&self) -> bool {
        let now = Instant::now();
        now >= self.deadline || now >= self.idle_deadline
    }
}

enum Slot {
    /// A connection is using the session; sending on this makes it let go (a newer page took over).
    Active(oneshot::Sender<()>),
    Parked {
        live: Box<Live>,
        generation: u64,
    },
}

pub struct Compass {
    client: Client,
    limits: Limits,
    slots: Arc<Semaphore>,
    stats: Stats,
    base: EventBase,
    timers: Timers,
    sessions: Mutex<HashMap<String, Slot>>,
    generation: AtomicU64,
}

impl Compass {
    /// `client` should use a database user of its own (`MONGODB_COMPASS_URI`); it is never exposed to browsers.
    pub fn new(
        client: Client,
        limits: Limits,
        stats: Stats,
        base: EventBase,
        timers: Timers,
    ) -> Arc<Self> {
        Arc::new(Self {
            client,
            limits,
            slots: Arc::new(Semaphore::new(MAX_SESSIONS)),
            stats,
            base,
            timers,
            sessions: Mutex::new(HashMap::new()),
            generation: AtomicU64::new(0),
        })
    }

    fn parked_count(&self) -> usize {
        let map = self.sessions.lock().unwrap();
        map.values()
            .filter(|s| matches!(s, Slot::Parked { .. }))
            .count()
    }

    /// The parked session for `token`, if its page is coming back. If another connection still holds it (a refresh that
    /// beat the old connection's close), ask that one to let go and wait briefly for it to park.
    async fn take(&self, token: &str) -> Option<Box<Live>> {
        let mut kicked = false;
        for _ in 0..30 {
            let kick = {
                let mut map = self.sessions.lock().unwrap();
                match map.remove(token) {
                    Some(Slot::Parked { live, .. }) => return Some(live),
                    Some(Slot::Active(kick)) => Some(kick),
                    None if kicked => None,
                    None => return None,
                }
            };
            if let Some(kick) = kick {
                let _ = kick.send(());
                kicked = true;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        None
    }

    fn register(&self, token: &str) -> oneshot::Receiver<()> {
        let (tx, rx) = oneshot::channel();
        self.sessions
            .lock()
            .unwrap()
            .insert(token.to_string(), Slot::Active(tx));
        rx
    }

    /// Keep the session for its page to come back, and drop it for good if it does not.
    fn park(self: &Arc<Self>, token: String, live: Box<Live>) {
        let generation = self.generation.fetch_add(1, Ordering::Relaxed);
        self.sessions
            .lock()
            .unwrap()
            .insert(token.clone(), Slot::Parked { live, generation });
        let c = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(c.timers.grace).await;
            let live = {
                let mut map = c.sessions.lock().unwrap();
                match map.get(&token) {
                    Some(Slot::Parked { generation: g, .. }) if *g == generation => {
                        match map.remove(&token) {
                            Some(Slot::Parked { live, .. }) => Some(live),
                            _ => None,
                        }
                    }
                    _ => None,
                }
            };
            if let Some(live) = live {
                c.finish(*live, "expired").await;
            }
        });
    }

    /// The session is over for good: record its summary and drop its database.
    async fn finish(&self, live: Live, reason: &str) {
        // One summary per session: how long, how many real commands, why it ended, refusals by kind. Counts only: no query
        // text, no documents (see playground_core::stats).
        let (cmds, refused) = live.session.usage();
        let mut detail = mongodb::bson::Document::new();
        for (kind, n) in refused {
            detail.insert(*kind, *n);
        }
        self.stats.record(Event {
            kind: "compass_session".into(),
            ok: true,
            dur_ms: Some(live.started.elapsed().as_millis() as i64),
            err_code: Some(reason.into()),
            cmds: Some(cmds),
            detail: Some(detail).filter(|d| !d.is_empty()),
            ..live.base.clone()
        });
        live.session.close().await;
    }
}

/// The route `/compass/ws`, for merging into the router that is nested under `/api/v1` (so it serves `WS_PATH`).
pub fn router<S: Clone + Send + Sync + 'static>(compass: Arc<Compass>) -> Router<S> {
    Router::new().route("/compass/ws", get(upgrade).with_state(compass))
}

/// The kick channel of a connection that has no session token: nothing will ever send on it, so the sender is kept alive
/// by the caller for as long as the connection lasts.
fn unregistered_kick() -> (oneshot::Sender<()>, oneshot::Receiver<()>) {
    oneshot::channel()
}

/// A token is random and made by the page: letters, digits and dashes, at least 16 long.
fn valid_token(t: &str) -> bool {
    (16..=64).contains(&t.len()) && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

async fn upgrade(
    State(c): State<Arc<Compass>>,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    // `probe`: the page's own connection check. It is not a sandbox session, so it is neither kept nor counted.
    let probe = params.contains_key("probe");
    let token = params.get("session").filter(|t| valid_token(t)).cloned();
    let base = (c.base)(&headers);
    let Ok(permit) = c.slots.clone().try_acquire_owned() else {
        if !probe {
            c.stats.record(Event {
                kind: "compass_busy".into(),
                ok: false,
                err_code: Some("busy".into()),
                ..base
            });
        }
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
            // A page coming back (a refresh) picks its session up again, unless it ran out of time while it was away.
            let mut live = None;
            if let Some(t) = &token {
                if let Some(parked) = c.take(t).await {
                    if parked.expired() {
                        c.finish(*parked, "expired").await;
                    } else {
                        c.stats.record(Event {
                            kind: "compass_session_resume".into(),
                            ok: true,
                            ..base.clone()
                        });
                        live = Some(parked);
                    }
                }
            }
            let mut live = match live {
                Some(l) => l,
                None => {
                    if !probe {
                        c.stats.record(Event {
                            kind: "compass_session_start".into(),
                            ok: true,
                            ..base.clone()
                        });
                    }
                    Box::new(Live::new(
                        c.client.clone(),
                        c.limits.clone(),
                        base,
                        c.timers,
                    ))
                }
            };
            // A connection with no token is never taken over, but its kick channel must stay open: a dropped sender makes
            // the receiver ready at once, which would read as "kicked" and close the connection straight away.
            let (kick_guard, kick) = match &token {
                Some(t) => (None, c.register(t)),
                None => {
                    let (tx, rx) = unregistered_kick();
                    (Some(tx), rx)
                }
            };
            let reason = serve(socket, &mut live, max, kick).await;
            drop(kick_guard);
            // A dropped connection (refresh, network blip) keeps the session for its page; everything else ends it.
            let keep = token
                .as_ref()
                .filter(|_| matches!(reason, "closed" | "kicked") && c.parked_count() < MAX_PARKED);
            match keep {
                Some(t) => c.park(t.clone(), live),
                None => {
                    if let Some(t) = &token {
                        let mut map = c.sessions.lock().unwrap();
                        if matches!(map.get(t), Some(Slot::Active(_))) {
                            map.remove(t);
                        }
                    }
                    if probe {
                        live.session.close().await;
                    } else {
                        c.finish(*live, reason).await;
                    }
                }
            }
            drop(permit);
        })
}

/// Answer the Compass client until it leaves, goes idle, asks for a reset, is replaced by a newer page, or the session
/// reaches its time limit. Frames are the tunnel framing in `mux.rs`; the streams inside carry MongoDB wire messages. The
/// client is told the time left (`mux::session_frame`) at the start, after every real command, and when the session ends.
/// The session's database is not dropped here: the caller decides whether the session is kept or ends.
async fn serve(
    mut socket: WebSocket,
    live: &mut Live,
    max_message: usize,
    mut kick: oneshot::Receiver<()>,
) -> &'static str {
    let mut streams = mux::Streams::new(max_message);
    let left = |t: Instant| t.saturating_duration_since(Instant::now()).as_millis() as i64;
    let ended: &'static str;

    let hello = mux::session_frame(left(live.deadline), left(live.idle_deadline), None);
    let _ = socket.send(Message::Binary(hello.into())).await;

    'session: loop {
        let until = live.deadline.min(live.idle_deadline);
        let wait = until.saturating_duration_since(Instant::now());
        if wait.is_zero() {
            ended = if live.idle_deadline <= live.deadline {
                "idle"
            } else {
                "limit"
            };
            break;
        }
        let msg = tokio::select! {
            _ = &mut kick => {
                ended = "kicked";
                break;
            }
            r = tokio::time::timeout(wait, socket.recv()) => match r {
                Ok(Some(Ok(m))) => m,
                Ok(_) => {
                    ended = "closed";
                    break;
                }
                Err(_) => continue, // a deadline passed: the check at the top of the loop ends the session
            }
        };
        let bytes = match msg {
            Message::Binary(b) => b,
            Message::Close(_) | Message::Text(_) => {
                ended = "closed";
                break;
            }
            Message::Ping(_) | Message::Pong(_) => continue,
        };
        let Some((header, payload)) = mux::parse_frame(&bytes) else {
            ended = "closed";
            break; // not our framing: nothing sensible to answer on
        };
        if header.reset {
            ended = "reset";
            break;
        }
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
                    (
                        encode_msg(request_id, &live.session.handle(command).await),
                        name,
                    )
                }
                Ok(Request::Query {
                    request_id,
                    db,
                    mut command,
                }) => {
                    let name = command.keys().next().cloned().unwrap_or_default();
                    command.insert("$db", db);
                    (
                        encode_reply(request_id, &live.session.handle(command).await),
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
            live.idle_deadline = Instant::now() + live.idle;
            let tick = mux::session_frame(left(live.deadline), left(live.idle_deadline), None);
            if socket.send(Message::Binary(tick.into())).await.is_err() {
                ended = "closed";
                break;
            }
        }
    }
    if matches!(ended, "idle" | "limit") {
        let last = mux::session_frame(0, 0, Some(ended));
        let _ = socket.send(Message::Binary(last.into())).await;
    }
    let _ = socket.send(Message::Close(None)).await;
    ended
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::oneshot::error::TryRecvError;

    #[test]
    fn a_connection_without_a_token_is_not_kicked_while_its_sender_lives() {
        let (tx, mut rx) = unregistered_kick();
        assert_eq!(
            rx.try_recv(),
            Err(TryRecvError::Empty),
            "a live sender means nobody has kicked it"
        );
        drop(tx);
        // this is what the bug looked like: a dropped sender makes the receiver ready (so `serve` saw a "kick")
        assert_eq!(rx.try_recv(), Err(TryRecvError::Closed));
    }

    #[test]
    fn the_default_clocks_are_five_minutes_idle_thirty_in_all_and_two_to_come_back() {
        let t = Timers::default();
        assert_eq!(
            (t.idle.as_secs(), t.max.as_secs(), t.grace.as_secs()),
            (300, 1800, 120)
        );
    }

    #[test]
    fn tokens_are_16_to_64_letters_digits_and_dashes() {
        assert!(valid_token("eba8d6a1-b0a5-498a-a843-eddbdb8c478b"));
        assert!(!valid_token("short"));
        assert!(!valid_token(&"a".repeat(65)));
        assert!(!valid_token("has space has space has space"));
        assert!(!valid_token("../../etc/passwd-padding-padding"));
    }
}
