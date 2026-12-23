//! Jellyfin WebSocket (`/socket`) client.
//!
//! Jellyfin pushes message objects `{ "MessageType": "...", "Data": {...} }`.
//! `ForceKeepAlive` is answered transparently; transport keepalives are skipped
//! so callers only see meaningful messages.

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};
use tokio::net::TcpStream;
use vesper_core::{Result, VesperError};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct SocketMessage {
    #[serde(rename = "MessageType")]
    pub message_type: String,
    #[serde(rename = "Data", default)]
    pub data: Value,
}

impl SocketMessage {
    pub fn parse(text: &str) -> Option<Self> {
        serde_json::from_str::<SocketMessage>(text).ok()
    }
}

pub struct JellyfinSocket {
    stream: WebSocketStream<MaybeTlsStream<TcpStream>>,
}

impl JellyfinSocket {
    pub async fn connect(url: &str) -> Result<Self> {
        Self::connect_with_auth(url, None).await
    }

    /// Connect sending an `Authorization` header on the WebSocket handshake
    /// (some reverse proxies / Jellyfin setups reject `api_key` in the query).
    pub async fn connect_with_auth(url: &str, authorization: Option<&str>) -> Result<Self> {
        let mut request = url
            .into_client_request()
            .map_err(|e| VesperError::Network(format!("websocket request failed: {e}")))?;
        if let Some(auth) = authorization {
            let value = HeaderValue::from_str(auth).map_err(|e| {
                VesperError::Network(format!("websocket auth header invalid: {e}"))
            })?;
            request.headers_mut().insert("Authorization", value);
        }
        let (stream, _) = connect_async(request)
            .await
            .map_err(|e| VesperError::Network(format!("websocket connect failed: {e}")))?;
        Ok(Self { stream })
    }

    /// Wait for the next meaningful message. Returns `Ok(None)` on clean close.
    pub async fn next(&mut self) -> Result<Option<SocketMessage>> {
        loop {
            match self.stream.next().await {
                None => return Ok(None),
                Some(Err(e)) => {
                    return Err(VesperError::Network(format!("websocket error: {e}")))
                }
                Some(Ok(Message::Text(text))) => {
                    let Some(message) = SocketMessage::parse(text.as_str()) else {
                        continue;
                    };
                    match message.message_type.as_str() {
                        "ForceKeepAlive" => {
                            let reply = r#"{"MessageType":"KeepAlive"}"#;
                            let _ = self.stream.send(Message::Text(reply.into())).await;
                            continue;
                        }
                        "KeepAlive" => continue,
                        _ => return Ok(Some(message)),
                    }
                }
                Some(Ok(Message::Close(_))) => return Ok(None),
                Some(Ok(Message::Ping(payload))) => {
                    let _ = self.stream.send(Message::Pong(payload)).await;
                }
                Some(Ok(_)) => {}
            }
        }
    }

    pub async fn send(&mut self, message: &SocketMessage) -> Result<()> {
        let text = serde_json::to_string(message)?;
        self.stream
            .send(Message::Text(text.into()))
            .await
            .map_err(|e| VesperError::Network(format!("websocket send failed: {e}")))
    }

    pub async fn close(&mut self) {
        let _ = self.stream.close(None).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn skips_keepalive_and_returns_messages() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            ws.send(Message::Text(
                r#"{"MessageType":"ForceKeepAlive","Data":60}"#.into(),
            ))
            .await
            .unwrap();
            let reply = ws.next().await.unwrap().unwrap();
            assert_eq!(
                SocketMessage::parse(reply.into_text().unwrap().as_str())
                    .unwrap()
                    .message_type,
                "KeepAlive"
            );
            ws.send(Message::Text(
                r#"{"MessageType":"SyncPlayCommand","Data":{"Command":"Pause","PositionTicks":10000000}}"#.into(),
            ))
            .await
            .unwrap();
            ws.close(None).await.unwrap();
        });

        let mut socket = JellyfinSocket::connect(&format!("ws://{addr}")).await.unwrap();
        let message = socket.next().await.unwrap().unwrap();
        assert_eq!(message.message_type, "SyncPlayCommand");
        assert_eq!(message.data["Command"], "Pause");
        assert!(socket.next().await.unwrap().is_none());
        server.await.unwrap();
    }
}
