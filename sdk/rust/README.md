# Program the Flag Rust SDK

[Browse the Rust API reference](API.md). It covers account operations, JSON requests, sessions and protocol types. For searchable methods, fields and enum variants, run `cargo doc --workspace --no-deps --locked` in the standalone checkout and open `target/doc/program_the_flag_sdk/index.html`.

Run the CPU match demo from the standalone SDK or Program the Flag monorepo root.

```sh
cargo run --locked -p program-the-flag-sdk --example demo
```

Use `PlayerClient` for terminal sign-in, match discovery, hosting, team reservations, tournaments, and practice. The demo prints a browser link when the match starts. The standalone checkout includes `PLAYER_GUIDE.md` with the player API workflows.

For tournaments, register your team in the bracket or through the SDK. To connect manually, use the URL, team ID, and key issued for your team. The controller example reconnects with those values across fixtures. For automatic fixture following with `run_tournament`, see the player guide in `PLAYER_GUIDE.md`.

Control a hosted team or the player team in a private practice arena using Tokio.
The SDK uses the same protocol-v2 types as the server. It accepts local `ws://`
and secure `wss://` endpoints. The TLS backend uses the platform trust store.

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
readiness in the lobby and moves its available units forward while running.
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
Commands return their sequence number. ACKs identify that number and an optional
applied tick. A score break contains a countdown with the scoring team IDs,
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
