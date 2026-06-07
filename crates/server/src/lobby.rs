use battleship_shared::{
    Board, ClientMessage, GameEvent, GamePhase, GameState, PlayerSlot, PublicGameState,
    ServerMessage, ViewerRole,
};
use std::collections::HashMap;
use tokio::sync::{mpsc, RwLock};
use uuid::Uuid;

pub struct PlayerConnection {
    pub outbound: mpsc::UnboundedSender<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionRole {
    Player(PlayerSlot),
    Spectator,
}

pub struct PlayerSession {
    pub id: Uuid,
    pub connection: PlayerConnection,
    pub game_id: Option<Uuid>,
    pub role: Option<SessionRole>,
    pub name: String,
}

pub struct Lobby {
    games: RwLock<HashMap<Uuid, GameRoom>>,
    codes: RwLock<HashMap<String, Uuid>>,
}

enum JoinResult {
    NotFound,
    Full,
    Rejoined(PlayerSlot),
    JoinedGuest,
    Failed(String),
}

impl Lobby {
    pub fn new() -> Self {
        Self {
            games: RwLock::new(HashMap::new()),
            codes: RwLock::new(HashMap::new()),
        }
    }

    pub async fn register(&self, connection: PlayerConnection) -> PlayerSession {
        PlayerSession {
            id: Uuid::new_v4(),
            connection,
            game_id: None,
            role: None,
            name: String::new(),
        }
    }

    pub async fn handle_message(&self, session: &mut PlayerSession, message: ClientMessage) {
        match message {
            ClientMessage::CreateGame { player_name, open_to_all } => {
                self.create_game(session, player_name, open_to_all).await;
            }
            ClientMessage::JoinGame { code, player_name } => {
                self.join_game(session, code, player_name).await;
            }
            ClientMessage::ReconnectByCode { code, player_name } => {
                self.reconnect_by_code(session, code, player_name).await;
            }
            ClientMessage::Reconnect { code, token } => {
                self.reconnect(session, code, token).await;
            }
            ClientMessage::SpectateGame { code, spectator_name } => {
                self.spectate_game(session, code, spectator_name).await;
            }
            ClientMessage::ListOpenGames => {
                self.list_open_games(session).await;
            }
            ClientMessage::PlaceShips { ships } => {
                self.place_ships(session, ships).await;
            }
            ClientMessage::RandomFleet => {
                self.random_fleet(session).await;
            }
            ClientMessage::Fire { coord } => {
                self.fire(session, coord).await;
            }
        }
    }

    pub async fn disconnect(&self, session: &mut PlayerSession) {
        let Some(game_id) = session.game_id.take() else {
            return;
        };

        let role = session.role.take();
        let mut games = self.games.write().await;

        let Some(room) = games.get_mut(&game_id) else {
            return;
        };

        match role {
            Some(SessionRole::Player(slot)) => room.mark_player_disconnected(slot),
            Some(SessionRole::Spectator) => {
                room.spectators.remove(&session.id);
            }
            None => {}
        }

        tracing::info!(
            code = %room.state.code,
            phase = ?room.state.phase,
            player_one_connected = room.player_one.is_some(),
            player_two_connected = room.player_two.is_some(),
            spectators = room.spectators.len(),
            "client disconnected"
        );

        if room.state.phase == GamePhase::WaitingForPlayers {
            return;
        }

        if room.is_empty() {
            let code = room.state.code.clone();
            drop(games);
            self.codes.write().await.remove(&code);
            self.games.write().await.remove(&game_id);
            tracing::info!(code = %code, "removed empty game");
        } else {
            self.broadcast_state(room).await;
        }
    }

    pub fn send_error(&self, session: &PlayerSession, message: String) {
        self.send(session, ServerMessage::Error { message });
    }

    async fn create_game(
        &self,
        session: &mut PlayerSession,
        player_name: String,
        open_to_all: bool,
    ) {
        if session.game_id.is_some() {
            self.send_error(session, "Already in a game".into());
            return;
        }

        let mut games = self.games.write().await;
        let mut codes = self.codes.write().await;
        let code = generate_game_code(&codes);

        let game_id = Uuid::new_v4();
        let mut room = GameRoom::new(code.clone(), player_name, open_to_all);
        room.attach_player(
            PlayerSlot::One,
            session.connection.outbound.clone(),
        );

        session.game_id = Some(game_id);
        session.role = Some(SessionRole::Player(PlayerSlot::One));
        session.name.clone_from(&room.state.player_one_name);

        codes.insert(room.state.code.clone(), game_id);
        games.insert(game_id, room);
        drop(codes);
        drop(games);

        tracing::info!(
            code = %code,
            player = %session.name,
            open_to_all,
            "game created"
        );
        self.push_state(session).await;
    }

    async fn list_open_games(&self, session: &PlayerSession) {
        let games = self.games.read().await;
        let open_games: Vec<battleship_shared::OpenGame> = games
            .values()
            .filter(|room| room.state.is_joinable_open())
            .map(|room| battleship_shared::OpenGame {
                code: room.state.code.clone(),
                host_name: room.state.player_one_name.clone(),
            })
            .collect();

        tracing::info!(count = open_games.len(), "listed open games");
        self.send(session, ServerMessage::OpenGames(open_games));
    }

    async fn join_game(&self, session: &mut PlayerSession, code: String, player_name: String) {
        if session.game_id.is_some() {
            self.send_error(session, "Already in a game".into());
            return;
        }

        let code = code.trim().to_uppercase();
        let player_name = player_name.trim().to_string();

        let join_result = {
            let mut games = self.games.write().await;
            let codes = self.codes.read().await;

            match codes.get(&code).copied() {
                None => JoinResult::NotFound,
                Some(game_id) => match games.get_mut(&game_id) {
                    None => JoinResult::NotFound,
                    Some(room) => {
                        if let Some(slot) = room.slot_for_name(&player_name) {
                            room.attach_player(
                                slot,
                                session.connection.outbound.clone(),
                            );
                            session.game_id = Some(game_id);
                            session.role = Some(SessionRole::Player(slot));
                            session.name = player_name;
                            tracing::info!(code = %room.state.code, player = %session.name, ?slot, "player rejoined");
                            JoinResult::Rejoined(slot)
                        } else if room.state.player_two_name.is_some() {
                            JoinResult::Full
                        } else {
                            match room.state.apply(GameEvent::GuestJoined {
                                name: player_name.clone(),
                            }) {
                                Ok(()) => {
                                    room.player_two_token = Some(Uuid::new_v4());
                                    room.attach_player(
                                        PlayerSlot::Two,
                                        session.connection.outbound.clone(),
                                    );
                                    session.game_id = Some(game_id);
                                    session.role = Some(SessionRole::Player(PlayerSlot::Two));
                                    session.name = player_name;
                                    tracing::info!(code = %room.state.code, player = %session.name, "player joined");
                                    JoinResult::JoinedGuest
                                }
                                Err(err) => JoinResult::Failed(err.client_message()),
                            }
                        }
                    }
                },
            }
        };

        match join_result {
            JoinResult::NotFound => self.send_error(session, "Game not found".into()),
            JoinResult::Full => self.send_error(session, "Game is full".into()),
            JoinResult::Failed(message) => self.send_error(session, message),
            JoinResult::Rejoined(_) => self.push_state(session).await,
            JoinResult::JoinedGuest => {
                let games = self.games.read().await;
                let Some(game_id) = session.game_id else {
                    return;
                };
                let Some(room) = games.get(&game_id) else {
                    return;
                };
                self.broadcast_state(room).await;
            }
        }
    }

    async fn reconnect_by_code(
        &self,
        session: &mut PlayerSession,
        code: String,
        player_name: String,
    ) {
        if session.game_id.is_some() {
            self.send_error(session, "Already in a game".into());
            return;
        }

        let code = code.trim().to_uppercase();
        let player_name = player_name.trim().to_string();

        let mut games = self.games.write().await;
        let codes = self.codes.read().await;

        let Some(game_id) = codes.get(&code).copied() else {
            self.send_error(session, "Game not found".into());
            return;
        };

        let Some(room) = games.get_mut(&game_id) else {
            self.send_error(session, "Game not found".into());
            return;
        };

        let Some(slot) = room.slot_for_name(&player_name) else {
            self.send_error(
                session,
                "No player with this name in the game. Check the game code and your name.".into(),
            );
            return;
        };

        room.attach_player(slot, session.connection.outbound.clone());
        session.game_id = Some(game_id);
        session.role = Some(SessionRole::Player(slot));
        session.name = player_name;

        tracing::info!(code = %room.state.code, player = %session.name, ?slot, "player reconnected by code");
        drop(codes);
        drop(games);

        self.push_state(session).await;
    }

    async fn reconnect(&self, session: &mut PlayerSession, code: String, token: String) {
        if session.game_id.is_some() {
            self.send_error(session, "Already in a game".into());
            return;
        }

        let code = code.trim().to_uppercase();
        let token = token.trim().to_string();

        let mut games = self.games.write().await;
        let codes = self.codes.read().await;

        let Some(game_id) = codes.get(&code).copied() else {
            self.send_error(session, "Game not found".into());
            return;
        };

        let Some(room) = games.get_mut(&game_id) else {
            self.send_error(session, "Game not found".into());
            return;
        };

        let Some(slot) = room.slot_for_token(&token) else {
            self.send_error(session, "Invalid reconnect token".into());
            return;
        };

        room.attach_player(slot, session.connection.outbound.clone());
        session.game_id = Some(game_id);
        session.role = Some(SessionRole::Player(slot));
        session.name = room.player_name(slot).to_string();

        tracing::info!(code = %room.state.code, player = %session.name, ?slot, "player reconnected");
        drop(codes);
        drop(games);

        self.push_state(session).await;
    }

    async fn spectate_game(&self, session: &mut PlayerSession, code: String, spectator_name: String) {
        if session.game_id.is_some() {
            self.send_error(session, "Already in a game".into());
            return;
        }

        let code = code.trim().to_uppercase();
        let spectator_name = spectator_name.trim().to_string();

        let mut games = self.games.write().await;
        let codes = self.codes.read().await;

        let Some(game_id) = codes.get(&code).copied() else {
            self.send_error(session, "Game not found".into());
            return;
        };

        let Some(room) = games.get_mut(&game_id) else {
            self.send_error(session, "Game not found".into());
            return;
        };

        if !room.state.is_spectatable() {
            self.send_error(session, "This game is not ready to spectate yet".into());
            return;
        }

        room.spectators.insert(
            session.id,
            session.connection.outbound.clone(),
        );
        session.game_id = Some(game_id);
        session.role = Some(SessionRole::Spectator);
        session.name = spectator_name;

        tracing::info!(code = %room.state.code, spectator = %session.name, "spectator joined");
        drop(codes);
        drop(games);

        self.push_state(session).await;
    }

    async fn place_ships(&self, session: &mut PlayerSession, ships: Vec<battleship_shared::ShipPlacement>) {
        let Some(game_id) = session.game_id else {
            self.send_error(session, "Not in a game".into());
            return;
        };

        let Some(SessionRole::Player(slot)) = session.role else {
            self.send_error(session, "Only players can place ships".into());
            return;
        };

        let mut games = self.games.write().await;
        let Some(room) = games.get_mut(&game_id) else {
            return;
        };

        if let Err(err) = room.state.apply(GameEvent::FleetPlaced { slot, ships }) {
            self.send_error(session, err.client_message());
            return;
        }

        self.broadcast_state(room).await;
    }

    async fn random_fleet(&self, session: &mut PlayerSession) {
        let ships = Board::random_fleet();
        self.place_ships(session, ships).await;
    }

    async fn fire(&self, session: &mut PlayerSession, coord: battleship_shared::Coord) {
        let Some(game_id) = session.game_id else {
            self.send_error(session, "Not in a game".into());
            return;
        };

        let Some(SessionRole::Player(slot)) = session.role else {
            self.send_error(session, "Only players can fire".into());
            return;
        };

        let mut games = self.games.write().await;
        let Some(room) = games.get_mut(&game_id) else {
            return;
        };

        if let Err(err) = room.state.apply(GameEvent::Fire { slot, coord }) {
            self.send_error(session, err.client_message());
            return;
        }

        self.broadcast_state(room).await;
    }

    async fn push_state(&self, session: &PlayerSession) {
        let Some(game_id) = session.game_id else {
            return;
        };
        let games = self.games.read().await;
        let Some(room) = games.get(&game_id) else {
            return;
        };
        let Some(role) = session.role else {
            return;
        };
        self.send(
            session,
            ServerMessage::State(room.public_state_for(role, session.id)),
        );
    }

    async fn broadcast_state(&self, room: &GameRoom) {
        for slot in [PlayerSlot::One, PlayerSlot::Two] {
            if let Some(sender) = room.player_sender(slot) {
                let payload = serde_json::to_string(&ServerMessage::State(
                    room.public_state_for(SessionRole::Player(slot), Uuid::nil()),
                ))
                .unwrap_or_default();
                let _ = sender.send(payload);
            }
        }

        for (&spectator_id, sender) in &room.spectators {
            let payload = serde_json::to_string(&ServerMessage::State(
                room.public_state_for(SessionRole::Spectator, spectator_id),
            ))
            .unwrap_or_default();
            let _ = sender.send(payload);
        }
    }

    fn send(&self, session: &PlayerSession, message: ServerMessage) {
        let payload = serde_json::to_string(&message).unwrap_or_default();
        let _ = session.connection.outbound.send(payload);
    }
}

struct GameRoom {
    state: GameState,
    player_one: Option<mpsc::UnboundedSender<String>>,
    player_two: Option<mpsc::UnboundedSender<String>>,
    spectators: HashMap<Uuid, mpsc::UnboundedSender<String>>,
    player_one_token: Uuid,
    player_two_token: Option<Uuid>,
}

impl GameRoom {
    fn new(code: String, player_one_name: String, open_to_all: bool) -> Self {
        Self {
            state: GameState::new(code, player_one_name, open_to_all),
            player_one: None,
            player_two: None,
            spectators: HashMap::new(),
            player_one_token: Uuid::new_v4(),
            player_two_token: None,
        }
    }

    fn attach_player(&mut self, slot: PlayerSlot, sender: mpsc::UnboundedSender<String>) {
        match slot {
            PlayerSlot::One => self.player_one = Some(sender),
            PlayerSlot::Two => self.player_two = Some(sender),
        }
    }

    fn mark_player_disconnected(&mut self, slot: PlayerSlot) {
        match slot {
            PlayerSlot::One => self.player_one = None,
            PlayerSlot::Two => self.player_two = None,
        }
    }

    fn player_sender(&self, slot: PlayerSlot) -> Option<&mpsc::UnboundedSender<String>> {
        match slot {
            PlayerSlot::One => self.player_one.as_ref(),
            PlayerSlot::Two => self.player_two.as_ref(),
        }
    }

    fn is_empty(&self) -> bool {
        self.player_one.is_none()
            && self.player_two.is_none()
            && self.spectators.is_empty()
    }

    fn slot_for_token(&self, token: &str) -> Option<PlayerSlot> {
        if self.player_one_token.to_string() == token {
            return Some(PlayerSlot::One);
        }
        if self
            .player_two_token
            .is_some_and(|value| value.to_string() == token)
        {
            return Some(PlayerSlot::Two);
        }
        None
    }

    fn slot_for_name(&self, name: &str) -> Option<PlayerSlot> {
        if name == self.state.player_one_name {
            Some(PlayerSlot::One)
        } else if self.state.player_two_name.as_deref() == Some(name) {
            Some(PlayerSlot::Two)
        } else {
            None
        }
    }

    fn player_name(&self, slot: PlayerSlot) -> &str {
        match slot {
            PlayerSlot::One => &self.state.player_one_name,
            PlayerSlot::Two => self
                .state
                .player_two_name
                .as_deref()
                .unwrap_or("Player Two"),
        }
    }

    fn public_state_for(&self, role: SessionRole, _session_id: Uuid) -> PublicGameState {
        let viewer = match role {
            SessionRole::Player(slot) => ViewerRole::Player(slot),
            SessionRole::Spectator => ViewerRole::Spectator,
        };

        let reconnect_token = match role {
            SessionRole::Player(PlayerSlot::One) if self.player_one.is_some() => {
                Some(self.player_one_token.to_string())
            }
            SessionRole::Player(PlayerSlot::Two) if self.player_two.is_some() => {
                self.player_two_token.map(|token| token.to_string())
            }
            _ => None,
        };

        self.state.public_state(
            viewer,
            reconnect_token,
            self.player_one.is_some(),
            self.player_two.is_some(),
        )
    }
}

fn generate_game_code(codes: &HashMap<String, Uuid>) -> String {
    for _ in 0..64 {
        let raw = Uuid::new_v4().simple().to_string();
        let code = raw[..6].to_uppercase();
        if !codes.contains_key(&code) {
            return code;
        }
    }
    panic!("failed to generate a unique game code");
}

#[cfg(test)]
mod tests {
    use super::*;
    use battleship_shared::ServerMessage;
    use tokio::sync::mpsc;

    fn test_session(name: &str) -> (PlayerSession, mpsc::UnboundedReceiver<String>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let session = PlayerSession {
            id: Uuid::new_v4(),
            connection: PlayerConnection { outbound: tx },
            game_id: None,
            role: None,
            name: name.into(),
        };
        (session, rx)
    }

    async fn recv_state(rx: &mut mpsc::UnboundedReceiver<String>) -> PublicGameState {
        let text = rx.recv().await.expect("state message");
        match serde_json::from_str::<ServerMessage>(&text).expect("valid json") {
            ServerMessage::State(state) => state,
            other => panic!("expected state, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn create_then_join_with_generated_code() {
        let lobby = Lobby::new();
        let (mut host, mut host_rx) = test_session("Alice");
        let (mut guest, mut guest_rx) = test_session("Bob");

        lobby
            .handle_message(
                &mut host,
                ClientMessage::CreateGame {
                    player_name: "Alice".into(),
                    open_to_all: false,
                },
            )
            .await;

        let host_state = recv_state(&mut host_rx).await;
        assert_eq!(host_state.code.len(), 6);
        assert!(host_state.reconnect_token.is_some());

        lobby
            .handle_message(
                &mut guest,
                ClientMessage::JoinGame {
                    code: host_state.code.clone(),
                    player_name: "Bob".into(),
                },
            )
            .await;

        let guest_state = recv_state(&mut guest_rx).await;
        assert_eq!(guest_state.code, host_state.code);
        assert_eq!(guest_state.player_two_name.as_deref(), Some("Bob"));
    }

    #[tokio::test]
    async fn guest_can_rejoin_with_same_name() {
        let lobby = Lobby::new();
        let (mut host, mut host_rx) = test_session("Alice");
        let (mut guest, mut guest_rx) = test_session("Bob");
        let (mut guest_again, mut guest_again_rx) = test_session("Bob");

        lobby
            .handle_message(
                &mut host,
                ClientMessage::CreateGame {
                    player_name: "Alice".into(),
                    open_to_all: false,
                },
            )
            .await;
        let host_state = recv_state(&mut host_rx).await;

        lobby
            .handle_message(
                &mut guest,
                ClientMessage::JoinGame {
                    code: host_state.code.clone(),
                    player_name: "Bob".into(),
                },
            )
            .await;
        let _ = recv_state(&mut guest_rx).await;

        lobby.disconnect(&mut guest).await;

        lobby
            .handle_message(
                &mut guest_again,
                ClientMessage::JoinGame {
                    code: host_state.code.clone(),
                    player_name: "Bob".into(),
                },
            )
            .await;

        let rejoined = recv_state(&mut guest_again_rx).await;
        assert_eq!(rejoined.your_slot(), Some(PlayerSlot::Two));
    }

    #[tokio::test]
    async fn reconnect_by_code_when_game_is_full() {
        let lobby = Lobby::new();
        let (mut host, mut host_rx) = test_session("Alice");
        let (mut guest, mut guest_rx) = test_session("Bob");
        let (mut guest_again, mut guest_again_rx) = test_session("Bob");

        lobby
            .handle_message(
                &mut host,
                ClientMessage::CreateGame {
                    player_name: "Alice".into(),
                    open_to_all: false,
                },
            )
            .await;
        let host_state = recv_state(&mut host_rx).await;

        lobby
            .handle_message(
                &mut guest,
                ClientMessage::JoinGame {
                    code: host_state.code.clone(),
                    player_name: "Bob".into(),
                },
            )
            .await;
        let _ = recv_state(&mut guest_rx).await;

        lobby
            .handle_message(
                &mut guest_again,
                ClientMessage::ReconnectByCode {
                    code: host_state.code.clone(),
                    player_name: "Bob".into(),
                },
            )
            .await;

        let rejoined = recv_state(&mut guest_again_rx).await;
        assert_eq!(rejoined.your_slot(), Some(PlayerSlot::Two));
    }

    #[tokio::test]
    async fn reconnect_with_token() {
        let lobby = Lobby::new();
        let (mut host, mut host_rx) = test_session("Alice");
        let (mut host_again, mut host_again_rx) = test_session("Alice");

        lobby
            .handle_message(
                &mut host,
                ClientMessage::CreateGame {
                    player_name: "Alice".into(),
                    open_to_all: false,
                },
            )
            .await;
        let host_state = recv_state(&mut host_rx).await;
        let token = host_state.reconnect_token.clone().unwrap();

        lobby.disconnect(&mut host).await;

        lobby
            .handle_message(
                &mut host_again,
                ClientMessage::Reconnect {
                    code: host_state.code.clone(),
                    token,
                },
            )
            .await;

        let rejoined = recv_state(&mut host_again_rx).await;
        assert_eq!(rejoined.your_slot(), Some(PlayerSlot::One));
    }

    #[tokio::test]
    async fn spectator_cannot_see_ships_during_battle() {
        let lobby = Lobby::new();
        let (mut host, mut host_rx) = test_session("Alice");
        let (mut guest, mut guest_rx) = test_session("Bob");
        let (mut spectator, mut spectator_rx) = test_session("Carol");

        lobby
            .handle_message(
                &mut host,
                ClientMessage::CreateGame {
                    player_name: "Alice".into(),
                    open_to_all: false,
                },
            )
            .await;
        let host_state = recv_state(&mut host_rx).await;

        lobby
            .handle_message(
                &mut guest,
                ClientMessage::JoinGame {
                    code: host_state.code.clone(),
                    player_name: "Bob".into(),
                },
            )
            .await;
        let _ = recv_state(&mut guest_rx).await;

        lobby
            .handle_message(
                &mut host,
                ClientMessage::RandomFleet,
            )
            .await;
        let _ = recv_state(&mut host_rx).await;

        lobby
            .handle_message(
                &mut guest,
                ClientMessage::RandomFleet,
            )
            .await;
        let _ = recv_state(&mut guest_rx).await;

        lobby
            .handle_message(
                &mut spectator,
                ClientMessage::SpectateGame {
                    code: host_state.code.clone(),
                    spectator_name: "Carol".into(),
                },
            )
            .await;

        let view = recv_state(&mut spectator_rx).await;
        assert!(view.is_spectator());
        assert!(view
            .player_one_board
            .iter()
            .flatten()
            .all(|cell| *cell != battleship_shared::CellState::Ship));
    }

    #[tokio::test]
    async fn waiting_game_survives_host_disconnect() {
        let lobby = Lobby::new();
        let (mut host, mut host_rx) = test_session("Alice");
        let (mut guest, mut guest_rx) = test_session("Bob");

        lobby
            .handle_message(
                &mut host,
                ClientMessage::CreateGame {
                    player_name: "Alice".into(),
                    open_to_all: false,
                },
            )
            .await;
        let host_state = recv_state(&mut host_rx).await;

        lobby.disconnect(&mut host).await;

        lobby
            .handle_message(
                &mut guest,
                ClientMessage::JoinGame {
                    code: host_state.code.clone(),
                    player_name: "Bob".into(),
                },
            )
            .await;

        let guest_state = recv_state(&mut guest_rx).await;
        assert_eq!(guest_state.player_two_name.as_deref(), Some("Bob"));
    }

    async fn recv_open_games(rx: &mut mpsc::UnboundedReceiver<String>) -> Vec<battleship_shared::OpenGame> {
        let text = rx.recv().await.expect("open games message");
        match serde_json::from_str::<ServerMessage>(&text).expect("valid json") {
            ServerMessage::OpenGames(games) => games,
            other => panic!("expected open games, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn open_game_appears_in_public_list() {
        let lobby = Lobby::new();
        let (mut host, mut host_rx) = test_session("Alice");
        let (mut guest, mut guest_rx) = test_session("Bob");

        lobby
            .handle_message(
                &mut host,
                ClientMessage::CreateGame {
                    player_name: "Alice".into(),
                    open_to_all: true,
                },
            )
            .await;
        let host_state = recv_state(&mut host_rx).await;

        lobby.handle_message(&mut guest, ClientMessage::ListOpenGames).await;
        let open_games = recv_open_games(&mut guest_rx).await;
        assert_eq!(open_games.len(), 1);

        lobby
            .handle_message(
                &mut guest,
                ClientMessage::JoinGame {
                    code: host_state.code.clone(),
                    player_name: "Bob".into(),
                },
            )
            .await;
        let guest_state = recv_state(&mut guest_rx).await;
        assert_eq!(guest_state.player_two_name.as_deref(), Some("Bob"));
    }
}
