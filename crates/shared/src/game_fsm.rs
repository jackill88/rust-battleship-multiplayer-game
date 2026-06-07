use crate::{
    Board, CellState, Coord, GamePhase, PlayerSlot, PublicGameState, ShipPlacement, ShotOutcome,
    ViewerRole, BOARD_SIZE,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameState {
    pub code: String,
    pub open_to_all: bool,
    pub phase: GamePhase,
    pub turn: Option<PlayerSlot>,
    pub player_one_name: String,
    pub player_two_name: Option<String>,
    pub board_one: Board,
    pub board_two: Board,
    pub ready_one: bool,
    pub ready_two: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameEvent {
    GuestJoined { name: String },
    FleetPlaced {
        slot: PlayerSlot,
        ships: Vec<ShipPlacement>,
    },
    Fire {
        slot: PlayerSlot,
        coord: Coord,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameError {
    InvalidPhase {
        message: String,
    },
    WrongPlayer,
    NotYourTurn,
    InvalidFleet(String),
    AlreadyFired,
    Blocked,
}

impl GameState {
    pub fn new(code: String, player_one_name: String, open_to_all: bool) -> Self {
        Self {
            code,
            open_to_all,
            phase: GamePhase::WaitingForPlayers,
            turn: None,
            player_one_name,
            player_two_name: None,
            board_one: Board::default(),
            board_two: Board::default(),
            ready_one: false,
            ready_two: false,
        }
    }

    pub fn apply(&mut self, event: GameEvent) -> Result<(), GameError> {
        match event {
            GameEvent::GuestJoined { name } => self.guest_joined(name),
            GameEvent::FleetPlaced { slot, ships } => self.place_fleet(slot, ships),
            GameEvent::Fire { slot, coord } => self.fire(slot, coord),
        }
    }

    pub fn is_joinable_open(&self) -> bool {
        self.open_to_all
            && self.phase == GamePhase::WaitingForPlayers
            && self.player_two_name.is_none()
    }

    pub fn is_spectatable(&self) -> bool {
        !matches!(self.phase, GamePhase::WaitingForPlayers)
    }

    pub fn public_state(
        &self,
        role: ViewerRole,
        reconnect_token: Option<String>,
        player_one_connected: bool,
        player_two_connected: bool,
    ) -> PublicGameState {
        let (player_one_board, player_two_board) = self.boards_for(role);
        let (you_ready, opponent_ready) = match role {
            ViewerRole::Player(PlayerSlot::One) => (self.ready_one, self.ready_two),
            ViewerRole::Player(PlayerSlot::Two) => (self.ready_two, self.ready_one),
            ViewerRole::Spectator => (false, false),
        };

        PublicGameState {
            code: self.code.clone(),
            phase: self.phase.clone(),
            role,
            turn: self.turn,
            player_one_name: self.player_one_name.clone(),
            player_two_name: self.player_two_name.clone(),
            player_one_board,
            player_two_board,
            you_ready,
            opponent_ready,
            open_to_all: self.open_to_all,
            reconnect_token,
            player_one_connected,
            player_two_connected,
        }
    }

    fn guest_joined(&mut self, name: String) -> Result<(), GameError> {
        if self.phase != GamePhase::WaitingForPlayers {
            return Err(GameError::InvalidPhase {
                message: "Game is not waiting for players".into(),
            });
        }
        if self.player_two_name.is_some() {
            return Err(GameError::InvalidPhase {
                message: "Game is full".into(),
            });
        }

        self.player_two_name = Some(name);
        self.phase = GamePhase::PlacingShips;
        Ok(())
    }

    fn place_fleet(&mut self, slot: PlayerSlot, ships: Vec<ShipPlacement>) -> Result<(), GameError> {
        if self.phase != GamePhase::PlacingShips {
            return Err(GameError::InvalidPhase {
                message: "Ship placement is not active".into(),
            });
        }

        let board = Board::place_fleet(&ships).map_err(GameError::InvalidFleet)?;
        match slot {
            PlayerSlot::One => {
                self.board_one = board;
                self.ready_one = true;
            }
            PlayerSlot::Two => {
                self.board_two = board;
                self.ready_two = true;
            }
        }

        self.try_start_battle();
        Ok(())
    }

    fn fire(&mut self, slot: PlayerSlot, coord: Coord) -> Result<(), GameError> {
        if self.phase != GamePhase::InProgress {
            return Err(GameError::InvalidPhase {
                message: "Battle has not started".into(),
            });
        }
        if self.turn != Some(slot) {
            return Err(GameError::NotYourTurn);
        }

        let opponent = slot.opponent();
        let opponent_board = match opponent {
            PlayerSlot::One => &mut self.board_one,
            PlayerSlot::Two => &mut self.board_two,
        };

        let outcome = opponent_board.fire(coord);
        match outcome {
            ShotOutcome::AlreadyFired => return Err(GameError::AlreadyFired),
            ShotOutcome::Blocked => return Err(GameError::Blocked),
            _ => {}
        }

        if opponent_board.all_ships_sunk() {
            self.phase = GamePhase::Finished { winner: slot };
            self.turn = None;
        } else if matches!(outcome, ShotOutcome::Miss) {
            self.turn = Some(opponent);
        }

        Ok(())
    }

    fn try_start_battle(&mut self) {
        if self.ready_one && self.ready_two && self.player_two_name.is_some() {
            self.phase = GamePhase::InProgress;
            self.turn = Some(PlayerSlot::One);
        }
    }

    fn boards_for(&self, role: ViewerRole) -> ([[CellState; BOARD_SIZE]; BOARD_SIZE], [[CellState; BOARD_SIZE]; BOARD_SIZE]) {
        // For players, the first board is always "yours" and the second is the opponent's
        // fog-of-war view — regardless of PlayerSlot. Spectators see absolute player-one/two boards.
        match role {
            ViewerRole::Player(PlayerSlot::One) => (
                self.board_one.cells,
                self.board_two.opponent_view(),
            ),
            ViewerRole::Player(PlayerSlot::Two) => (
                self.board_two.cells,
                self.board_one.opponent_view(),
            ),
            ViewerRole::Spectator => match self.phase {
                GamePhase::Finished { .. } => (self.board_one.cells, self.board_two.cells),
                _ => (
                    self.board_one.opponent_view(),
                    self.board_two.opponent_view(),
                ),
            },
        }
    }
}

impl GameError {
    pub fn client_message(&self) -> String {
        match self {
            Self::InvalidPhase { message } => message.clone(),
            Self::WrongPlayer => "You are not a player in this game".into(),
            Self::NotYourTurn => "Not your turn".into(),
            Self::InvalidFleet(message) => message.clone(),
            Self::AlreadyFired => "Already fired at that cell".into(),
            Self::Blocked => "No ship can be here".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Orientation, ShipKind};

    fn sample_fleet() -> Vec<ShipPlacement> {
        vec![
            ShipPlacement {
                kind: ShipKind::Battleship,
                origin: Coord { x: 0, y: 0 },
                orientation: Orientation::Horizontal,
            },
            ShipPlacement {
                kind: ShipKind::Cruiser,
                origin: Coord { x: 0, y: 2 },
                orientation: Orientation::Horizontal,
            },
            ShipPlacement {
                kind: ShipKind::Cruiser,
                origin: Coord { x: 5, y: 0 },
                orientation: Orientation::Vertical,
            },
            ShipPlacement {
                kind: ShipKind::Destroyer,
                origin: Coord { x: 0, y: 5 },
                orientation: Orientation::Horizontal,
            },
            ShipPlacement {
                kind: ShipKind::Destroyer,
                origin: Coord { x: 0, y: 7 },
                orientation: Orientation::Horizontal,
            },
            ShipPlacement {
                kind: ShipKind::Destroyer,
                origin: Coord { x: 7, y: 0 },
                orientation: Orientation::Horizontal,
            },
            ShipPlacement {
                kind: ShipKind::Submarine,
                origin: Coord { x: 5, y: 5 },
                orientation: Orientation::Horizontal,
            },
            ShipPlacement {
                kind: ShipKind::Submarine,
                origin: Coord { x: 7, y: 3 },
                orientation: Orientation::Horizontal,
            },
            ShipPlacement {
                kind: ShipKind::Submarine,
                origin: Coord { x: 9, y: 5 },
                orientation: Orientation::Horizontal,
            },
            ShipPlacement {
                kind: ShipKind::Submarine,
                origin: Coord { x: 9, y: 9 },
                orientation: Orientation::Horizontal,
            },
        ]
    }

    #[test]
    fn guest_join_moves_to_placing_ships() {
        let mut state = GameState::new("ABC123".into(), "Alice".into(), false);
        state
            .apply(GameEvent::GuestJoined {
                name: "Bob".into(),
            })
            .unwrap();
        assert_eq!(state.phase, GamePhase::PlacingShips);
    }

    #[test]
    fn spectator_cannot_see_ships_during_battle() {
        let mut state = GameState::new("ABC123".into(), "Alice".into(), false);
        state
            .apply(GameEvent::GuestJoined {
                name: "Bob".into(),
            })
            .unwrap();
        state
            .apply(GameEvent::FleetPlaced {
                slot: PlayerSlot::One,
                ships: sample_fleet(),
            })
            .unwrap();
        state
            .apply(GameEvent::FleetPlaced {
                slot: PlayerSlot::Two,
                ships: sample_fleet(),
            })
            .unwrap();

        let view = state.public_state(ViewerRole::Spectator, None, true, true);
        assert!(view
            .player_one_board
            .iter()
            .flatten()
            .all(|cell| *cell != CellState::Ship));
        assert!(view
            .player_two_board
            .iter()
            .flatten()
            .all(|cell| *cell != CellState::Ship));
    }

    #[test]
    fn spectator_sees_full_boards_when_finished() {
        let mut state = GameState::new("ABC123".into(), "Alice".into(), false);
        state
            .apply(GameEvent::GuestJoined {
                name: "Bob".into(),
            })
            .unwrap();
        state
            .apply(GameEvent::FleetPlaced {
                slot: PlayerSlot::One,
                ships: sample_fleet(),
            })
            .unwrap();
        state
            .apply(GameEvent::FleetPlaced {
                slot: PlayerSlot::Two,
                ships: sample_fleet(),
            })
            .unwrap();
        state.phase = GamePhase::Finished {
            winner: PlayerSlot::One,
        };

        let view = state.public_state(ViewerRole::Spectator, None, false, false);
        assert!(view
            .player_one_board
            .iter()
            .flatten()
            .any(|cell| *cell == CellState::Ship));
    }
}
