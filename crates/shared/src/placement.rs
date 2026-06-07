use crate::{
    is_valid_placement, ship_cells, Coord, Orientation, ShipKind, ShipPlacement, BOARD_SIZE, FLEET,
    CellState,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementAction {
    PlacedNext,
    Moved,
    Selected(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementClick {
    Selected(usize),
    PlacedNext,
    Moved,
}

#[derive(Debug, Clone)]
pub struct ManualPlacement {
    ships: Vec<ShipPlacement>,
    orientation: Orientation,
    selected: Option<usize>,
}

impl ManualPlacement {
    pub fn new() -> Self {
        Self {
            ships: Vec::new(),
            orientation: Orientation::Horizontal,
            selected: None,
        }
    }

    pub fn ships(&self) -> &[ShipPlacement] {
        &self.ships
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn orientation(&self) -> Orientation {
        self.orientation
    }

    pub fn toggle_orientation(&mut self) {
        self.orientation = match self.orientation {
            Orientation::Horizontal => Orientation::Vertical,
            Orientation::Vertical => Orientation::Horizontal,
        };
    }

    pub fn next_kind(&self) -> Option<ShipKind> {
        if self.selected.is_some() {
            return None;
        }
        FLEET.get(self.ships.len()).copied()
    }

    pub fn active_kind(&self) -> Option<ShipKind> {
        if let Some(index) = self.selected {
            return Some(self.ships[index].kind);
        }
        self.next_kind()
    }

    pub fn status_label(&self) -> String {
        if self.is_complete() {
            return "All ships placed — confirm or tap a ship to adjust.".into();
        }
        if let Some(index) = self.selected {
            let ship = &self.ships[index];
            return format!(
                "Moving {} — tap a valid origin or Pivot to rotate.",
                ship.kind.label()
            );
        }
        if let Some(kind) = self.next_kind() {
            return format!(
                "Place {} (length {}) — tap the grid, Pivot to rotate.",
                kind.label(),
                kind.length()
            );
        }
        "Fleet placement".into()
    }

    pub fn can_place_at(&self, origin: Coord) -> bool {
        let Some(kind) = self.active_kind() else {
            return false;
        };
        let candidate = ShipPlacement {
            kind,
            origin,
            orientation: self.orientation,
        };
        is_valid_placement(candidate, &self.existing_for_validation())
    }

    pub fn handle_cell_click(&mut self, coord: Coord) -> Result<PlacementClick, String> {
        if let Some(index) = self.ship_index_at(coord) {
            self.selected = Some(index);
            self.orientation = self.ships[index].orientation;
            // Activation behaves as if the player clicked the ship's origin cell.
            return Ok(PlacementClick::Selected(index));
        }

        match self.try_place_at(coord)? {
            PlacementAction::Moved => Ok(PlacementClick::Moved),
            PlacementAction::PlacedNext => Ok(PlacementClick::PlacedNext),
            PlacementAction::Selected(_) => unreachable!(),
        }
    }

    pub fn apply_random_fleet(&mut self) {
        self.ships = crate::Board::random_fleet();
        self.selected = None;
        self.orientation = Orientation::Horizontal;
    }

    pub fn orientation_label(&self) -> &'static str {
        match self.orientation {
            Orientation::Horizontal => "Horizontal",
            Orientation::Vertical => "Vertical",
        }
    }

    pub fn placed_count(&self) -> usize {
        self.ships.len()
    }

    pub fn fleet_size(&self) -> usize {
        FLEET.len()
    }

    pub fn is_cell_selected(&self, coord: Coord) -> bool {
        let Some(index) = self.selected else {
            return false;
        };
        ship_cells(self.ships[index])
            .iter()
            .any(|cell| *cell == coord)
    }

    pub fn is_cell_preview(&self, coord: Coord, hover: Option<Coord>) -> Option<bool> {
        let hover = hover?;
        let origin = self.preview_origin(hover);
        let preview = self.preview_cells_at(origin);
        if preview.iter().any(|c| *c == coord) {
            Some(self.can_place_at(origin))
        } else {
            None
        }
    }

    /// When hovering a selected ship, anchor the preview at its origin (left/top).
    pub fn preview_origin(&self, hover: Coord) -> Coord {
        if let Some(index) = self.selected {
            let ship = self.ships[index];
            if ship_cells(ship).iter().any(|cell| *cell == hover) {
                return ship.origin;
            }
        }
        hover
    }

    pub fn selected_ship_origin(&self) -> Option<Coord> {
        self.selected.map(|index| self.ships[index].origin)
    }

    pub fn try_place_at(&mut self, origin: Coord) -> Result<PlacementAction, String> {
        if !self.can_place_at(origin) {
            return Err("Invalid placement — ships cannot overlap or touch.".into());
        }

        let kind = self.active_kind().ok_or_else(|| "Fleet is already complete.".to_string())?;
        let ship = ShipPlacement {
            kind,
            origin,
            orientation: self.orientation,
        };

        if let Some(index) = self.selected.take() {
            self.ships[index] = ship;
            return Ok(PlacementAction::Moved);
        }

        self.ships.push(ship);
        Ok(PlacementAction::PlacedNext)
    }

    pub fn select_at(&mut self, coord: Coord) -> Option<PlacementAction> {
        let index = self.ship_index_at(coord)?;
        self.selected = Some(index);
        self.orientation = self.ships[index].orientation;
        Some(PlacementAction::Selected(index))
    }

    pub fn clear_selection(&mut self) {
        self.selected = None;
    }

    pub fn is_complete(&self) -> bool {
        self.ships.len() == FLEET.len() && crate::Board::place_fleet(&self.ships).is_ok()
    }

    pub fn has_space_for_next(&self) -> bool {
        let Some(kind) = self.next_kind() else {
            return true;
        };
        has_valid_placement_for(kind, &self.ships)
    }

    pub fn board_cells(&self) -> [[CellState; BOARD_SIZE]; BOARD_SIZE] {
        let mut cells = [[CellState::Empty; BOARD_SIZE]; BOARD_SIZE];
        for ship in &self.ships {
            for coord in ship_cells(*ship) {
                cells[coord.y as usize][coord.x as usize] = CellState::Ship;
            }
        }
        cells
    }

    pub fn preview_cells(&self, hover: Option<Coord>) -> Vec<Coord> {
        hover
            .map(|coord| self.preview_origin(coord))
            .map(|origin| self.preview_cells_at(origin))
            .unwrap_or_default()
    }

    fn preview_cells_at(&self, origin: Coord) -> Vec<Coord> {
        let Some(kind) = self.active_kind() else {
            return Vec::new();
        };
        ship_cells(ShipPlacement {
            kind,
            origin,
            orientation: self.orientation,
        })
    }

    fn existing_for_validation(&self) -> Vec<ShipPlacement> {
        if let Some(index) = self.selected {
            self.ships
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != index)
                .map(|(_, ship)| *ship)
                .collect()
        } else {
            self.ships.clone()
        }
    }

    fn ship_index_at(&self, coord: Coord) -> Option<usize> {
        self.ships.iter().position(|ship| {
            ship_cells(*ship)
                .iter()
                .any(|cell| *cell == coord)
        })
    }
}

pub fn has_valid_placement_for(kind: ShipKind, existing: &[ShipPlacement]) -> bool {
    for y in 0..BOARD_SIZE as u8 {
        for x in 0..BOARD_SIZE as u8 {
            for orientation in [Orientation::Horizontal, Orientation::Vertical] {
                let candidate = ShipPlacement {
                    kind,
                    origin: Coord { x, y },
                    orientation,
                };
                if is_valid_placement(candidate, existing) {
                    return true;
                }
            }
        }
    }
    false
}
