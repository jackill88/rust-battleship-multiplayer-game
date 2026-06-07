# Battleship Rules

## Overview

Battleship is a two-player strategy game played on paper. Each player has a hidden 10×10 grid containing a fleet of ships. Players take turns firing shots at the opponent's grid and attempt to sink all enemy ships.

The first player to destroy the entire opposing fleet wins.

---

## Fleet Composition

Each player places the following ships on their grid:

| Ship Type  | Length  | Quantity |
| ---------- | ------- | -------- |
| Battleship | 4 cells | 1        |
| Cruiser    | 3 cells | 2        |
| Destroyer  | 2 cells | 3        |
| Submarine  | 1 cell  | 4        |

Total: **10 ships occupying 20 cells**.

---

## Ship Placement Rules

Before the game begins, each player secretly places all ships on their own grid.

### Allowed Placement

* Ships may be placed either:

  * Horizontally, or
  * Vertically.
* Ships must occupy consecutive cells.

### Forbidden Placement

* Ships may **not** be placed diagonally.
* Ships may **not** overlap.
* Ships may **not** touch each other in any way.

  * No side-to-side contact.
  * No corner-to-corner (diagonal) contact.

Example:

Valid:

```
X X X

      X
      X
```

Invalid (diagonal contact):

```
X

  X
```

Invalid (side contact):

```
X X
X
```

---

## Gameplay

Players take turns firing at coordinates on the opponent's grid.

Example coordinates:

* A1
* B7
* J10

The defending player reports the result of the shot:

* **Miss** — no ship occupies the targeted cell.
* **Hit** — a ship occupies the targeted cell, but the ship is not yet completely destroyed.
* **Sunk** — the shot destroys the last remaining intact cell of a ship.

Players should mark all shots on their tracking grid.

---

## Extra Turn After a Hit

If a player scores a **Hit** or **Sunk**, they immediately take another shot.

A player's turn ends only after a **Miss**.

---

## Sinking Ships

A ship is considered sunk when all of its cells have been hit.

Since ships cannot touch each other, once a ship is sunk, all surrounding cells (including diagonals) are known to contain no ships and may be marked accordingly if desired.

---

## Winning the Game

A player wins immediately after sinking the opponent's last remaining ship.

The winner is the first player to destroy all 10 enemy ships.
