use battleship_server::{app, GameLobby};
use battleship_shared::{ClientMessage, ServerMessage};
use futures_util::{SinkExt, StreamExt};
use std::sync::Arc;
use tokio_tungstenite::{connect_async, tungstenite::Message};

async fn recv_server_message(
    read: &mut futures_util::stream::SplitStream<
        tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    >,
) -> ServerMessage {
    loop {
        let Some(Ok(Message::Text(text))) = read.next().await else {
            panic!("websocket closed before server message");
        };
        if let Ok(message) = serde_json::from_str::<ServerMessage>(&text) {
            return message;
        }
    }
}

#[tokio::test]
async fn websocket_create_then_join_with_generated_code() {
    let lobby = Arc::new(GameLobby::new());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        axum::serve(listener, app(lobby)).await.unwrap();
    });

    let host_url = format!("ws://{addr}/ws");
    let (host_ws, _) = connect_async(&host_url).await.expect("host websocket connect");
    let (mut host_write, mut host_read) = host_ws.split();

    let create_payload = serde_json::to_string(&ClientMessage::CreateGame {
        player_name: "Alice".into(),
        open_to_all: false,
    })
    .unwrap();
    host_write
        .send(Message::Text(create_payload.into()))
        .await
        .unwrap();

    let host_state = match recv_server_message(&mut host_read).await {
        ServerMessage::State(state) => state,
        ServerMessage::Error { message } => panic!("create failed: {message}"),
        ServerMessage::OpenGames(_) => panic!("unexpected open games on create"),
    };

    assert_eq!(host_state.code.len(), 6);
    assert!(host_state.code.chars().all(|ch| ch.is_ascii_hexdigit()));
    assert_ne!(host_state.code, "BATTLE");

    let guest_url = format!("ws://{addr}/ws");
    let (guest_ws, _) = connect_async(&guest_url).await.expect("guest websocket connect");
    let (mut guest_write, mut guest_read) = guest_ws.split();

    let join_payload = serde_json::to_string(&ClientMessage::JoinGame {
        code: host_state.code.clone(),
        player_name: "Bob".into(),
    })
    .unwrap();
    guest_write
        .send(Message::Text(join_payload.into()))
        .await
        .unwrap();

    let guest_state = match recv_server_message(&mut guest_read).await {
        ServerMessage::State(state) => state,
        ServerMessage::Error { message } => panic!("join failed with code {}: {message}", host_state.code),
        ServerMessage::OpenGames(_) => panic!("unexpected open games on join"),
    };

    assert_eq!(guest_state.code, host_state.code);
    assert_eq!(guest_state.player_two_name.as_deref(), Some("Bob"));
}

#[tokio::test]
async fn websocket_join_with_wrong_code_fails() {
    let lobby = Arc::new(GameLobby::new());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        axum::serve(listener, app(lobby)).await.unwrap();
    });

    let (guest_ws, _) = connect_async(format!("ws://{addr}/ws"))
        .await
        .expect("guest websocket connect");
    let (mut guest_write, mut guest_read) = guest_ws.split();

    let join_payload = serde_json::to_string(&ClientMessage::JoinGame {
        code: "NOPE99".into(),
        player_name: "Bob".into(),
    })
    .unwrap();
    guest_write
        .send(Message::Text(join_payload.into()))
        .await
        .unwrap();

    match recv_server_message(&mut guest_read).await {
        ServerMessage::Error { message } => assert!(message.contains("Game not found")),
        ServerMessage::State(_) => panic!("expected join error"),
        ServerMessage::OpenGames(_) => panic!("expected join error"),
    }
}

#[tokio::test]
async fn websocket_search_and_join_open_game() {
    let lobby = Arc::new(GameLobby::new());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        axum::serve(listener, app(lobby)).await.unwrap();
    });

    let host_url = format!("ws://{addr}/ws");
    let (host_ws, _) = connect_async(&host_url).await.expect("host websocket connect");
    let (mut host_write, mut host_read) = host_ws.split();

    host_write
        .send(Message::Text(
            serde_json::to_string(&ClientMessage::CreateGame {
                player_name: "Alice".into(),
                open_to_all: true,
            })
            .unwrap()
            .into(),
        ))
        .await
        .unwrap();

    let host_state = match recv_server_message(&mut host_read).await {
        ServerMessage::State(state) => state,
        other => panic!("create failed: {other:?}"),
    };
    assert!(host_state.open_to_all);

    let (guest_ws, _) = connect_async(format!("ws://{addr}/ws"))
        .await
        .expect("guest websocket connect");
    let (mut guest_write, mut guest_read) = guest_ws.split();

    guest_write
        .send(Message::Text(
            serde_json::to_string(&ClientMessage::ListOpenGames).unwrap().into(),
        ))
        .await
        .unwrap();

    let listed_code = match recv_server_message(&mut guest_read).await {
        ServerMessage::OpenGames(games) => {
            assert_eq!(games.len(), 1);
            assert_eq!(games[0].host_name, "Alice");
            games[0].code.clone()
        }
        other => panic!("expected open games list, got {other:?}"),
    };

    guest_write
        .send(Message::Text(
            serde_json::to_string(&ClientMessage::JoinGame {
                code: listed_code,
                player_name: "Bob".into(),
            })
            .unwrap()
            .into(),
        ))
        .await
        .unwrap();

    match recv_server_message(&mut guest_read).await {
        ServerMessage::State(state) => {
            assert_eq!(state.player_two_name.as_deref(), Some("Bob"));
        }
        other => panic!("join failed: {other:?}"),
    }
}
