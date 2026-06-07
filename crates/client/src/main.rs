mod network;

use battleship_shared::{
    CellState, ClientMessage, Coord, GamePhase, ManualPlacement, OpenGame, PlacementClick,
    PublicGameState, ServerMessage, BOARD_SIZE,
};
use dioxus::prelude::*;
use network::{
    ensure_connection, GameClient, DEFAULT_SERVER_HOST, DEFAULT_SERVER_PORT,
};
use std::collections::HashSet;

const MAIN_CSS: Asset = asset!("/assets/main.css");

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    let player_name = use_signal(String::new);
    let join_code = use_signal(String::new);
    let open_to_all = use_signal(|| false);
    let server_host = use_signal(|| DEFAULT_SERVER_HOST.to_string());
    let server_port = use_signal(|| DEFAULT_SERVER_PORT.to_string());
    let mut game_state = use_signal(|| None::<PublicGameState>);
    let mut prev_your_board = use_signal(|| None::<[[CellState; BOARD_SIZE]; BOARD_SIZE]>);
    let mut opponent_fire_animations = use_signal(HashSet::<(u8, u8)>::new);
    let mut open_games = use_signal(Vec::<OpenGame>::new);
    let mut error = use_signal(String::new);
    let mut inbox = use_signal(|| None::<ServerMessage>);
    let client = use_signal(|| None::<GameClient>);
    let connected_url = use_signal(|| None::<String>);

    use_effect(move || {
        match inbox() {
            Some(ServerMessage::State(state)) => {
                error.set(String::new());
                track_opponent_shots(
                    prev_your_board(),
                    state.your_board,
                    opponent_fire_animations,
                );
                prev_your_board.set(Some(state.your_board));
                game_state.set(Some(state));
                inbox.set(None);
            }
            Some(ServerMessage::OpenGames(games)) => {
                error.set(String::new());
                open_games.set(games);
                inbox.set(None);
            }
            Some(ServerMessage::Error { message }) => {
                error.set(message);
                inbox.set(None);
            }
            None => {}
        }
    });

    rsx! {
        document::Link { rel: "stylesheet", href: MAIN_CSS }

        div { class: "app",
            h1 { "Battleship" }
            p { class: "subtitle", "Rust + Dioxus multiplayer" }

            if let Some(state) = game_state() {
                GameView {
                    state,
                    client,
                    error,
                    opponent_fire_animations,
                }
            } else {
                LobbyView {
                    player_name,
                    join_code,
                    open_to_all,
                    open_games,
                    server_host,
                    server_port,
                    error,
                    client,
                    connected_url,
                    inbox,
                }
            }
        }
    }
}

#[component]
fn LobbyView(
    mut player_name: Signal<String>,
    mut join_code: Signal<String>,
    mut open_to_all: Signal<bool>,
    mut open_games: Signal<Vec<OpenGame>>,
    mut server_host: Signal<String>,
    mut server_port: Signal<String>,
    mut error: Signal<String>,
    client: Signal<Option<GameClient>>,
    connected_url: Signal<Option<String>>,
    inbox: Signal<Option<ServerMessage>>,
) -> Element {
    rsx! {
        div { class: "card",
            div { class: "row",
                input {
                    placeholder: "Your name",
                    value: "{player_name}",
                    oninput: move |event| player_name.set(event.value()),
                }
            }
            p { class: "status", "Server address (Linux host IP on your network)" }
            div { class: "row",
                input {
                    placeholder: "Server IP (e.g. 192.168.1.10)",
                    value: "{server_host}",
                    oninput: move |event| server_host.set(event.value()),
                }
                input {
                    class: "port-input",
                    placeholder: "Port",
                    value: "{server_port}",
                    oninput: move |event| server_port.set(event.value()),
                }
            }

            div { class: "section",
                h2 { class: "section-title", "Create a game" }
                label { class: "checkbox-row",
                    input {
                        r#type: "checkbox",
                        checked: open_to_all(),
                        oninput: move |event| open_to_all.set(event.checked()),
                    }
                    "Open for all (no passcode needed to find this game)"
                }
                div { class: "row",
                    button {
                        disabled: player_name.read().trim().is_empty(),
                        onclick: move |_| async move {
                            error.set(String::new());
                            if let Err(message) = ensure_connection(
                                client,
                                connected_url,
                                &server_host.read(),
                                &server_port.read(),
                                inbox,
                            ) {
                                error.set(message);
                                return;
                            }
                            if let Some(client) = client.read().clone() {
                                client
                                    .send_when_ready(ClientMessage::CreateGame {
                                        player_name: player_name.read().trim().to_string(),
                                        open_to_all: open_to_all(),
                                    })
                                    .await;
                            }
                        },
                        "Create Game"
                    }
                }
            }

            div { class: "section",
                h2 { class: "section-title", "Find open games" }
                p { class: "status", "Browse public lobbies created by other players." }
                div { class: "row",
                    button {
                        class: "secondary",
                        disabled: player_name.read().trim().is_empty(),
                        onclick: move |_| async move {
                            error.set(String::new());
                            open_games.set(Vec::new());
                            if let Err(message) = ensure_connection(
                                client,
                                connected_url,
                                &server_host.read(),
                                &server_port.read(),
                                inbox,
                            ) {
                                error.set(message);
                                return;
                            }
                            if let Some(client) = client.read().clone() {
                                client
                                    .send_when_ready(ClientMessage::ListOpenGames)
                                    .await;
                            }
                        },
                        "Search Open Games"
                    }
                }
                if open_games.read().is_empty() {
                    p { class: "status", "No open games yet. Try searching again." }
                } else {
                    div { class: "open-games-list",
                        for game in open_games() {
                            {
                                let join_code = game.code.clone();
                                let row_key = join_code.clone();
                                let host_name = game.host_name.clone();
                                rsx! {
                                    div { class: "open-game-row", key: "{row_key}",
                                        div { class: "open-game-info",
                                            span { class: "open-game-host", "{host_name}" }
                                            span { class: "open-game-meta", "Public lobby" }
                                        }
                                        button {
                                            disabled: player_name.read().trim().is_empty(),
                                            onclick: {
                                                let join_code = join_code.clone();
                                                move |_| {
                                                    let code = join_code.clone();
                                                    spawn(async move {
                                                        error.set(String::new());
                                                        if let Some(client) = client.read().clone() {
                                                            client
                                                                .send_when_ready(ClientMessage::JoinGame {
                                                                    code,
                                                                    player_name: player_name.read().trim().to_string(),
                                                                })
                                                                .await;
                                                        }
                                                    });
                                                }
                                            },
                                            "Join"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            div { class: "section",
                h2 { class: "section-title", "Join with passcode" }
                p { class: "status", "For private games, enter the code shared by the host." }
                div { class: "row",
                    input {
                        placeholder: "Join code",
                        value: "{join_code}",
                        oninput: move |event| join_code.set(event.value().to_uppercase()),
                    }
                    button {
                        class: "secondary",
                        disabled: player_name.read().trim().is_empty() || join_code.read().trim().is_empty(),
                        onclick: move |_| async move {
                            error.set(String::new());
                            if let Err(message) = ensure_connection(
                                client,
                                connected_url,
                                &server_host.read(),
                                &server_port.read(),
                                inbox,
                            ) {
                                error.set(message);
                                return;
                            }
                            if let Some(client) = client.read().clone() {
                                client
                                    .send_when_ready(ClientMessage::JoinGame {
                                        code: join_code.read().trim().to_string(),
                                        player_name: player_name.read().trim().to_string(),
                                    })
                                    .await;
                            }
                        },
                        "Join Game"
                    }
                }
            }

            if !error.read().is_empty() {
                p { class: "error", "{error}" }
            }
        }
    }
}

#[component]
fn GameView(
    state: PublicGameState,
    client: Signal<Option<GameClient>>,
    error: Signal<String>,
    opponent_fire_animations: Signal<HashSet<(u8, u8)>>,
) -> Element {
    let placing = state.phase == GamePhase::PlacingShips && !state.you_ready;
    let mut placement = use_signal(ManualPlacement::new);
    let hover_coord = use_signal(|| None::<Coord>);
    let mut placement_warning = use_signal(String::new);

    let status = phase_message(&state, placing);
    let is_my_turn = state.phase == GamePhase::InProgress && state.turn == Some(state.your_slot);
    let can_fire = is_my_turn;

    rsx! {
        if let GamePhase::Finished { winner } = state.phase {
            div {
                class: if winner == state.your_slot { "banner win" } else { "banner lose" },
                if winner == state.your_slot {
                    "You sank the enemy fleet. Victory!"
                } else {
                    "Your fleet was destroyed. Defeat."
                }
            }
        } else {
            div { class: "banner", "{status}" }
        }

        div { class: "card",
            p { class: "status",
                if state.open_to_all {
                    span { class: "badge-open", "Open lobby" }
                    " · "
                }
                "Game code: "
                span { class: "game-code", "{state.code}" }
            }
            p { class: "status",
                "Players: {state.player_one_name}"
                if let Some(name) = &state.player_two_name {
                    " vs {name}"
                } else {
                    " vs waiting..."
                }
            }
            if placing {
                {
                    let label = placement.read().status_label();
                    let placed = placement.read().placed_count();
                    let total = placement.read().fleet_size();
                    let orientation = placement.read().orientation_label();
                    let complete = placement.read().is_complete();
                    let no_space = !placement.read().has_space_for_next() && !complete;
                    rsx! {
                        p { class: "placement-status", "{label}" }
                        p { class: "status", "Ships placed: {placed} / {total}" }
                        if no_space {
                            p { class: "warning",
                                "No valid space left for the next ship. Move or remove ships to continue."
                            }
                        }
                        if !placement_warning.read().is_empty() {
                            p { class: "warning", "{placement_warning}" }
                        }
                        div { class: "row placement-controls",
                            button {
                                class: "secondary",
                                disabled: !complete && placement.read().active_kind().is_none(),
                                onclick: move |_| {
                                    placement.write().toggle_orientation();
                                    placement_warning.set(String::new());
                                },
                                "Pivot ({orientation})"
                            }
                            button {
                                class: "secondary",
                                onclick: move |_| {
                                    placement.write().apply_random_fleet();
                                    placement_warning.set(String::new());
                                },
                                "Random Layout"
                            }
                            button {
                                onclick: move |_| {
                                    if let Some(client) = client.read().clone() {
                                        client.send(ClientMessage::RandomFleet);
                                    }
                                },
                                "Randomize & Ready"
                            }
                            button {
                                disabled: !complete,
                                onclick: move |_| {
                                    if let Some(client) = client.read().clone() {
                                        let ships = placement.read().ships().to_vec();
                                        client.send(ClientMessage::PlaceShips { ships });
                                    }
                                },
                                "Confirm Fleet"
                            }
                        }
                    }
                }
            }
        }

        div { class: "boards",
            if placing {
                PlacementBoard {
                    placement,
                    hover_coord,
                    placement_warning,
                }
            } else {
                BoardPanel {
                    title: "Your Fleet",
                    cells: state.your_board,
                    interactive: false,
                    highlight_turn: is_my_turn,
                    fire_animations: opponent_fire_animations,
                    client,
                }
            }
            BoardPanel {
                title: "Enemy Waters",
                cells: state.opponent_board,
                interactive: can_fire,
                highlight_turn: false,
                client,
            }
        }

        if !error.read().is_empty() {
            p { class: "error", "{error}" }
        }
    }
}

#[component]
fn PlacementBoard(
    mut placement: Signal<ManualPlacement>,
    mut hover_coord: Signal<Option<Coord>>,
    mut placement_warning: Signal<String>,
) -> Element {
    let cells = placement.read().board_cells();
    let hover = hover_coord();

    rsx! {
        div { class: "card",
            h2 { class: "board-title", "Your Fleet" }
            div {
                class: "grid placement-grid",
                onmouseleave: move |_| hover_coord.set(None),
                for y in 0..BOARD_SIZE {
                    for x in 0..BOARD_SIZE {
                        {
                            let coord = Coord {
                                x: x as u8,
                                y: y as u8,
                            };
                            let cell = cells[y][x];
                            let class = placement_cell_class(
                                &placement.read(),
                                cell,
                                coord,
                                hover,
                            );
                            rsx! {
                                div {
                                    key: "{x}-{y}",
                                    class: "{class}",
                                    onmouseenter: move |_| {
                                        let snapped = placement.read().preview_origin(coord);
                                        hover_coord.set(Some(snapped));
                                    },
                                    onclick: move |_| {
                                        let result = placement.write().handle_cell_click(coord);
                                        match result {
                                            Ok(PlacementClick::Selected(_)) => {
                                                placement_warning.set(String::new());
                                                if let Some(origin) = placement.read().selected_ship_origin()
                                                {
                                                    hover_coord.set(Some(origin));
                                                }
                                            }
                                            Ok(_) => placement_warning.set(String::new()),
                                            Err(message) => placement_warning.set(message),
                                        }
                                    },
                                }
                            }
                        }
                    }
                }
            }
            p { class: "placement-hint",
                "Click a cell to place the ship origin. Tap a placed ship to select and move it."
            }
        }
    }
}

fn placement_cell_class(
    placement: &ManualPlacement,
    cell: CellState,
    coord: Coord,
    hover: Option<Coord>,
) -> String {
    let mut classes = vec!["cell".to_string()];

    if placement.is_cell_selected(coord) {
        classes.push("ship-selected".into());
    } else if cell == CellState::Ship {
        classes.push("ship".into());
    }

    if let Some(valid) = placement.is_cell_preview(coord, hover) {
        classes.push(if valid {
            "preview-valid".into()
        } else {
            "preview-invalid".into()
        });
    } else if placement.active_kind().is_some() {
        classes.push("placement-clickable".into());
    }

    classes.join(" ")
}

#[component]
fn BoardPanel(
    title: &'static str,
    cells: [[CellState; BOARD_SIZE]; BOARD_SIZE],
    interactive: bool,
    highlight_turn: bool,
    client: Signal<Option<GameClient>>,
    #[props(default)] fire_animations: Option<Signal<HashSet<(u8, u8)>>>,
) -> Element {
    let animating = fire_animations.map(|signal| signal()).unwrap_or_default();
    let panel_class = if highlight_turn {
        "card board-my-turn"
    } else {
        "card"
    };

    rsx! {
        div { class: "{panel_class}",
            h2 { class: "board-title", "{title}" }
            div { class: "grid",
                for y in 0..BOARD_SIZE {
                    for x in 0..BOARD_SIZE {
                        {
                            let cell = cells[y][x];
                            let is_animating = animating.contains(&(x as u8, y as u8));
                            let class = cell_class(cell, interactive, is_animating);
                            let fireable = cell_is_fireable(cell, interactive);
                            rsx! {
                                div {
                                    key: "{x}-{y}",
                                    class: "{class}",
                                    onclick: move |_| {
                                        if fireable {
                                            if let Some(client) = client.read().clone() {
                                                client.send(ClientMessage::Fire {
                                                    coord: Coord {
                                                        x: x as u8,
                                                        y: y as u8,
                                                    },
                                                });
                                            }
                                        }
                                    },
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn phase_message(state: &PublicGameState, placing: bool) -> String {
    match state.phase {
        GamePhase::WaitingForPlayers if state.open_to_all => {
            "Your open lobby is waiting for an opponent...".into()
        }
        GamePhase::WaitingForPlayers => "Waiting for an opponent to join...".into(),
        GamePhase::PlacingShips if placing => {
            "Place your fleet — largest ships first, then confirm.".into()
        }
        GamePhase::PlacingShips => "Waiting for your opponent to place ships...".into(),
        GamePhase::InProgress if state.turn == Some(state.your_slot) => "Your turn — fire!".into(),
        GamePhase::InProgress => "Opponent's turn...".into(),
        GamePhase::Finished { .. } => String::new(),
    }
}

fn cell_class(cell: CellState, interactive: bool, animating: bool) -> String {
    let mut classes = vec!["cell".to_string()];

    if animating {
        match cell {
            CellState::Hit => {
                classes.push("opp-fire-hit".into());
                return classes.join(" ");
            }
            CellState::Miss => {
                classes.push("opp-fire-miss".into());
                return classes.join(" ");
            }
            _ => {}
        }
    }

    match cell {
        CellState::Ship => classes.push("ship".into()),
        CellState::Miss => classes.push("miss".into()),
        CellState::Hit => classes.push("hit".into()),
        CellState::Excluded => classes.push("excluded".into()),
        CellState::Empty if interactive => classes.push("clickable".into()),
        CellState::Empty => {}
    }
    classes.join(" ")
}

fn track_opponent_shots(
    previous: Option<[[CellState; BOARD_SIZE]; BOARD_SIZE]>,
    current: [[CellState; BOARD_SIZE]; BOARD_SIZE],
    mut animations: Signal<HashSet<(u8, u8)>>,
) {
    let Some(previous) = previous else {
        return;
    };

    if previous == current {
        return;
    }

    for y in 0..BOARD_SIZE {
        for x in 0..BOARD_SIZE {
            let before = previous[y][x];
            let after = current[y][x];
            if before == after {
                continue;
            }
            if matches!(after, CellState::Hit | CellState::Miss) {
                let coord = (x as u8, y as u8);
                animations.write().insert(coord);
                spawn(async move {
                    sleep_ms(750).await;
                    animations.write().remove(&coord);
                });
            }
        }
    }
}

fn cell_is_fireable(cell: CellState, interactive: bool) -> bool {
    interactive && matches!(cell, CellState::Empty)
}

async fn sleep_ms(ms: u32) {
    #[cfg(target_arch = "wasm32")]
    {
        gloo_timers::future::TimeoutFuture::new(ms).await;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        tokio::time::sleep(std::time::Duration::from_millis(ms as u64)).await;
    }
}
