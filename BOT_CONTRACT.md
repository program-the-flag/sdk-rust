# Running a bot with the Program the Flag CLI

In an SDK checkout, use the [game reference](GAME.md) to choose between strategy callbacks and client commands. The [player guide](PLAYER_GUIDE.md) covers launching, testing and reconnecting.

SDK checkouts include a starter bot in `bot/`. Open the TUI with `npm run play` (Node), `./gradlew play` (Java), or `cargo run --bin ptf` (Rust). The launcher selects that checkout's controller. Use the following manifest format for custom projects.

Create a sibling directory from the matching checkout. Choose one command.

| SDK | Initialize |
| --- | --- |
| Node.js | `npm ci` then `npm run play -- bot init --sdk node ../my-bot` |
| Java | `./gradlew play bot init --sdk java ../my-bot` |
| Rust | `cargo run --locked --bin ptf -- bot init --sdk rust ../my-bot` |

The launcher finds its own SDK or checks the current directory. Node builds and packs the local SDK. Java and Rust link to the checkout, so keep it in place. For a different SDK location, add `--sdk-path PATH` before the destination. Supply the built npm tarball for Node or the checkout directory for Java and Rust.

Edit its controller, then select its `bot.toml` in the Bots tab. In the Node
project, run `npm install` once before selecting it. The CLI builds or checks
the selected controller before it reserves a team or starts practice.

Existing bots can provide a manifest:

```toml
version = 1
name = "Flag runners"
working_directory = "."
build = ["node", "--check", "controller.mjs"]
launch = ["node", "controller.mjs"]
```

The working directory and executable paths such as `./target/debug/my-bot`
are resolved relative to the manifest. A bare executable name uses PATH.
Arguments are passed as separate values and interpreted by the executable,
with the selected working directory as its current directory. Omit `build`
when the controller is already built. Only run manifests you trust.

The bot receives the following environment values:

| Name | Meaning |
| --- | --- |
| `PTF_URL` | Controller WebSocket URL |
| `PTF_CREDENTIAL` | Controller credential scoped to the arena or tournament |
| `PTF_TEAM_ID` | Team ID, or `player` for practice |
| `PTF_ROLE` | `controller`, `practice`, or `tournament` |
| `PTF_TEAM_NAME` | Team display name selected by the player |

The CLI supplies the five connection settings only when starting the bot.
It removes `PTF_EMAIL`, `PTF_PASSWORD`, `PTF_EVENT_PASSWORD` and
`PTF_MATCH_PASSWORD` from both the build and launch environments.
The account session stays in the CLI. Avoid printing connection credentials
or committing them in your project.

The SDK runners handle the WebSocket, lobby setup, readiness acknowledgement,
input pacing, and reconnecting across tournament fixtures. Supply an
`inputs` callback. Team setup and reset handling are optional.
In Node use `runBot`, in Java use `BotRunner.run`, and in
Rust implement `runner::Strategy` and call `runner::run`.

## Controller lifecycle

| What happens | What the runner calls |
| --- | --- |
| First lobby | `setup(state, context)` to choose a formation and team name |
| Running | `inputs(state, context)` on eligible snapshots, including during score breaks |
| Overtime | Continue sending inputs. Check the [period clock and pickup totals](GAME.md#overtime) on each snapshot. Drifting flags can cross borders. |
| Match ends | A normal runner reports `complete` and exits successfully. A tournament runner follows the next fixture with the same key. |
| Pause and resume | No inputs while paused. Decisions resume with the same match clock. |
| Field resets during play | The round hook when the `round_reset` event arrives. No lobby setup. |
| Host resets after play or a new fixture opens | The match hook before the new lobby's `setup`, even if the reset event arrives late |

| SDK | Reset hook | Match / round reasons | Simulation time |
| --- | --- | --- | --- |
| Node.js | `onReset(reason, context)` | `"match"` / `"round"` | `context.tick`, `context.elapsedSeconds` |
| Java | `onReset(reason, context)` | `BotRunner.ResetReason.MATCH` / `ROUND` | `context.tick()`, `context.elapsedSeconds()` |
| Rust | `on_reset(&mut self, reason, context)` | `runner::ResetReason::Match` / `Round` | `context.tick`, `context.elapsed_seconds()` |

Time in seconds is the server tick divided by the fixture's tick rate. It starts at zero in the lobby, freezes on pause and advances through score breaks. A round reset keeps the match clock. Use the context on each call because the runner can skip ticks. The reset hook receives the event tick for a round. The snapshot for that tick can arrive first. Scoring without a field reset leaves the hook untouched.

For [formation changes after a capture](GAME.md#can-i-change-team-positions-after-a-flag-is-captured), subscribe to score breaks on a lower-level client. The placement window closes before the round hook runs.

Custom controllers can request `matchResult=1` on the WebSocket URL. A `match_result` message confirms completion. A recoverable `match_finished` response to a late input also confirms completion. A connection loss alone can happen during play, so keep reconnecting in that case.

The runner keeps the strategy instance across reconnects. A reconnect to ongoing play keeps your memory. If the first snapshot on reconnection has a lower tick than the last match and the lobby was missed, the match hook receives that snapshot's time before play continues.

For a timed opening, check elapsed time for every free runner before choosing the usual sprint or return command. Send neutral controls for the first three simulation seconds. A match reset repeats the wait automatically. The clock continues through a round reset.

For example, a Node strategy can also clear a saved target at the start of each new match while keeping it across rounds.

```js
let targetId;

export function onReset(reason) {
  if (reason === "match") targetId = undefined;
}
```

On every `inputs` call, return one command for each free unit on your team,
even while waiting. Set `forward`, `lateral` and `turn` to zero for neutral
units. The runner handles input pacing. Several simulation ticks can pass
between calls.

| What your strategy returns | What the runner sends |
| --- | --- |
| Commands with all three axes zero | One batch that releases the previous controls |
| An empty list or vector | No batch. Previous controls can remain active until they expire. |

Each accepted batch clears prior controls for omitted units. In hosted matches
and tournaments, the SDK can omit verified neutral rows, so an all-neutral
decision can reach the server as `inputs: []`. Practice keeps explicit rows.

## Runner status

With `runner_status = true` in the manifest, a runner reports status by
writing one line at a time to stdout. For example:

```text
PTF_STATUS {"version":1,"event":"connected"}
PTF_STATUS {"version":1,"event":"ready"}
```

The other connection events are `disconnected`, `waiting`, `complete`, and `error`. For timed runs with `PTF_MATCH_SECONDS`, SDK runners send a `score` event with the `scores` array on the first running snapshot and after each score change. Timing begins on the first such event.
Ordinary stdout and stderr appear in Logs. Custom controller processes can
omit `runner_status` and rely on process and log status.

## Test an executable

Run `ptf bot test [PATH]` with a starter or a trusted `bot.toml`. Without a path, the CLI uses the launcher selection, a starter or manifest in the current directory, or the selected profile bot. `ptf bot check` only checks the build. The full test exits successfully when every required check passes. A build error, failed test, cancellation or local server error returns a nonzero status.

The test uses the same five connection settings as a live session. It observes HTTP and WebSocket traffic directly, so a custom process needs no test hooks or status messages. Your controller must accept loopback `ws://` connections. Only test trusted projects. Build and launch commands execute with your local permissions.

1. With `PTF_ROLE=controller`, join the assigned team. If you send setup, wait for its acknowledgement before signalling ready. Send at least one valid input batch within three seconds of each playable segment, including after a pause, round reset, host reset and reconnect. Neutral batches count.
2. With `PTF_ROLE=tournament`, keep the same process, URL, team ID and key across fixtures. Retry HTTP 409 and 503 after a delay. A HEAD probe returns 204 when you can open a socket. Direct WebSocket upgrades also work. Exit successfully on 410.
3. In a separate controller launch, HTTP 401 is intentional. Exit with a failure status instead of retrying a rejected credential.

The local server scripts snapshots and acknowledgements. Use a real match or Practice to verify physics and network performance. The suite does not sign in, reserve a team or register for an event.

## Read the fixture map

The snapshot’s `jailbreakCooldownTicks` maps each unavailable jail owner to its remaining active ticks. After a successful rescue, steer out before the timer reaches zero or the unit goes to jail. The host sets `jailbreakCooldownSeconds` (default 15, minimum 1). See [Tagging and jail](GAME.md#tagging-and-jail).

The runner supplies the current resolved configuration to setup and input callbacks. Read it again on a new fixture. Terrain contains both sides of the actual field, and roster entries give unit radii. Use the bounds to decide how much clearance your own route needs.

On hosted connections the SDKs request the period clock, pickup totals and jail timers with `stateFrame=4` and authored maps with `asymmetricMaps=1` and `diagonalJails=1`. Treat `config.map` as optional. Local Practice can omit the authored map on asymmetric fields. The resolved `terrain` and `teams` give the actual patches, flag positions and jails in either case.

Node:

```js
const { field, terrain, roster } = context.config;
const walls = terrain.filter(patch => patch.kind === "wall").map(patch => patch.bounds);
const radius = roster[0].radius;
```

Java:

```java
var config = context.config();
var field = config.path("field");
var radius = config.path("roster").get(0).path("radius").asDouble();
for (var patch : config.path("terrain")) {
    if (patch.path("kind").asText().equals("wall")) {
        var bounds = patch.path("bounds");
        // bounds contains x, y, width and height in field units.
    }
}
```

Rust:

```rust
if let Some(config) = &context.config {
    let field = &config.field;
    let radius = config.roster[0].radius;
    let walls = config.terrain.iter().filter(|p| p.kind == program_the_flag_sdk::protocol::TerrainKind::Wall);
    for wall in walls { let bounds = wall.bounds; }
}
```
