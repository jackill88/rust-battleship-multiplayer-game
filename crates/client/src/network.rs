use battleship_shared::{ClientMessage, ServerMessage};
use dioxus::prelude::*;
use dioxus_core::spawn_forever;
use futures_channel::mpsc::{unbounded, UnboundedSender};
use futures_util::{SinkExt, StreamExt};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub const DEFAULT_SERVER_HOST: &str = "127.0.0.1";
pub const DEFAULT_SERVER_PORT: &str = "8080";

/// Build a WebSocket URL from a host/IP and port.
///
/// Accepts plain hostnames or IPs (`192.168.1.10`) and also full URLs if pasted
/// (`ws://192.168.1.10:8080/ws`).
pub fn build_server_url(host: &str, port: &str) -> Result<String, String> {
    let host = host.trim();
    let port = port.trim();

    if host.starts_with("ws://") || host.starts_with("wss://") {
        return Ok(normalize_ws_url(host));
    }

    if host.is_empty() {
        return Err("Enter the server IP address or hostname".into());
    }

    if port.is_empty() {
        return Err("Enter the server port".into());
    }

    let port: u16 = port
        .parse()
        .map_err(|_| format!("Invalid port: {port}"))?;

    Ok(format!("ws://{host}:{port}/ws"))
}

fn normalize_ws_url(url: &str) -> String {
    let url = url.trim_end_matches('/');
    if url.ends_with("/ws") {
        url.to_string()
    } else {
        format!("{url}/ws")
    }
}

#[derive(Clone)]
pub struct GameClient {
    outbound: UnboundedSender<ClientMessage>,
    connected: Arc<AtomicBool>,
}

impl GameClient {
    pub fn connect(server_url: String, inbox: Signal<Option<ServerMessage>>) -> Self {
        let (outbound_tx, outbound_rx) = unbounded();
        let connected = Arc::new(AtomicBool::new(false));

        spawn_forever({
            let connected = connected.clone();
            async move {
                run_connection(server_url, inbox, outbound_rx, connected).await;
            }
        });

        Self {
            outbound: outbound_tx,
            connected,
        }
    }

    pub async fn send_when_ready(&self, message: ClientMessage) {
        for _ in 0..100 {
            if self.connected.load(Ordering::Relaxed) {
                let _ = self.outbound.unbounded_send(message);
                return;
            }
            #[cfg(not(target_arch = "wasm32"))]
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            #[cfg(target_arch = "wasm32")]
            gloo_timers::future::TimeoutFuture::new(50).await;
        }
        let _ = self.outbound.unbounded_send(message);
    }

    pub fn send(&self, message: ClientMessage) {
        let _ = self.outbound.unbounded_send(message);
    }
}

async fn run_connection(
    server_url: String,
    mut inbox: Signal<Option<ServerMessage>>,
    outbound_rx: futures_channel::mpsc::UnboundedReceiver<ClientMessage>,
    connected: Arc<AtomicBool>,
) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        run_connection_native(server_url, &mut inbox, outbound_rx, connected).await;
    }

    #[cfg(target_arch = "wasm32")]
    {
        run_connection_web(server_url, &mut inbox, outbound_rx, connected).await;
    }
}

#[cfg(not(target_arch = "wasm32"))]
async fn run_connection_native(
    server_url: String,
    inbox: &mut Signal<Option<ServerMessage>>,
    mut outbound_rx: futures_channel::mpsc::UnboundedReceiver<ClientMessage>,
    connected: Arc<AtomicBool>,
) {
    use tokio_tungstenite::{connect_async, tungstenite::Message};

    let Ok((mut socket, _)) = connect_async(&server_url).await else {
        inbox.set(Some(ServerMessage::Error {
            message: format!("Could not connect to {server_url}"),
        }));
        return;
    };

    connected.store(true, Ordering::Relaxed);

    loop {
        tokio::select! {
            incoming = socket.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(message) = serde_json::from_str::<ServerMessage>(&text) {
                            inbox.set(Some(message));
                        }
                    }
                    Some(Ok(_)) => {}
                    Some(Err(_)) | None => break,
                }
            }
            outgoing = outbound_rx.next() => {
                let Some(message) = outgoing else { break };
                let Ok(payload) = serde_json::to_string(&message) else { continue };
                if socket.send(Message::Text(payload.into())).await.is_err() {
                    break;
                }
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
async fn run_connection_web(
    server_url: String,
    inbox: &mut Signal<Option<ServerMessage>>,
    mut outbound_rx: futures_channel::mpsc::UnboundedReceiver<ClientMessage>,
    connected: Arc<AtomicBool>,
) {
    use gloo_net::websocket::{futures::WebSocket, Message};

    let Ok(ws) = WebSocket::open(&server_url) else {
        inbox.set(Some(ServerMessage::Error {
            message: format!("Could not connect to {server_url}"),
        }));
        return;
    };

    connected.store(true, Ordering::Relaxed);

    let (mut write, mut read) = ws.split();
    let mut inbox = *inbox;

    let _read_task = spawn_forever(async move {
        while let Some(incoming) = read.next().await {
            match incoming {
                Ok(Message::Text(text)) => {
                    if let Ok(message) = serde_json::from_str::<ServerMessage>(&text) {
                        inbox.set(Some(message));
                    }
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    });

    while let Some(message) = outbound_rx.next().await {
        let Ok(payload) = serde_json::to_string(&message) else {
            continue;
        };
        if write.send(Message::Text(payload)).await.is_err() {
            break;
        }
    }
}

/// Connect (or reconnect) to the server when the address changes.
pub fn ensure_connection(
    mut client: Signal<Option<GameClient>>,
    mut connected_url: Signal<Option<String>>,
    host: &str,
    port: &str,
    inbox: Signal<Option<ServerMessage>>,
) -> Result<(), String> {
    let url = build_server_url(host, port)?;

    if connected_url() == Some(url.clone()) && client.read().is_some() {
        return Ok(());
    }

    client.set(Some(GameClient::connect(url.clone(), inbox)));
    connected_url.set(Some(url));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_url_from_ip_and_port() {
        assert_eq!(
            build_server_url("192.168.1.10", "8080").unwrap(),
            "ws://192.168.1.10:8080/ws"
        );
    }

    #[test]
    fn normalizes_full_url() {
        assert_eq!(
            build_server_url("ws://10.0.0.5:9000", "8080").unwrap(),
            "ws://10.0.0.5:9000/ws"
        );
    }
}
