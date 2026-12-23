//! Vesper Relay — self-hosted WebSocket relay for the extended remote channel.
//!
//! Rooms are keyed by `{jellyfin_server_id}:{user_id}`. Clients prove room
//! membership with their Jellyfin access token; the relay checks `/Users/Me`
//! against the client's Jellyfin server and never stores the token.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{State, WebSocketUpgrade};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio::time::timeout;
use vesper_remote::{
    ClientMessage, HelloTicket, PeerState, PeerSummary, ServerMessage, PROTOCOL_VERSION,
};

#[derive(Clone)]
pub enum Verifier {
    /// For local development and tests only.
    AllowAll,
    Jellyfin(reqwest::Client),
}

#[derive(Clone)]
pub struct RelayState {
    inner: Arc<tokio::sync::Mutex<RelayInner>>,
    verifier: Verifier,
}

#[derive(Default)]
struct RelayInner {
    rooms: HashMap<String, Room>,
}

#[derive(Default)]
struct Room {
    peers: HashMap<String, Peer>,
    pending: HashMap<String, Pending>,
}

struct Peer {
    summary: PeerSummary,
    tx: mpsc::UnboundedSender<ServerMessage>,
    state: Option<PeerState>,
}

struct Pending {
    from: String,
    to: String,
    command_label: String,
}

impl RelayState {
    pub fn new(verifier: Verifier) -> Self {
        Self {
            inner: Arc::new(tokio::sync::Mutex::new(RelayInner::default())),
            verifier,
        }
    }

    pub fn router(self) -> Router {
        Router::new()
            .route("/health", get(health))
            .route("/ws", get(ws_handler))
            .with_state(self)
    }

    async fn verify_ticket(
        &self,
        room: &str,
        peer_id: &str,
        ticket: &HelloTicket,
    ) -> Result<(), String> {
        if ticket.server_url.len() > 2048 || ticket.access_token.len() > 8192 {
            return Err("ticket is too large".into());
        }
        let Some((_server_id, user_id)) = room.split_once(':') else {
            return Err("room must look like serverId:userId".into());
        };
        if user_id.is_empty() {
            return Err("room has no user id".into());
        }
        match &self.verifier {
            Verifier::AllowAll => {
                let _ = (peer_id, ticket);
                Ok(())
            }
            Verifier::Jellyfin(http) => {
                let base = ticket.server_url.trim_end_matches('/');
                if !(base.starts_with("http://") || base.starts_with("https://")) {
                    return Err("server_url must use http or https".into());
                }
                let header = format!(
                    "MediaBrowser Client=\"Vesper-Relay\", Device=\"Relay\", DeviceId=\"vesper-relay\", Version=\"{PROTOCOL_VERSION}\", Token=\"{}\"",
                    ticket.access_token.replace(['"', '\\', '\r', '\n'], " ")
                );
                let response = http
                    .get(format!("{base}/Users/Me"))
                    .header("Authorization", header)
                    .send()
                    .await
                    .map_err(|e| format!("cannot reach Jellyfin: {e}"))?;
                if !response.status().is_success() {
                    return Err("Jellyfin rejected the access token".into());
                }
                let user: Value = response
                    .json()
                    .await
                    .map_err(|e| format!("bad Jellyfin response: {e}"))?;
                let actual_id = user.get("Id").and_then(|v| v.as_str()).unwrap_or("");
                if actual_id != user_id {
                    return Err("access token belongs to another user".into());
                }
                Ok(())
            }
        }
    }
}

async fn health(State(state): State<RelayState>) -> Json<Value> {
    let inner = state.inner.lock().await;
    let peers: usize = inner.rooms.values().map(|r| r.peers.len()).sum();
    Json(json!({
        "ok": true,
        "service": "vesper-relay",
        "protocol": PROTOCOL_VERSION,
        "rooms": inner.rooms.len(),
        "peers": peers,
    }))
}

async fn ws_handler(ws: WebSocketUpgrade, State(state): State<RelayState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, state))
}

async fn send_json(
    sink: &mut futures_util::stream::SplitSink<WebSocket, Message>,
    message: &ServerMessage,
) -> bool {
    match serde_json::to_string(message) {
        Ok(text) => sink.send(Message::Text(text.into())).await.is_ok(),
        Err(_) => false,
    }
}

async fn handle_socket(socket: WebSocket, state: RelayState) {
    let (mut sink, mut stream) = socket.split();

    // --- handshake -----------------------------------------------------------
    let hello = match read_hello_with_ticket(&mut stream).await {
        Ok(v) => v,
        Err(message) => {
            let _ = send_json(&mut sink, &ServerMessage::Error { message }).await;
            return;
        }
    };
    if let Err(message) = state
        .verify_ticket(&hello.room, &hello.peer_id, &hello.ticket)
        .await
    {
        let _ = send_json(&mut sink, &ServerMessage::Error { message }).await;
        return;
    }

    let (tx, mut rx) = mpsc::unbounded_channel::<ServerMessage>();
    let (welcome, existing_states, other_txs) = {
        let mut inner = state.inner.lock().await;
        let room = inner.rooms.entry(hello.room.clone()).or_default();
        if room.peers.contains_key(&hello.peer_id) {
            let _ = send_json(
                &mut sink,
                &ServerMessage::Error {
                    message: "peer_id is already connected".into(),
                },
            )
            .await;
            return;
        }
        let peers: Vec<PeerSummary> = room.peers.values().map(|p| p.summary.clone()).collect();
        let states: Vec<PeerState> = room
            .peers
            .values()
            .filter_map(|p| p.state.clone())
            .collect();
        let other_txs: Vec<mpsc::UnboundedSender<ServerMessage>> =
            room.peers.values().map(|p| p.tx.clone()).collect();
        room.peers.insert(
            hello.peer_id.clone(),
            Peer {
                summary: hello.summary.clone(),
                tx: tx.clone(),
                state: None,
            },
        );
        (
            ServerMessage::Welcome {
                protocol: PROTOCOL_VERSION,
                room: hello.room.clone(),
                peers,
            },
            states,
            other_txs,
        )
    };

    if !send_json(&mut sink, &welcome).await {
        cleanup(&state, &hello).await;
        return;
    }
    for peer_state in existing_states {
        if !send_json(&mut sink, &ServerMessage::State { state: peer_state }).await {
            cleanup(&state, &hello).await;
            return;
        }
    }
    let joined = ServerMessage::PeerJoined {
        peer: hello.summary.clone(),
    };
    for other in &other_txs {
        let _ = other.send(joined.clone());
    }

    // --- pump -----------------------------------------------------------------
    loop {
        tokio::select! {
            outgoing = rx.recv() => {
                match outgoing {
                    Some(message) => {
                        if !send_json(&mut sink, &message).await {
                            break;
                        }
                    }
                    None => break,
                }
            }
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let Ok(message) = serde_json::from_str::<ClientMessage>(text.as_str()) else {
                            continue;
                        };
                        if !handle_client_message(&state, &hello, message).await {
                            let _ = send_json(
                                &mut sink,
                                &ServerMessage::Error {
                                    message: "protocol error".into(),
                                },
                            )
                            .await;
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(_)) => {}
                }
            }
        }
    }

    cleanup(&state, &hello).await;
}

/// Handshake needs the ticket too; this is a thin wrapper that parses Hello fully.
async fn read_hello_with_ticket(
    stream: &mut futures_util::stream::SplitStream<WebSocket>,
) -> Result<FullHello, String> {
    let deadline = Duration::from_secs(10);
    let started = tokio::time::Instant::now();
    loop {
        let remaining = deadline.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return Err("hello timeout".into());
        }
        match timeout(remaining, stream.next()).await {
            Err(_) => return Err("hello timeout".into()),
            Ok(None) | Ok(Some(Ok(Message::Close(_)))) => return Err("closed before hello".into()),
            Ok(Some(Err(e))) => return Err(format!("websocket error: {e}")),
            Ok(Some(Ok(Message::Text(text)))) => {
                let message: ClientMessage =
                    serde_json::from_str(text.as_str()).map_err(|e| format!("bad message: {e}"))?;
                match message {
                    ClientMessage::Hello {
                        protocol,
                        room,
                        peer_id,
                        device_name,
                        platform,
                        ticket,
                    } => {
                        if protocol != PROTOCOL_VERSION {
                            return Err(format!(
                                "unsupported protocol {protocol}, expected {PROTOCOL_VERSION}"
                            ));
                        }
                        if peer_id.trim().is_empty() || peer_id.len() > 128 {
                            return Err("invalid peer_id".into());
                        }
                        if room.trim().is_empty() || room.len() > 256 {
                            return Err("invalid room".into());
                        }
                        let device_name = if device_name.trim().is_empty() {
                            "Vesper".to_string()
                        } else {
                            device_name.chars().take(80).collect()
                        };
                        return Ok(FullHello {
                            room,
                            peer_id: peer_id.clone(),
                            summary: PeerSummary {
                                peer_id,
                                device_name,
                                platform: platform.chars().take(24).collect(),
                            },
                            ticket,
                        });
                    }
                    ClientMessage::Ping { nonce: _ } => continue,
                    _ => return Err("expected hello first".into()),
                }
            }
            Ok(Some(Ok(_))) => {}
        }
    }
}

struct FullHello {
    room: String,
    peer_id: String,
    summary: PeerSummary,
    ticket: HelloTicket,
}

struct HelloContext {
    room: String,
    peer_id: String,
}

impl From<&FullHello> for HelloContext {
    fn from(value: &FullHello) -> Self {
        Self {
            room: value.room.clone(),
            peer_id: value.peer_id.clone(),
        }
    }
}

/// Returns false when the connection should be closed due to a protocol violation.
async fn handle_client_message(state: &RelayState, hello: &FullHello, message: ClientMessage) -> bool {
    match message {
        ClientMessage::Hello { .. } => false,
        ClientMessage::Ping { nonce } => {
            let mut inner = state.inner.lock().await;
            if let Some(peer) = inner
                .rooms
                .get_mut(&hello.room)
                .and_then(|r| r.peers.get(&hello.peer_id))
            {
                let _ = peer.tx.send(ServerMessage::Pong { nonce });
            }
            true
        }
        ClientMessage::Command { id, to, command } => {
            let mut inner = state.inner.lock().await;
            let Some(room) = inner.rooms.get_mut(&hello.room) else {
                return true;
            };
            let from = hello.peer_id.clone();
            let label = command.label().to_string();
            if to == from {
                if let Some(peer) = room.peers.get(&from) {
                    let _ = peer.tx.send(ServerMessage::Ack {
                        id,
                        to: from.clone(),
                        ok: false,
                        error: Some("cannot send a command to yourself".into()),
                    });
                }
                return true;
            }
            match room.peers.get(&to) {
                Some(target) => {
                    let delivered = target
                        .tx
                        .send(ServerMessage::Command {
                            id: id.clone(),
                            from: from.clone(),
                            command,
                        })
                        .is_ok();
                    if delivered {
                        room.pending.insert(
                            id,
                            Pending {
                                from,
                                to,
                                command_label: label,
                            },
                        );
                    } else if let Some(origin) = room.peers.get(&from) {
                        let _ = origin.tx.send(ServerMessage::Ack {
                            id,
                            to: to.clone(),
                            ok: false,
                            error: Some("peer is offline".into()),
                        });
                    }
                }
                None => {
                    if let Some(peer) = room.peers.get(&from) {
                        let _ = peer.tx.send(ServerMessage::Ack {
                            id,
                            to: from.clone(),
                            ok: false,
                            error: Some("peer is offline".into()),
                        });
                    }
                }
            }
            true
        }
        ClientMessage::Ack { id, ok, error } => {
            let mut inner = state.inner.lock().await;
            if let Some(room) = inner.rooms.get_mut(&hello.room) {
                if let Some(pending) = room.pending.remove(&id) {
                    // Only the addressed peer may resolve a pending command.
                    if pending.to == hello.peer_id {
                        if let Some(origin) = room.peers.get(&pending.from) {
                            let _ = origin.tx.send(ServerMessage::Ack {
                                id,
                                to: hello.peer_id.clone(),
                                ok,
                                error,
                            });
                        }
                    } else {
                        // Put it back: wrong peer tried to ack someone else's command.
                        room.pending.insert(
                            id,
                            Pending {
                                from: pending.from,
                                to: pending.to,
                                command_label: pending.command_label,
                            },
                        );
                    }
                }
            }
            true
        }
        ClientMessage::State { state: mut peer_state } => {
            let mut inner = state.inner.lock().await;
            let Some(room) = inner.rooms.get_mut(&hello.room) else {
                return true;
            };
            // The sender cannot spoof another peer's identity.
            peer_state.peer_id = hello.peer_id.clone();
            peer_state.device_name = hello.summary.device_name.clone();
            peer_state.platform = hello.summary.platform.clone();
            let others: Vec<mpsc::UnboundedSender<ServerMessage>> = room
                .peers
                .iter()
                .filter(|(id, _)| *id != &hello.peer_id)
                .map(|(_, p)| p.tx.clone())
                .collect();
            if let Some(peer) = room.peers.get_mut(&hello.peer_id) {
                peer.state = Some(peer_state.clone());
            }
            for tx in others {
                let _ = tx.send(ServerMessage::State {
                    state: peer_state.clone(),
                });
            }
            true
        }
    }
}

async fn cleanup(state: &RelayState, hello: &FullHello) {
    let ctx = HelloContext::from(hello);
    let notifications: Vec<(mpsc::UnboundedSender<ServerMessage>, ServerMessage)> = {
        let mut inner = state.inner.lock().await;
        let Some(room) = inner.rooms.get_mut(&ctx.room) else {
            return;
        };
        room.peers.remove(&ctx.peer_id);
        let mut notifications = Vec::new();
        let stale_ids: Vec<String> = room
            .pending
            .iter()
            .filter(|(_, p)| p.to == ctx.peer_id || p.from == ctx.peer_id)
            .map(|(id, _)| id.clone())
            .collect();
        for id in stale_ids {
            if let Some(pending) = room.pending.remove(&id) {
                if pending.to == ctx.peer_id {
                    if let Some(origin) = room.peers.get(&pending.from) {
                        notifications.push((
                            origin.tx.clone(),
                            ServerMessage::Ack {
                                id,
                                to: ctx.peer_id.clone(),
                                ok: false,
                                error: Some(format!(
                                    "peer disconnected before answering ({})",
                                    pending.command_label
                                )),
                            },
                        ));
                    }
                }
            }
        }
        let left = ServerMessage::PeerLeft {
            peer_id: ctx.peer_id.clone(),
        };
        for peer in room.peers.values() {
            let _ = peer.tx.send(left.clone());
        }
        if room.peers.is_empty() {
            inner.rooms.remove(&ctx.room);
        }
        notifications
    };
    for (tx, message) in notifications {
        let _ = tx.send(message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;
    use vesper_remote::{connect_relay, HelloTicket, RelaySession, RemoteCommand};

    async fn spawn_relay(verifier: Verifier) -> String {
        let app = RelayState::new(verifier).router();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("ws://{addr}/ws")
    }

    fn peer(name: &str) -> PeerSummary {
        PeerSummary {
            peer_id: name.into(),
            device_name: format!("Vesper · macOS · {name}"),
            platform: "macos".into(),
        }
    }

    fn ticket() -> HelloTicket {
        HelloTicket {
            server_url: "http://localhost:8096".into(),
            access_token: "token".into(),
        }
    }

    async fn next(conn: &mut RelaySession) -> ServerMessage {
        tokio::time::timeout(Duration::from_secs(3), conn.incoming.recv())
            .await
            .expect("timed out waiting for relay message")
            .expect("relay channel closed")
    }

    #[tokio::test]
    async fn two_peers_command_ack_state_and_presence() {
        let url = spawn_relay(Verifier::AllowAll).await;
        let room = "server:user".to_string();

        let mut a = connect_relay(&url, room.clone(), peer("aaaa"), ticket())
            .await
            .unwrap();
        match next(&mut a).await {
            ServerMessage::Welcome { peers, .. } => assert!(peers.is_empty()),
            other => panic!("unexpected {other:?}"),
        }

        let mut b = connect_relay(&url, room.clone(), peer("bbbb"), ticket())
            .await
            .unwrap();
        match next(&mut b).await {
            ServerMessage::Welcome { peers, .. } => {
                assert_eq!(peers.len(), 1);
                assert_eq!(peers[0].peer_id, "aaaa");
            }
            other => panic!("unexpected {other:?}"),
        }
        match next(&mut a).await {
            ServerMessage::PeerJoined { peer } => assert_eq!(peer.peer_id, "bbbb"),
            other => panic!("unexpected {other:?}"),
        }

        // A sends an extended command to B.
        let cmd_id = a
            .handle
            .send_command("bbbb", RemoteCommand::SetVolume { volume: 42 })
            .unwrap();
        match next(&mut b).await {
            ServerMessage::Command {
                id,
                from,
                command,
            } => {
                assert_eq!(id, cmd_id);
                assert_eq!(from, "aaaa");
                assert_eq!(command, RemoteCommand::SetVolume { volume: 42 });
            }
            other => panic!("unexpected {other:?}"),
        }
        // B acks, A receives the ack.
        b.handle.send_ack(&cmd_id, true, None).unwrap();
        match next(&mut a).await {
            ServerMessage::Ack {
                id,
                to,
                ok,
                error,
            } => {
                assert_eq!(id, cmd_id);
                assert_eq!(to, "bbbb");
                assert!(ok);
                assert!(error.is_none());
            }
            other => panic!("unexpected {other:?}"),
        }

        // B broadcasts state; A receives it, B does not get an echo.
        let state = PeerState {
            volume: 42,
            ..Default::default()
        };
        b.handle.send_state(state.clone()).unwrap();
        match next(&mut a).await {
            ServerMessage::State { state: received } => {
                assert_eq!(received.peer_id, "bbbb");
                assert_eq!(received.volume, 42);
                assert_eq!(received.device_name, "Vesper · macOS · bbbb");
            }
            other => panic!("unexpected {other:?}"),
        }

        // Ping -> Pong.
        a.handle.send_ping(7).unwrap();
        match next(&mut a).await {
            ServerMessage::Pong { nonce } => assert_eq!(nonce, 7),
            other => panic!("unexpected {other:?}"),
        }

        // B disconnects -> A sees PeerLeft.
        drop(b);
        match next(&mut a).await {
            ServerMessage::PeerLeft { peer_id } => assert_eq!(peer_id, "bbbb"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[tokio::test]
    async fn command_to_unknown_peer_is_rejected_and_disconnect_resolves_pending() {
        let url = spawn_relay(Verifier::AllowAll).await;
        let mut a = connect_relay(&url, "s:u".into(), peer("aaaa"), ticket())
            .await
            .unwrap();
        let _ = next(&mut a).await;

        let id = a
            .handle
            .send_command("ghost", RemoteCommand::Pause)
            .unwrap();
        match next(&mut a).await {
            ServerMessage::Ack { id: ack_id, ok, error, .. } => {
                assert_eq!(ack_id, id);
                assert!(!ok);
                assert!(error.unwrap().contains("offline"));
            }
            other => panic!("unexpected {other:?}"),
        }

        // Self-targeting is rejected too.
        let _self_cmd = a
            .handle
            .send_command("aaaa", RemoteCommand::Pause)
            .unwrap();
        match next(&mut a).await {
            ServerMessage::Ack { ok, error, .. } => {
                assert!(!ok);
                assert!(error.unwrap().contains("yourself"));
            }
            other => panic!("unexpected {other:?}"),
        }

        // B connects, receives a command, then drops without acking.
        let mut b = connect_relay(&url, "s:u".into(), peer("bbbb"), ticket())
            .await
            .unwrap();
        let _ = next(&mut b).await;
        let _ = next(&mut a).await; // PeerJoined
        let id = a
            .handle
            .send_command("bbbb", RemoteCommand::TogglePause)
            .unwrap();
        assert!(matches!(next(&mut b).await, ServerMessage::Command { .. }));
        drop(b);
        let mut saw_failed_ack = false;
        for _ in 0..3 {
            match next(&mut a).await {
                ServerMessage::Ack { id: ack_id, ok, error, .. } if ack_id == id => {
                    assert!(!ok);
                    assert!(error.unwrap().contains("disconnected"));
                    saw_failed_ack = true;
                    break;
                }
                ServerMessage::PeerLeft { .. } => continue,
                other => panic!("unexpected {other:?}"),
            }
        }
        assert!(saw_failed_ack);
    }

    #[tokio::test]
    async fn jellyfin_token_is_verified_against_users_me() {
        // Mock Jellyfin server.
        let mock = Router::new().route(
            "/Users/Me",
            get(|headers: axum::http::HeaderMap| async move {
                let auth = headers
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                if auth.contains("Token=\"good-token\"") {
                    Json(json!({"Id": "user-1", "Name": "alex"})).into_response()
                } else {
                    (
                        axum::http::StatusCode::UNAUTHORIZED,
                        Json(json!({"message": "Unauthorized"})),
                    )
                        .into_response()
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, mock).await;
        });
        let jf_url = format!("http://{addr}");

        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let url = spawn_relay(Verifier::Jellyfin(http)).await;

        // Valid token + matching user.
        let ok_ticket = HelloTicket {
            server_url: jf_url.clone(),
            access_token: "good-token".into(),
        };
        let conn = connect_relay(&url, "srv:user-1".into(), peer("aaaa"), ok_ticket.clone()).await;
        assert!(conn.is_ok(), "valid ticket should connect: {:?}", conn.err().map(|e| e.to_string()));

        // Bad token.
        let bad = HelloTicket {
            server_url: jf_url.clone(),
            access_token: "bad-token".into(),
        };
        let err = connect_relay(&url, "srv:user-1".into(), peer("bbbb"), bad)
            .await
            .err()
            .expect("bad token must fail");
        assert!(err.to_string().contains("rejected"), "{err}");

        // Token belongs to another user than the room says.
        let err = connect_relay(&url, "srv:user-2".into(), peer("cccc"), ok_ticket)
            .await
            .err()
            .expect("user mismatch must fail");
        assert!(err.to_string().contains("another user"), "{err}");
    }
}
