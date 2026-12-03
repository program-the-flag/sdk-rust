# Program the Flag Rust SDK

Edit `bot/controller.rs` in the standalone checkout and run `cargo run --bin ptf` to open the player TUI with your bot selected. Choose **Play against CPU** for a default match with a live score and clock, or **Practice with this bot** for solo drills. Sign in or create a beta account, then press Enter on **Watch in browser**. In Practice, change the turn input in `bot/controller.rs` from zero to `0.75` and choose **Rebuild and restart my bot**.

For an official tournament, run `cargo run --locked --bin ptf -- enter TOURNAMENT_ID` from this checkout. The command builds your edited starter, registers or resumes your team, and waits for fixtures. For headless sign-in or a team key already issued by the website, see the [tournament launch instructions](PLAYER_GUIDE.md#enter-or-resume-from-a-terminal).

Your starter receives each fixture's resolved terrain and roster through `context.config.as_ref()`. Use the current unit radius for wall clearance when planning a route. [Read the fixture map](BOT_CONTRACT.md#read-the-fixture-map).

[Browse the Rust API reference](API.md). It covers account operations, JSON requests, sessions and protocol types. For searchable methods, fields and enum variants, run `cargo doc --workspace --no-deps --locked` in the standalone checkout and open `target/doc/program_the_flag_sdk/index.html`.

## Play from this SDK

For a local game, set `PTF_SERVER_URL` to the origin of the player's homepage. Run `cargo fetch --locked` from this checkout, then choose a journey.

```sh
cargo run --locked -p program-the-flag-sdk --example demo -- practice
cargo run --locked -p program-the-flag-sdk --example demo -- host
cargo run --locked -p program-the-flag-sdk --example demo -- join LOBBY_ID
```

Edit `controls` in `sdk/rust/examples/demo.rs` to change your strategy. Use the watch URL printed by the command. Keep the process running until you finish watching. Ctrl+C releases the Practice arena or hosted match. A guest needs a separate single-use link (`--guest-link`).

Join accepts the full ID or the unique eight-character ID in Games and obtains a fresh team key. To play again, run the same controller with the new ID. For an existing reservation, Games provides a command with your private environment. Pass `--replace` only to revoke its current key and disconnect its bot. Private lobbies accept `PTF_MATCH_PASSWORD`. See [player workflows](PLAYER_GUIDE.md).

The website has walkthroughs for [Practice](https://programtheflag.dev/how-to-play.html#practice), [hosting](https://programtheflag.dev/how-to-play.html#host), and [joining](https://programtheflag.dev/how-to-play.html#connect). For a local game, open those paths on your local origin.

The demo moves the first unit on your team in a circle on open grass. It sends steady forward and turn inputs, and waits while that unit is jailed.

To build a strategy for the shared `ptf` CLI, use `runner::run(strategy).await`.
See `BOT_CONTRACT.md` in the export for the launch contract.

For tournaments, register your team in the bracket or through the SDK. To connect manually, use the URL, team ID, and key issued for your team. The controller example reconnects with those values across fixtures. For automatic fixture following with `run_tournament`, see the player guide in `PLAYER_GUIDE.md`.

Control a hosted team or the player team in a private practice arena using Tokio.
The SDK uses the same protocol-v2 types as the server. It accepts local `ws://`
and secure `wss://` endpoints. The TLS backend uses the platform trust store.

## Browser-local Practice

Sign in and open [Local Practice](https://programtheflag.dev/local_practice). Choose a map, then run `cargo run --example controller -- --local-practice` from the SDK checkout. Paste the printed code, choose **Connect bot**, and allow loopback access. The example joins the lobby, signals readiness, and moves units while you watch in the same tab. For your own strategy, accept a session and run your usual event loop.

```rust
let listener = program_the_flag_sdk::local_practice::Listener::bind().await?;
println!("Pairing code: {}", listener.code());
let client = program_the_flag_sdk::Client::local_practice();
let mut session = listener.accept(&client).await?;
```

## Run the example

Use Rust 1.99.1 or newer. Sign in to `programtheflag.dev` with your Program the
Flag account and reserve a team in Games. From the repository root, run the
example with the controller URL, team ID, and credential for your team. For a
host-managed team, get the connection details from the host.

```sh
PTF_URL=wss://programtheflag.dev/ws/v2/matches/MATCH_ID/controller \
PTF_CREDENTIAL=TEAM_CREDENTIAL PTF_TEAM_ID=red \
cargo run -p program-the-flag-sdk --example controller
```

For practice, set `PTF_ROLE=practice` and use the practice endpoint and
credential. The example picks the `player` team automatically. It signals
readiness in the lobby and moves one unit in a circle while running.
The practice page provides the command with the arena's values filled in.

## Write a controller

With your bot project next to the standalone `sdk-rust` checkout, add the SDK as a path dependency. For a monorepo checkout, use `../program-the-flag/sdk/rust`.

```toml
[dependencies]
program-the-flag-sdk = { path = "../sdk-rust/sdk/rust" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust
use program_the_flag_sdk::{Client, ConnectOptions, protocol::{MatchPhase, ServerMessage}};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::practice(std::env::var("PTF_URL")?, std::env::var("PTF_CREDENTIAL")?);
    let options = ConnectOptions { score_breaks: true, ..Default::default() };
    let mut session = client.connect_with(options).await?;
    session.ping("bot-ping").await?;

    let mut ready_sent = false;
    while let Some(event) = session.next_event().await? {
        match event.message {
            ServerMessage::StateSnapshot(state) => {
                if state.phase == MatchPhase::Lobby && !ready_sent {
                    session.set_team_ready(true).await?;
                }
                ready_sent = state.phase == MatchPhase::Lobby;
            }
            ServerMessage::Ack(ack) => println!("Acknowledged command {}", ack.acknowledged_sequence),
            ServerMessage::Pong(pong) => println!("Pong {} at tick {}", pong.nonce, event.tick),
            ServerMessage::ScoreBreak(score) => println!("Countdown {:?}", score.countdown),
            ServerMessage::Error(error) => eprintln!("{}: {}", error.code, error.message),
            _ => {}
        }
    }
    Ok(())
}
```

For hosted matches, use `Client::controller(url, team_id, credential)` with
an externally controlled team. Both constructors send the supplied credential
in the WebSocket upgrade and join message. Hosted controllers also send the
percent-encoded team ID in the upgrade. Both constructors support `with_client_name`.
Use `connect().await?` for default options.

A session becomes available after the server welcomes the requested role and
team. Read `ServerMessage::MatchConfig` and `StateSnapshot` in the event loop.
In the lobby, use `configure_team` with unit IDs from the snapshot, wait for
the next configuration to confirm the setup, then call `set_team_ready(true)`.
The host starts hosted matches. Every Practice arena starts when its player
controller signals readiness. A Practice reset preserves your team setup and
returns to the lobby, where your controller must signal readiness again.

While running, call `send_inputs` with a vector of `protocol::UnitInput`.
Refresh active controls about every 100 ms, within the configured maximum input
rate. The server neutralizes stale inputs after 250 ms of simulation time.
Commands return their sequence number. An input ACK identifies that sequence and the
earliest eligible simulation tick. A newer batch from your team can supersede the
accepted inputs before that tick. A successful ping returns a pong with your nonce.
A score break contains a countdown with the scoring team IDs,
seconds remaining, and field-reset flag. `None` clears the break.

A round-ending capture opens a five-second placement window. Use the team
configuration command with unit IDs and starting positions during the countdown.
The next formation becomes visible with two seconds left. Units keep their last
custom start or line up in the middle of their territory. Other captures pause
play for three seconds.

Normal peer closure ends the loop. Recoverable server errors arrive as events.
A rejected join or fatal server error returns `Error::Rejected` with the server
payload. Transport and protocol failures have separate error variants. Call
`session.close().await?` to leave, or call `connect` again on the client to
start a fresh session.

Run `cargo test --locked -p program-the-flag-sdk` from the repository root.

## Build and test

Use Rust 1.99.1 or newer. From the standalone repository root, run `cargo test --workspace --locked` and `cargo build --locked -p program-the-flag-sdk --examples`. The `protocol` module provides wire types and client helpers. Server-side config validation, match normalization and defaults, terrain effects, and spawn formation are implemented by the game server. Fetch authoritative defaults via `PlayerClient::match_defaults`.
