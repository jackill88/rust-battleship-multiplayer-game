use battleship_server::{app, GameLobby};
use std::{net::SocketAddr, sync::Arc};
use tracing_subscriber::EnvFilter;

const DEFAULT_PORT: u16 = 8080;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env().add_directive("battleship_server=info".parse().unwrap()))
        .init();

    let port = std::env::var("BATTLESHIP_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(DEFAULT_PORT);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let lobby = Arc::new(GameLobby::new());

    tracing::info!("Battleship server listening on {addr}");
    tracing::info!("Clients should connect to ws://<server-ip>:{port}/ws");

    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app(lobby)).await.unwrap();
}
