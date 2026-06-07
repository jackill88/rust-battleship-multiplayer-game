mod lobby;

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        State,
    },
    response::IntoResponse,
    routing::get,
    Router,
};
use futures_util::{SinkExt, StreamExt};
use lobby::{Lobby, PlayerConnection};
use std::sync::Arc;
use tokio::sync::mpsc;
use tower_http::cors::CorsLayer;

pub use lobby::Lobby as GameLobby;

pub fn app(lobby: Arc<Lobby>) -> Router {
    Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/ws", get(ws_handler))
        .layer(CorsLayer::permissive())
        .with_state(lobby)
}

pub async fn handle_socket(socket: WebSocket, lobby: Arc<Lobby>) {
    let (mut sender, mut receiver) = socket.split();
    let (outbound_tx, mut outbound_rx) = mpsc::unbounded_channel::<String>();

    let connection = PlayerConnection {
        outbound: outbound_tx.clone(),
    };
    let mut session = lobby.register(connection).await;

    let write_task = tokio::spawn(async move {
        while let Some(message) = outbound_rx.recv().await {
            if sender.send(Message::Text(message.into())).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(Message::Text(text))) = receiver.next().await {
        tracing::debug!(payload = %text, "received message");
        match serde_json::from_str::<battleship_shared::ClientMessage>(&text) {
            Ok(message) => {
                lobby.handle_message(&mut session, message).await;
            }
            Err(err) => {
                tracing::warn!(error = %err, payload = %text, "invalid client message");
                lobby.send_error(&session, format!("Invalid message: {err}"));
            }
        }
    }

    lobby.disconnect(&mut session).await;
    drop(outbound_tx);
    let _ = write_task.await;
}

async fn ws_handler(ws: WebSocketUpgrade, State(lobby): State<Arc<Lobby>>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, lobby))
}
