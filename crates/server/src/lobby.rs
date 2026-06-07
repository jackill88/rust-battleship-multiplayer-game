use battleship_shared::{
    Board, ClientMessage, GamePhase, PlayerSlot, PublicGameState, ServerMessage, ShotOutcome,
};
use std::collections::HashMap;
use tokio::sync::{mpsc, RwLock};
use uuid::Uuid;

pub struct PlayerConnection {
    pub outbound: mpsc::UnboundedSender<String>,
}

pub struct PlayerSession {
    pub id: Uuid,
    pub connection: PlayerConnection,
    pub game_id: Option<Uuid>,
    pub slot: Option<PlayerSlot>,
    pub name: String,
}

pub struct Lobby {
    games: RwLock<HashMap<Uuid, GameRoom>>,
    codes: RwLock<HashMap<String, Uuid>>,
}

enum JoinResult {
    NotFound,
    Full,
    RejoinedHost,
    JoinedGuest,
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
            slot: None,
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

        let slot = session.slot.take();
        let mut games = self.games.write().await;

        let Some(room) = games.get_mut(&game_id) else {
            return;
        };

        room.mark_disconnected(slot);
        tracing::info!(
            code = %room.code,
            phase = ?room.phase,
            host_connected = room.player_one.is_some(),
            guest_connected = room.player_two.is_some(),
            "player disconnected"
        );

        // Keep waiting games alive so another client can still join.
        if room.phase == GamePhase::WaitingForPlayers {
            return;
        }

        if room.both_disconnected() {
            let code = room.code.clone();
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
        room.attach_player(session.id, PlayerSlot::One, session.connection.outbound.clone());

        session.game_id = Some(game_id);
        session.slot = Some(PlayerSlot::One);
        session.name.clone_from(&room.player_one_name);

        codes.insert(room.code.clone(), game_id);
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
            .filter(|room| room.is_joinable_open())
            .map(|room| battleship_shared::OpenGame {
                code: room.code.clone(),
                host_name: room.player_one_name.clone(),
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

            tracing::info!(
                requested_code = %code,
                active_codes = ?codes.keys().collect::<Vec<_>>(),
                "join attempt"
            );

            match codes.get(&code).copied() {
                None => JoinResult::NotFound,
                Some(game_id) => match games.get_mut(&game_id) {
                    None => JoinResult::NotFound,
                    Some(room) => {
                        if room.player_one.is_none() && player_name == room.player_one_name {
                            room.attach_player(
                                session.id,
                                PlayerSlot::One,
                                session.connection.outbound.clone(),
                            );
                            session.game_id = Some(game_id);
                            session.slot = Some(PlayerSlot::One);
                            session.name = player_name;
                            tracing::info!(code = %room.code, player = %session.name, "host rejoined");
                            JoinResult::RejoinedHost
                        } else if room.player_two_name.is_some() {
                            JoinResult::Full
                        } else {
                            room.player_two_name = Some(player_name.clone());
                            room.attach_player(
                                session.id,
                                PlayerSlot::Two,
                                session.connection.outbound.clone(),
                            );
                            room.phase = GamePhase::PlacingShips;

                            session.game_id = Some(game_id);
                            session.slot = Some(PlayerSlot::Two);
                            session.name = player_name;

                            tracing::info!(code = %room.code, player = %session.name, "player joined");
                            JoinResult::JoinedGuest
                        }
                    }
                },
            }
        };

        match join_result {
            JoinResult::NotFound => self.send_error(session, "Game not found".into()),
            JoinResult::Full => self.send_error(session, "Game is full".into()),
            JoinResult::RejoinedHost => self.push_state(session).await,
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

    async fn place_ships(&self, session: &mut PlayerSession, ships: Vec<battleship_shared::ShipPlacement>) {
        let Some(game_id) = session.game_id else {
            self.send_error(session, "Not in a game".into());
            return;
        };

        let mut games = self.games.write().await;
        let Some(room) = games.get_mut(&game_id) else {
            return;
        };

        let Some(slot) = session.slot else {
            return;
        };

        match Board::place_fleet(&ships) {
            Ok(board) => room.set_board(slot, board, true),
            Err(message) => {
                self.send_error(session, message);
                return;
            }
        }

        room.try_start_battle();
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

        let mut games = self.games.write().await;
        let Some(room) = games.get_mut(&game_id) else {
            return;
        };

        let Some(slot) = session.slot else {
            return;
        };

        if room.phase != GamePhase::InProgress {
            self.send_error(session, "Battle has not started".into());
            return;
        }

        if room.turn != Some(slot) {
            self.send_error(session, "Not your turn".into());
            return;
        }

        let opponent = slot.opponent();
        let opponent_board = room.board_mut(opponent);
        let outcome = opponent_board.fire(coord);

        match outcome {
            battleship_shared::ShotOutcome::AlreadyFired => {
                self.send_error(session, "Already fired at that cell".into());
                return;
            }
            battleship_shared::ShotOutcome::Blocked => {
                self.send_error(session, "No ship can be here".into());
                return;
            }
            _ => {}
        }

        if opponent_board.all_ships_sunk() {
            room.phase = GamePhase::Finished { winner: slot };
            room.turn = None;
        } else if matches!(outcome, ShotOutcome::Miss) {
            // Ukrainian rules: another shot only after a hit or sunk.
            room.turn = Some(opponent);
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
        let Some(slot) = session.slot else {
            return;
        };
        self.send(session, ServerMessage::State(room.public_state(slot)));
    }

    async fn broadcast_state(&self, room: &GameRoom) {
        for slot in [PlayerSlot::One, PlayerSlot::Two] {
            if let Some(sender) = room.sender_for(slot) {
                let payload = serde_json::to_string(&ServerMessage::State(room.public_state(slot)))
                    .unwrap_or_default();
                let _ = sender.send(payload);
            }
        }
    }

    fn send(&self, session: &PlayerSession, message: ServerMessage) {
        let payload = serde_json::to_string(&message).unwrap_or_default();
        let _ = session.connection.outbound.send(payload);
    }
}

struct GameRoom {
    code: String,
    open_to_all: bool,
    phase: GamePhase,
    turn: Option<PlayerSlot>,
    player_one_name: String,
    player_two_name: Option<String>,
    player_one: Option<mpsc::UnboundedSender<String>>,
    player_two: Option<mpsc::UnboundedSender<String>>,
    board_one: Board,
    board_two: Board,
    ready_one: bool,
    ready_two: bool,
}

impl GameRoom {
    fn new(code: String, player_one_name: String, open_to_all: bool) -> Self {
        Self {
            code,
            open_to_all,
            phase: GamePhase::WaitingForPlayers,
            turn: None,
            player_one_name,
            player_two_name: None,
            player_one: None,
            player_two: None,
            board_one: Board::default(),
            board_two: Board::default(),
            ready_one: false,
            ready_two: false,
        }
    }

    fn attach_player(
        &mut self,
        _player_id: Uuid,
        slot: PlayerSlot,
        sender: mpsc::UnboundedSender<String>,
    ) {
        match slot {
            PlayerSlot::One => self.player_one = Some(sender),
            PlayerSlot::Two => self.player_two = Some(sender),
        }
    }

    fn sender_for(&self, slot: PlayerSlot) -> Option<&mpsc::UnboundedSender<String>> {
        match slot {
            PlayerSlot::One => self.player_one.as_ref(),
            PlayerSlot::Two => self.player_two.as_ref(),
        }
    }

    fn board_mut(&mut self, slot: PlayerSlot) -> &mut Board {
        match slot {
            PlayerSlot::One => &mut self.board_one,
            PlayerSlot::Two => &mut self.board_two,
        }
    }

    fn set_board(&mut self, slot: PlayerSlot, board: Board, ready: bool) {
        match slot {
            PlayerSlot::One => {
                self.board_one = board;
                self.ready_one = ready;
            }
            PlayerSlot::Two => {
                self.board_two = board;
                self.ready_two = ready;
            }
        }
    }

    fn try_start_battle(&mut self) {
        if self.ready_one && self.ready_two && self.player_two_name.is_some() {
            self.phase = GamePhase::InProgress;
            self.turn = Some(PlayerSlot::One);
        }
    }

    fn mark_disconnected(&mut self, slot: Option<PlayerSlot>) {
        match slot {
            Some(PlayerSlot::One) => self.player_one = None,
            Some(PlayerSlot::Two) => self.player_two = None,
            None => {}
        }
    }

    fn both_disconnected(&self) -> bool {
        self.player_one.is_none() && self.player_two.is_none()
    }

    fn is_joinable_open(&self) -> bool {
        self.open_to_all
            && self.phase == GamePhase::WaitingForPlayers
            && self.player_two_name.is_none()
    }

    fn public_state(&self, viewer: PlayerSlot) -> PublicGameState {
        let (your_board, opponent_board, you_ready, opponent_ready) = match viewer {
            PlayerSlot::One => (
                self.board_one.cells,
                self.board_two.opponent_view(),
                self.ready_one,
                self.ready_two,
            ),
            PlayerSlot::Two => (
                self.board_two.cells,
                self.board_one.opponent_view(),
                self.ready_two,
                self.ready_one,
            ),
        };

        PublicGameState {
            code: self.code.clone(),
            phase: self.phase.clone(),
            your_slot: viewer,
            turn: self.turn,
            your_board,
            opponent_board,
            player_one_name: self.player_one_name.clone(),
            player_two_name: self.player_two_name.clone(),
            you_ready,
            opponent_ready,
            open_to_all: self.open_to_all,
        }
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
            slot: None,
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
        assert_ne!(host_state.code, "BATTLE");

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

    #[tokio::test]
    async fn host_can_rejoin_with_same_code_and_name() {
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

        lobby.disconnect(&mut host).await;

        lobby
            .handle_message(
                &mut host_again,
                ClientMessage::JoinGame {
                    code: host_state.code.clone(),
                    player_name: "Alice".into(),
                },
            )
            .await;

        let rejoined = recv_state(&mut host_again_rx).await;
        assert_eq!(rejoined.code, host_state.code);
        assert_eq!(rejoined.your_slot, PlayerSlot::One);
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
        assert!(host_state.open_to_all);

        lobby.handle_message(&mut guest, ClientMessage::ListOpenGames).await;
        let open_games = recv_open_games(&mut guest_rx).await;
        assert_eq!(open_games.len(), 1);
        assert_eq!(open_games[0].code, host_state.code);
        assert_eq!(open_games[0].host_name, "Alice");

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

    #[tokio::test]
    async fn private_game_is_not_listed() {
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
        let _ = recv_state(&mut host_rx).await;

        lobby.handle_message(&mut guest, ClientMessage::ListOpenGames).await;
        let open_games = recv_open_games(&mut guest_rx).await;
        assert!(open_games.is_empty());
    }
}
