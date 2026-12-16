# Rust SDK API reference

From the standalone checkout, run `cargo doc --workspace --no-deps --locked` and open `target/doc/program_the_flag_sdk/index.html`. Search methods, types, enum variants and fields. The workspace command also builds the protocol crate linked from the SDK's `protocol` module.

`player::PlayerClient::new(server)` accepts an HTTPS game origin or an HTTP loopback origin. The client holds one account session in memory. Await network operations and handle `player::PlayerError`. Its `Api` variant carries the HTTP status, service code and message. Other variants distinguish HTTP transport, invalid data and socket failures. Empty HTTP responses become `serde_json::Value::Null`.

## Host a match from JSON

With a signed-in account client named `api`, the following creates a match with reservable slots and prepares its host socket. The server accepts either a full `config` or overrides through `map` and `settings`. Combining those forms fails validation.

```rust
let setup = serde_json::json!({
    "access": {"visibility": "public"},
    "config": api.match_defaults().await?
});
let arena = api.create_match(&setup).await?;
let match_id = arena["matchId"].as_str().expect("created match ID");
let host = api.host(&arena)?;
```

The response includes `matchId`, `hostWebsocketPath`, `controllerWebsocketPath` and `watchPath`. Connect the host socket before sending commands. A player claims a team to receive its controller grant. End the match by ID when play finishes.

### JSON shapes used by the account client

Keys are case-sensitive. Keep identifiers and credentials as strings. The following fields are the ones a client needs to move from one operation to the next.

| Object | Fields used by a player |
| --- | --- |
| Match setup | Required `access` is `{"visibility":"public"}` or `{"visibility":"private","password":"private-game-password"}`. For overrides, use `settings` for top-level match settings and `map` for a map definition. |
| Match configuration | Includes `field: {width, height}`, simulation and broadcast rates (`tickRateHz`, `updateRateHz`), `maxInputRateHz`, `teams`, `roster`, `terrain`, `flagsPerTeam`, `jailLockSeconds`, `jailbreakCooldownSeconds` and `seed`. Each team has an `id`, `territory`, `jail` and flag bases. Read the current defaults before changing any values. |
| Field and terrain | Authored maps allow up to 9,000 units on each axis. The server generates terrain effects from the map's surface kinds. A manually configured field allows up to 10,000 units on each axis. Supply an `effect` for every non-wall terrain patch in a full configuration and omit it for walls. The SDK requests authored layouts on hosted connections. Use `terrain` for resolved patches even if `map` is absent. |
| Match listing | Pass the `gameId` to `join_match`. The server assigns an available team and returns its `teamId`. For an existing reservation, read `playerJoining.ownTeam.claimId` from `list_games`. |
| Reservation | `{teamId, name, color, claimId, controllerWebsocketPath, credential}`. Give the whole object to the controller factory. Keep the replacement identifiers returned when resuming. |
| Owned arena | `arenaId`, `kind`, `hostWebsocketPath`, `controllerWebsocketPath` and `teams[]`. Team entries expose `teamId`, `hasCredential` and, when applicable, `credentialVersion`. |
| Practice | Choose one setup. Use `{}` for the scripted course, `{"presetId":"obstacle-course"}` for an exercise, `{"mapId":"grass_field"}` for a built-in field, or `{"preset":{"tournamentId":"…","stage":0,"side":0}}` for a released stage. The response includes `arenaId`, both socket paths and `controllerCredential`. An ordinary reset takes `radius`, `topSpeed`, `forwardAcceleration`, `rearwardAcceleration`, `lateralAcceleration`, `angularAcceleration` and `flagSpeedMultiplier`. |
| Tournament setup | `event` has a `title`, four `stages` and optional `manualAdvancement`. Each stage includes a `name`. Its `settings` accepts only `seed`, `tickRateHz`, `updateRateHz`, `maxInputRateHz`, `jailLockSeconds`, `jailbreakCooldownSeconds` and `roster`. Use the stage's `map` to change the field or terrain. The top-level `access` controls visibility. |
| Full placement | Set `event.format` to `fullPlacement` to rank everyone. Omit it for single elimination. `standaloneGrandFinal` defaults to true in full placement and is enforced at 50 teams. `placementPreset` takes a stage name, map options and only `settings.roster`. It defaults to 125 × 76 with ten units per team. |
| Placement progression | A fixture’s `positions` array gives the bracket range. The lower bound exceeds one for placement matches. `tournament.event.positions` maps each team ID to its current range. Keep following after losses until participation is complete. Equal bounds in participation’s `positions` give the final rank. Use `placement: true` in a practice preset for a released placement stage. |
| Bracket detail | `tournament.rounds[stage][fixture]` holds teams, scores and the winner. `activeWave` is null or `{stage, fixtures}`. `liveFixtures[]` gives each arena's stage, index, watch path and phase. `myTeam` is null until registration. In group standings, `points` awards 3 for a win, 1 for a draw and 0 for a loss. The `captures` field sums all match points, including points for jailing the opposing roster. |
| Entrant progress | `{teamId, status, matchId, results, champion}`. Request a controller grant separately with `tournament_credential`. Status is `waiting`, `playable`, `eliminated` or `complete`. A non-null `matchId` identifies the current fixture. |

## Account client

All method names below belong to `PlayerClient`. JSON keys use camelCase in both requests and responses.

### Account and discovery

| Method | When to use it |
| --- | --- |
| `account` | Read account status, including enabled, signedIn and eventOrganizer. Call before prompting for credentials. |
| `signup` | Register with email, password and beta code, and retain the new session in this client. Success has an empty response body. |
| `login` | Sign in with email and password and retain the session in memory for subsequent account and host requests. Success has an empty response body. |
| `logout` | End the account session and clear its cookie. Success has an empty response body. |
| `list_games` | List visible games with gameId, gameType, visibility, player and spectator counts, and available joining or viewing paths. |
| `joinable_matches` | List lobbies where this account can reserve a team. Use `list_games` to find matches you already joined. |
| `owned_arenas` | List arenas owned by this account with arenaId, kind, socket paths and team credential versions. Use these to resume hosting or reopen a team. |
| `watch_link` | Mint a single-use spectator URL for a match you own, reserved, or play in a live fixture. Share the entire URL including its fragment. An unused link expires after five minutes. |

### Reserve or host a match

| Method | When to use it |
| --- | --- |
| `join_match` | Reserve the first open external team in a match lobby using an optional display name and the private match password if required. Returns teamId, name, claimId, controllerWebsocketPath and credential. |
| `connect_team` | Get a terminal key for your disconnected team using its current claimId. This replaces any previous terminal key and preserves the original controller key. |
| `resume_team` | Recover your reservation using the match ID and current claimId. Save the returned replacement claimId and credential for subsequent calls. |
| `leave_team` | Release your lobby reservation using the match ID and current claimId. Success has an empty response body. |
| `match_defaults` | Fetch the complete default match configuration, including field, teams, roster and rates. Use it as the starting configuration for a new match. |
| `create_match` | Host a match. Supply access, optional config from match defaults, and optional `claimTeam: { name? }` to reserve an external team for this account before listing. Returns matchId, watchPath, hostWebsocketPath, controllerWebsocketPath, and the playerTeam grant when requested. |
| `end_match` | Close the match identified by matchId and release the owner's hosting slot. Success has an empty response body. |
| `reopen_team` | As owner of a lobby, reopen a team slot using its current `credentialVersion`. A stale version fails the precondition. Success has an empty response body. |

### Practice

| Method | When to use it |
| --- | --- |
| `practice_presets` | Discover curated exercises and pass the selected id as `presetId` to `create_practice`. |
| `practice_maps` | List available built-in fields with their IDs and display names. |
| `practice_roster_size` | Preview runners per team. Pass an optional (tournament ID, stage index, side index) and private unlock grant. |
| `create_practice_with_grant` | Create Practice with a private tournament stage and its unlock grant. |
| `create_practice` | Create a practice lobby with `{}` or exactly one of `presetId`, `mapId` or `preset`. Add `"opponent":"cpu_advanced"` or `"opponent":"cpu_xtreme"` for a harder 1v1, built-in field or released stage. The controller must signal readiness to start. Returns arenaId, hostWebsocketPath, controllerWebsocketPath and controllerCredential. |
| `rotate_practice_credential` | Replace the owned practice arena's controller key. Pass the returned credential and the owned arena to the practice controller factory. |
| `end_practice` | Close the practice arena identified by arenaId and release the owner's slot. Success has an empty response body. |

### Socket factories

| Method | When to use it |
| --- | --- |
| `controller` | Create a team socket from a reservation or tournament grant containing controllerWebsocketPath, teamId and credential. |
| `practice_controller` | Create the player socket from a new practice arena's controllerWebsocketPath and controllerCredential, or supply a rotated grant with credential when resuming. |
| `host` | Create a host socket from an owned arena's hostWebsocketPath and the current account session. Connect it before sending host commands. |

### Enter or follow a tournament

| Method | When to use it |
| --- | --- |
| `list_tournaments` | List tournament summaries (id, title, visibility and registration state). Select the active or archived list and paginate with offset and limit. |
| `tournament` | Read bracket detail including tournament, myTeam, standings, activeWave, releasedStages and liveFixtures. Supply an unlock grant when private access requires it. |
| `unlock_tournament` | Exchange a private tournament password for a spectator/entry grant and its expiresInSeconds lifetime. |
| `enter_event` | Register the signed-in account's team under the supplied display name while registration is open. Returns updated bracket detail. |
| `enter_event_with_grant` | Register a team with an optional private tournament unlock grant. Returns updated bracket detail, including myTeam. |
| `tournament_credential` | Issue a reusable controller grant for your entrant with teamId, credential and controllerWebsocketPath. Request replacement only to revoke a previously issued key. Save the key when issued. |
| `participation` | Read your entrant's teamId, status, current matchId (when assigned), results and champion. Use it to follow the same team across fixtures. |
| `run_tournament` | Supply a roster builder, an async session/event handler and a progress callback. Drop the future to cancel. Returns the final participation state on elimination or completion. |

### Organize a tournament

| Method | When to use it |
| --- | --- |
| `owned_tournament` | Read the active tournament hosted by this account, or JSON null when there is none. |
| `create_tournament` | As organizer, create an event with event.title, four entries in event.stages, optional event.manualAdvancement, event.format, event.standaloneGrandFinal, event.placementPreset and access settings. Returns the tournament, including id, config and rounds. |
| `lock_registration` | As organizer, close registration and draw the event groups. Returns updated bracket detail. |
| `prepare_wave` | As organizer, provision the next wave's fixture arenas using its zero-based stage and a fixture index from activeWave. Returns updated bracket detail. |
| `start_wave` | As organizer, start the prepared wave using its zero-based stage and fixture index. Returns updated bracket detail. |
| `retry_event_fixture` | As organizer, request a retry for the specified zero-based stage and fixture index. Returns updated bracket detail. |
| `advance_stage` | As organizer, release the pending zero-based stage in a manually advanced event. Returns updated bracket detail. |
| `delete_tournament` | As organizer, end and archive the tournament by ID. Success has an empty response body. |

## Strategy runner

Pass a `runner::Strategy` to `runner::run`. Each callback receives `&runner::Context` with the assigned `team_id`, `team_name`, resolved `config` and server `tick`. If you construct a `Context` literal in a test, add `tick: 0` for the lobby or set the simulated tick for play. Existing strategies can omit `on_reset`.

| Callback | When it runs |
|---|---|
| `setup(state, context)` | In the lobby, including the first connection. The runner sends your formation and signals readiness. |
| `inputs(state, context)` | During running play only. Pausing stops calls. Resuming continues at the same simulation time. |
| `on_reset(ResetReason::Match, context)` | Once before setup when play returns to the lobby, including the next tournament fixture. If a reconnect misses the lobby, a lower first snapshot tick also signals a new match. |
| `on_reset(ResetReason::Round, context)` | On a `round_reset` event after a field reset, including an all-jailed reset without scoring. An ordinary point alone does not trigger it. No lobby setup follows. |

`context.elapsed_seconds()` divides the callback's server tick by the configured tick rate. It starts at zero in the lobby, freezes while paused and advances through score breaks. A round reset keeps match time. Callbacks may skip ticks. The round event can arrive after the corresponding snapshot, so the hook reports the event tick. Use a threshold such as `>= 3.0` to begin an attack.

For a three-second opening, insert this at the start of the starter’s `.map(|unit| {` closure in `inputs`. The early return applies to one free runner at a time. Once the wait ends, the existing sprint and return logic runs. Only a new match repeats the wait.

```rust
if context.elapsed_seconds() < 3.0 {
    return UnitInput {
        unit_id: unit.id.clone(),
        forward: 0.0, lateral: 0.0, turn: 0.0,
    };
}
```

## Real-time controller

Hosted controllers receive `ServerMessage::MatchResult` with the winner, decision and final team scores before the match closes. A late input can also receive a recoverable `match_finished` error. The strategy runner handles both signals automatically.

Use `Client::controller(url, team_id, credential)` or `Client::practice(url, credential)` for direct connections. `with_client_name` sets the join label and `team_id` exposes the selected team. Await `connect()` or `connect_with(ConnectOptions)` for a welcomed `Session`. Options take a `HeaderMap` and a `score_breaks` flag.

Each command that sends a game message returns its connection-local sequence on a successful send. Await `Session::next_event()` for the server's reply. Match a game command's sequence to `ServerMessage::Ack` or a recoverable `ServerMessage::Error`. A successful `ping` produces `ServerMessage::Pong`, which you match by nonce. Each `Event` carries a server tick and a typed message. A normal close yields `Ok(None)`. A fatal error ends the session with an `Error`. Use a fresh `player::LobbySetup` per session and feed its `apply` method each event to configure and ready a roster automatically.

| Command | Role and behavior |
| --- | --- |
| `configure_team` | Set your team's lobby display name and unit names, starting positions and headings. Omitted fields keep their current values. During a round-ending countdown only formation changes are allowed. |
| `set_team_ready` | Set or clear your team's lobby readiness. In practice, setting true starts play, including after a reset. |
| `send_inputs` | Send a batch for your team during running play, once per unit ID. Each axis must be finite and within [-1, 1]. Refresh active controls within 250 ms of simulation time and respect maxInputRateHz. Hosted controllers automatically omit all-zero rows for verified rosters. |
| `configure_match` | As host, apply a complete match configuration in the lobby. Fetch the defaults before editing field, teams, roster or timing. |
| `start_match` | As host, start the simulation from the lobby. Inspect teamSetup first if you want to wait for players. |
| `pause_match` | As host, pause a running standard match and retain the current field state. |
| `resume_match` | As host, continue a paused standard match. |
| `reset_match` | As host, reset a standard match to its lobby, clearing scores and team readiness. |
| `reset_practice` | As practice host, reset the arena with the supplied radius, movement stats and flagSpeedMultiplier. Released-stage presets have fixed stats. |
| `ping` | Send a nonce to be echoed in a pong. Use the matching nonce to measure round-trip time. |
| `close` | Close this connection and release its transport. A subsequent connection starts a new command sequence. |

Every accepted batch replaces all previous controls. Omitted units become neutral. When every ID belongs to the current roster, an all-neutral batch still sends `inputs: []` in hosted matches and tournaments. The SDK keeps nonzero commands even for jailed units.

The SDK keeps every row in Practice, before the first roster snapshot, after a configuration change until the next roster snapshot, and when a batch is too large or contains an unknown or opposing unit. This preserves server validation. Duplicate IDs and invalid axes still fail locally before filtering.

### Browser Local Practice

Use the configured team command from Local Practice with the standard strategy runner. The browser supplies the loopback invitation, trusted origin and team ID through the launch environment. The capture tutorial opens the demo in your browser and pairs automatically with its single-player listener. The printed code is a fallback for manual pairing.

## Protocol types and units

Open `protocol` in rustdoc for the full index of configuration types, enums, messages, geometry helpers and protocol limits. Use `ClientMessage` and `ServerMessage` to inspect the payload carried by each wire message.

- **Steering.** `UnitInput` identifies one roster unit. All three axes are finite values from −1 to 1. Positive forward accelerates along its facing, positive lateral accelerates toward its local right, and positive turn rotates clockwise. Batch distinct owned units in a single command.
- **State.** `StateSnapshot` contains the phase, scores, team connections, units and flags at the event tick. `state.clock: Option<MatchClock>` gives `overtime` and `seconds_remaining`. Each `TeamScore.flag_pickups` includes all successful steals. Untimed games have no clock. `UnitState` positions use field units, velocities use field units per second, and heading uses radians. World X increases right and Y down. A heading of zero faces right. Use the optional carrying flag ID on a unit or the optional carrier ID on a flag to track possession.
- **Jailbreak cooldown.** `state.jailbreak_cooldown_ticks` maps the owning team ID of each unavailable jail to its remaining active ticks. The cooldown lasts 15 seconds by default (minimum 1). Every free unit still inside when it ends goes to jail. The Match Feed reports the start and expiry. See “Tagging and jail” in the checkout’s `GAME.md`.
- **Hazards.** A unit that enters hazardous terrain returns any carried flag to base and goes to an opposing jail. With three or more teams each opposing jail is equally likely. The `terrain_hazard` event marks the impact point. The usual jail lock and rescue rules apply. If all units are jailed in solo practice or a match with three or more teams, expect a `round_reset` after one second without a score.
- **Setup.** `UnitSetup` uses actual snapshot unit IDs. A starting position is a world-space center inside team territory. An optional starting rotation sets the heading in radians, clockwise from positive X. `ConfigureTeamPayload` can update the team name or selected units. Changing setup clears lobby readiness.
- **Replies.** `AckPayload` identifies the accepted sequence. For inputs it also gives the earliest eligible simulation tick. A newer batch from the same team can supersede the inputs before that tick. `PongPayload` echoes the ping nonce. An absent countdown in `ScoreBreakPayload` clears the score-break display.
