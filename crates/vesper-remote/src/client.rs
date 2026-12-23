//! Client-side connection to a Vesper Relay (extended remote channel).

use std::sync::atomic::{AtomicU64, Ordering};

use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use vesper_core::{Result, VesperError};

use crate::{
    ClientMessage, HelloTicket, PeerSummary, PeerState, RemoteCommand, ServerMessage,
    PROTOCOL_VERSION,
};

static COMMAND_SEQ: AtomicU64 = AtomicU64::new(1);

/// Cheap cloneable handle used by the app to talk to the relay.
#[derive(Clone)]
pub struct RelayHandle {
    outgoing: mpsc::UnboundedSender<ClientMessage>,
}

impl RelayHandle {
    fn send(&self, message: ClientMessage) -> Result<()> {
        self.outgoing
            .send(message)
            .map_err(|_| VesperError::Remote("relay connection is closed".into()))
    }

    /// Send an extended command to a peer; returns the command id used for the ack.
    pub fn send_command(&self, to: &str, command: RemoteCommand) -> Result<String> {
        let seq = COMMAND_SEQ.fetch_add(1, Ordering::Relaxed);
        let id = format!("c{seq}-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        self.send(ClientMessage::Command {
            id: id.clone(),
            to: to.to_string(),
            command,
        })?;
        Ok(id)
    }

    pub fn send_state(&self, state: PeerState) -> Result<()> {
        self.send(ClientMessage::State { state })
    }

    pub fn send_ack(&self, id: &str, ok: bool, error: Option<String>) -> Result<()> {
        self.send(ClientMessage::Ack {
            id: id.to_string(),
            ok,
            error,
        })
    }

    pub fn send_ping(&self, nonce: u64) -> Result<()> {
        self.send(ClientMessage::Ping { nonce })
    }
}

/// An open relay session: a handle for outgoing messages and the incoming stream.
/// Dropping the handle and the receiver closes the WebSocket.
pub struct RelaySession {
    pub handle: RelayHandle,
    pub incoming: mpsc::UnboundedReceiver<ServerMessage>,
}

/// Connect to the relay and complete the Hello handshake.
///
/// Resolves once `Welcome` is received; later messages arrive on `incoming`.
pub async fn connect_relay(
    relay_url: &str,
    room: String,
    peer: PeerSummary,
    ticket: HelloTicket,
) -> Result<RelaySession> {
    let (mut ws, _) = tokio_tungstenite::connect_async(relay_url)
        .await
        .map_err(|e| VesperError::Remote(format!("cannot connect to relay: {e}")))?;
    let hello = ClientMessage::Hello {
        protocol: PROTOCOL_VERSION,
        room: room.clone(),
        peer_id: peer.peer_id.clone(),
        device_name: peer.device_name.clone(),
        platform: peer.platform.clone(),
        ticket,
    };
    ws.send(Message::Text(serde_json::to_string(&hello)?.into()))
        .await
        .map_err(|e| VesperError::Remote(format!("relay hello failed: {e}")))?;

    let (mut sink, mut stream) = ws.split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<ClientMessage>();
    let (in_tx, in_rx) = mpsc::unbounded_channel::<ServerMessage>();

    // Wait for Welcome / Error before starting the pump.
    let welcome_deadline = tokio::time::sleep(std::time::Duration::from_secs(8));
    tokio::pin!(welcome_deadline);
    let initial_peers: Vec<PeerSummary> = loop {
        tokio::select! {
            _ = &mut welcome_deadline => {
                return Err(VesperError::Remote("relay did not answer the hello in time".into()));
            }
            msg = stream.next() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        let parsed: ServerMessage = serde_json::from_str(text.as_str())
                            .map_err(|e| VesperError::Remote(format!("bad relay message: {e}")))?;
                        match parsed {
                            ServerMessage::Welcome { protocol, peers, .. } => {
                                if protocol != PROTOCOL_VERSION {
                                    return Err(VesperError::Remote(format!(
                                        "relay protocol {protocol} does not match {PROTOCOL_VERSION}"
                                    )));
                                }
                                break peers;
                            }
                            ServerMessage::Error { message } => {
                                return Err(VesperError::Remote(message));
                            }
                            _ => {}
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        return Err(VesperError::Remote("relay closed the connection".into()));
                    }
                    Some(Err(e)) => return Err(VesperError::Remote(format!("relay error: {e}"))),
                    _ => {}
                }
            }
        }
    };

    let handle = RelayHandle { outgoing: out_tx };
    // Deliver the Welcome (with peers) to the receiver immediately.
    let _ = in_tx.send(ServerMessage::Welcome {
        protocol: PROTOCOL_VERSION,
        room,
        peers: initial_peers,
    });

    let task = tokio::spawn(async move {
        loop {
            tokio::select! {
                out = out_rx.recv() => {
                    let Some(message) = out else { break };
                    match serde_json::to_string(&message) {
                        Ok(text) => {
                            if sink.send(Message::Text(text.into())).await.is_err() {
                                break;
                            }
                        }
                        Err(_) => continue,
                    }
                }
                incoming = stream.next() => {
                    match incoming {
                        Some(Ok(Message::Text(text))) => {
                            if let Ok(parsed) = serde_json::from_str::<ServerMessage>(text.as_str()) {
                                if in_tx.send(parsed).is_err() {
                                    break;
                                }
                            }
                        }
                        Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                        _ => {}
                    }
                }
            }
        }
    });

    drop(task);
    Ok(RelaySession {
        handle,
        incoming: in_rx,
    })
}
