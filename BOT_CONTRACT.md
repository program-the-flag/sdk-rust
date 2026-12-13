# Running a bot with the Program the Flag CLI

SDK checkouts include a starter bot in `bot/`. Open the TUI with `npm run play` (Node), `./gradlew play` (Java), or `cargo run --bin ptf` (Rust). The launcher selects that checkout's controller. Use the following manifest format for custom projects.

Run `ptf bot init --sdk node|java|rust PATH` to start a controller project.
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
`inputs` callback and optionally a `setup` callback that returns the team
configuration. In Node use `runBot`, in Java use `BotRunner.run`, and in
Rust implement `runner::Strategy` and call `runner::run`.

Return a command with all three axes zero to release a unit's controls.
Each accepted batch clears prior controls for all omitted units. In hosted
matches and tournaments the SDK automatically removes verified neutral rows.
An all-neutral decision still sends one batch. Returning an empty list from
the strategy skips that decision entirely. Practice keeps explicit rows.

With `runner_status = true` in the manifest, a runner reports status by
writing one line at a time to stdout. For example:

```text
PTF_STATUS {"version":1,"event":"connected"}
PTF_STATUS {"version":1,"event":"ready"}
```

The other events are `disconnected`, `waiting`, `complete`, and `error`.
Ordinary stdout and stderr appear in Logs. Custom controller processes can
omit `runner_status` and rely on process and log status.

## Read the fixture map

The runner supplies the current resolved configuration to setup and input callbacks. Read it again on a new fixture. Terrain contains both sides of the actual field, and roster entries give unit radii. Use the bounds to decide how much clearance your own route needs.

On hosted connections the SDKs request authored maps with `asymmetricMaps=1` and `diagonalJails=1`. Treat `config.map` as optional. Local Practice can omit the authored map on asymmetric fields. The resolved `terrain` and `teams` give the actual patches, flag positions and jails in either case.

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
