# Battleship

A simple multiplayer Battleship game written in Rust.

- **Server** — standalone WebSocket server (runs on Linux)
- **Client** — Dioxus 0.7 UI for desktop, web, and Android

See [`android/README.md`](android/README.md) for building an APK.

Clients connect to the server using its IP address and port (for example `192.168.1.10:8080`).

## Prerequisites

- [Rust](https://rustup.rs/) (stable)
- [Dioxus CLI](https://dioxuslabs.com/learn/0.7/) for running the client:

  ```bash
  curl -fsSL https://dioxus.dev/install.sh | bash
  ```

### Linux desktop dependencies

The desktop client needs GTK and WebKit development libraries. On Ubuntu/Debian:

```bash
sudo apt install libgtk-3-dev libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev
```

If you do not want to install these yet, you can run the client in the browser with `dx serve --web` instead.

## Project layout

```
crates/
  shared/   # game rules and network protocol
  server/   # multiplayer server
  client/   # Dioxus UI
```

## Launch the server

From the project root:

```bash
cargo run -p battleship-server
```

The server listens on **all network interfaces** (`0.0.0.0`) on port **8080** by default.

To use a different port:

```bash
BATTLESHIP_PORT=9000 cargo run -p battleship-server
```

When it starts, you should see a log line like:

```
Clients should connect to ws://<server-ip>:8080/ws
```

Replace `<server-ip>` with the machine's LAN address (for example from `ip addr` or `hostname -I`).

Make sure the chosen port is open in your firewall if clients connect from other devices on the network.

## Launch the client on Linux / PC

Open a **second terminal**, go to the client crate, and start the desktop app:

```bash
cd crates/client
dx serve --desktop
```

`dx serve` builds the app and opens a window. After it starts:

1. Enter your name.
2. Enter the **server IP** (use `127.0.0.1` if the server runs on the same PC).
3. Enter the **port** (default `8080`).
4. Click **Create Game** or **Join Game** with a code.

### Alternative: run in the browser

If desktop dependencies are not installed:

```bash
cd crates/client
dx serve --web
```

Then open the URL printed by `dx` (usually `http://127.0.0.1:8080` for the dev UI — this is separate from the game server port).

## Playing a two-player game

1. Start the server on one machine (or locally for testing).
2. Start the client twice (two windows, or one desktop + one web, or two PCs on the same network).
3. **Player 1:** Create Game — check **Open for all** to list the lobby publicly, or leave it unchecked for a private passcode game.
4. **Player 2:** Click **Search Open Games** to browse public lobbies, or **Join with passcode** for private games.
5. Both players click **Randomize Fleet**, then take turns firing on the enemy grid.

## Quick local test

Terminal 1:

```bash
cargo run -p battleship-server
```

Terminal 2:

```bash
cd crates/client
dx serve --desktop
```

In the client lobby, leave the server as `127.0.0.1` and port `8080`, then create or join a game.
