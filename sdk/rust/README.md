# Program the Flag Rust SDK

[Game reference](../../GAME.md) · [What do you want your bot to do?](../../GAME.md#what-do-you-want-your-bot-to-do)

Working with a coding agent? See [controller instructions](../../AGENTS.md) for `bot/controller.rs`, offline checks and private Practice.

## Quickstart

Use Rust 1.99.1+ with Cargo. Run the following command from this checkout.

```sh
cargo run --locked --bin ptf -- local --default
```

Your browser opens a 2v2 Local Practice match on Grass Field against the CPU. Allow local network access if prompted. Play starts automatically without signing in. [How to Play](https://programtheflag.dev/how-to-play.html) shows a first edit to `bot/controller.rs`. Save, close the match tab and rerun the command to load changes.

## 1. Capture a flag in the browser demo

Open the [capture demo](https://programtheflag.dev/documentation.html#demo). On the **Browser** tab, paste the three JavaScript blocks into the console in order. To try the same demo from the SDK, select its tab and run the command below from the standalone checkout. Use Rust 1.99.1 or newer.

```sh
cargo run --locked -p program-the-flag-sdk --example how-to-play-demo
```

The command opens the demo in your default browser and pairs automatically. Allow local network access if prompted. If needed, choose **Connect manually** in the SDK tab and paste the pairing code from your terminal. The bot joins, signals ready, picks up the flag, brakes, turns, and accelerates home. The demo strategy lives in `sdk/rust/examples/how-to-play-demo.rs`. When testing on another origin, use the command shown on that page.

## 2. Play your first match with the editable starter

The capture demo uses its own scripts. From this public SDK checkout, run `cargo run --bin ptf` to open the player menu. Choose **Local Practice** and allow local-network access in the browser if prompted. No account is required.

1. Select **Grass Field** (`grass_field`), two runners per team, Team 1 **External** and Team 2 **CPU**. Click **Apply settings** and check the roster and flags under **Applied settings**.
2. In the terminal, choose **Assign bot to …** and accept `bot/controller.rs`.
3. When your team is ready, click **Start match** in the browser. Watch North and South sprint toward the flag. The carrier brakes and turns before heading home.

## 3. Edit your bot and test it offline

Follow [Build your bot](https://programtheflag.dev/documentation.html#bot) to change only `return_with_flag` in `bot/controller.rs`. Save, click **Reset match** in the browser, choose **Restart …** in the terminal, then wait for **Ready** with a new connection number and start the match again. Compare the carrier’s running turn with the original stop. The lesson includes the original function to undo the edit.

After editing your strategy, run `cargo run --locked --bin ptf -- bot test` or choose **Bots → Test my bot**. The [offline check](../../PLAYER_GUIDE.md#test-your-bot) runs the actual controller through a match and tournament, including resets, disconnects and a new roster. Append the path to a trusted `bot.toml` to test a separate project.

## 4. Practice and compete

Run `cargo run --locked --bin ptf -- practice` to start hosted Practice on Grass Field with your edited bot. The CLI uses your active profile or `PTF_SERVER_URL` and prompts for sign-in when needed.

In the player menu, choose **Play against CPU** for a default match with a live score and clock, or **Practice with this bot** to choose a scripted course, built-in map, or released tournament preset. Sign in, review your controller and roster, then start Practice. Choose **Watch in browser** to see it run.

The runner calls `setup` in the lobby and `inputs` during play. Use `context.tick` or `context.elapsed_seconds()` to time an opening. Implement `on_reset` to clear memory on a new match or round. See the [strategy runner example](API.md#strategy-runner).

Already reserved a team in Games? In the player menu, check the server under **Profiles** (6), then press **4** for **Matches**. Sign in with the same account and select **Connect bot** for your match and team. Press Enter to start the bot. Your browser key stays valid.

In **Practice**, choose **Obstacle Course** or **1v1**, then **Start locally** or **Start online**. See [Practice exercises](../../PLAYER_GUIDE.md#practice-exercises). Run `cargo run --locked --bin ptf -- practice list` for IDs, `cargo run --locked --bin ptf -- practice --preset 1v1` for hosted play or `cargo run --locked --bin ptf -- local --preset obstacle-course` for browser-hosted play. The player API exposes `practice_presets()`. Supply the chosen ID as `presetId` when creating Practice.

For an official tournament, run `cargo run --locked --bin ptf -- tournament join TOURNAMENT_ID` from this checkout. For first registration, add `--team "Night Owls"` or save a default team name in **Profiles**. The command builds your edited starter, registers or resumes your team, and waits for fixtures. For headless sign-in or a team key already issued by the website, see the [tournament launch instructions](../../PLAYER_GUIDE.md#enter-or-resume-from-a-terminal).

Your starter receives each fixture's resolved terrain and roster through `context.config.as_ref()`. Use the current unit radius for wall clearance when planning a route. [Read the fixture map](../../BOT_CONTRACT.md#read-the-fixture-map).

[Browse the Rust API reference](API.md). It covers account operations, JSON requests, sessions and protocol types. For searchable methods, fields and enum variants, run `cargo doc --workspace --no-deps --locked` in the standalone checkout and open `target/doc/program_the_flag_sdk/index.html`.

## Host or join a match

For a local game, set `PTF_SERVER_URL` to the origin of the player's homepage. Run `cargo fetch --locked` from this checkout, then choose a journey.

```sh
cargo run --locked --bin ptf -- match host
cargo run --locked --bin ptf -- match join LOBBY_ID
```

Join accepts the full ID or the unique eight-character ID in Games and obtains a fresh team key. To play again, run the same controller with the new ID. For an existing reservation, Games provides a command with your private environment. Pass `--replace` only to revoke its current key and disconnect its bot. Set `PTF_TEAM_NAME` for a custom team name and `PTF_MATCH_PASSWORD` for a private lobby. See [player workflows](../../PLAYER_GUIDE.md).

The website has walkthroughs for [Practice](https://programtheflag.dev/documentation.html#practice), [hosting](https://programtheflag.dev/documentation.html#host), and [joining](https://programtheflag.dev/documentation.html#connect). For a local game, open those paths on your local origin.

To build a strategy for the shared `ptf` CLI, use `runner::run(strategy).await`.
See `BOT_CONTRACT.md` in the export for the launch contract.

For tournaments, register your team in the bracket or through the SDK. To connect manually, use the URL, team ID, and key issued for your team. The SDK runner reconnects with those values across fixtures. For automatic fixture following with `run_tournament`, see the player guide in `PLAYER_GUIDE.md`.

Control a hosted team or the player team in a private practice arena using Tokio.
The SDK uses the same protocol-v2 types as the server. It accepts local `ws://`
and secure `wss://` endpoints. The TLS backend uses the platform trust store.

## Browser-local Practice

Open [Local Practice](https://programtheflag.dev/practice/local/). Select a map, set **Runners per team** and choose **External**, **CPU**, **CPU - Advanced** or **xtreme-CPU** for each team, then click **Apply settings**. Open **Connect bot** for your team, select Rust, and click **Copy command**. The browser starts waiting automatically. Run the command from this checkout. If you copy the text manually or clipboard access fails, return to the browser and click **Connect**. It runs your strategy in `bot/controller.rs`. Allow local-network access and wait for **Ready** before clicking **Start match**. **Reset match** keeps the current process running. To load edits, choose **Reconnect edited bot**, stop the old process if needed and run the fresh command. Check that the connection number changes. Each external team can use a separate checkout. The **Local Practice** action in `ptf` can also manage all of your projects in one terminal.

## Connect to a reserved team

In **Games → Connect your bot** or **Online Practice → Run your controller**, copy the Rust command for your shell. Run it in this checkout to start `bot/controller.rs`. Keep the command private. The SDK runner handles setup, readiness, input pacing and reconnection.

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
The host starts hosted matches. Online Practice starts when its player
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

### Automatic omission of neutral controls

In hosted matches and tournaments, `send_inputs` automatically omits rows
with three zero axes when every ID belongs to your current roster. Keep
your usual input cadence. Each accepted batch clears previous commands for
omitted units. If all commands are neutral, the SDK still sends an empty batch.

On every `inputs` call, return one command per free unit on your team, even
while waiting. Set all three axes to zero for neutral units. Returning an empty vector
from the strategy skips the entire send. The runner handles input pacing.

```rust
// Build one command per unit from the current snapshot.
use program_the_flag_sdk::protocol::UnitInput;
let commands = state.units.iter()
    .filter(|unit| unit.team_id == session.team_id())
    .map(|unit| UnitInput {
        unit_id: unit.id.clone(),
        forward: if unit.jailed { 0.0 } else { 0.5 },
        lateral: 0.0,
        turn: 0.0,
    })
    .collect();
// Send even when everyone is idle so old controls are released.
let sequence = session.send_inputs(commands).await?;
```

Nonzero commands for jailed units stay in the batch. The SDK keeps every
row in Practice, while awaiting a roster snapshot after connecting or
reconfiguration, and for oversized batches or unknown and opposing IDs.
Duplicate IDs and invalid axes still fail locally before filtering.

## Hosted CPU teams

A team's `controller_type` defaults to `ControllerType::External`. A host can
choose `ControllerType::Cpu`, `ControllerType::CpuAdvanced` or `ControllerType::CpuXtreme` in the lobby.
All three reject external joins with `cpu_team` and record their inputs in replays.

## Build and test

Run `cargo test --locked -p program-the-flag-sdk` from the repository root.

Use Rust 1.99.1 or newer. From the standalone repository root, run `cargo test --workspace --locked` and `cargo build --locked -p program-the-flag-sdk --examples`. The `protocol` module provides wire types and client helpers. Server-side config validation, match normalization and defaults, terrain effects, and spawn formation are implemented by the game server. Fetch authoritative defaults via `PlayerClient::match_defaults`.
