# Rust SDK API reference

From the standalone checkout, run `cargo doc --workspace --no-deps --locked` and open `target/doc/program_the_flag_sdk/index.html`. Search methods, types, enum variants and fields. The workspace command also builds the protocol crate linked from the SDK's `protocol` module.

`player::PlayerClient::new(server)` accepts an HTTPS game origin or an HTTP loopback origin. The client holds one account session in memory. Await network operations and handle `player::PlayerError`. Its `Api` variant carries the HTTP status, service code and message. Other variants distinguish HTTP transport, invalid data and socket failures. Empty HTTP responses become `serde_json::Value::Null`.

## Host a match from JSON

With a signed-in account client named `api`, the following creates a match with reservable slots and prepares its host socket. The server accepts either a full `config` or overrides through `map` and `settings`. Combining those forms fails validation.

```rust
let setup = serde_json::json!({
    "access": {"visibility": "public"},
    "playerJoining": true,
    "config": api.match_defaults().await?
});
let arena = api.create_match(&setup).await?;
let match_id = arena["matchId"].as_str().expect("created match ID");
let host = api.host(&arena)?;
```

The response includes `matchId`, `hostWebsocketPath`, `controllerWebsocketPath`, `watchPath` and `controllerCredentials`. Each issued team key contains `teamId` and `credential`, and may include `credentialVersion`. Pass the whole response to the host factory and connect it before sending commands. When play finishes, close the socket and end the match using its ID to release the hosting slot. A bot joining through player reservations uses the grant returned by the join operation.

### JSON shapes used by the account client

Keys are case-sensitive. Keep identifiers and credentials as strings. The following fields are the ones a client needs to move from one operation to the next.

| Object | Fields used by a player |
| --- | --- |
| Match setup | Required `access` is `{"visibility":"public"}` or `{"visibility":"private","password":"private-game-password"}`. Set `playerJoining` to enable reservations. For overrides, use `settings` for top-level match settings and `map` for a map definition. |
| Match configuration | Includes `field: {width, height}`, simulation and broadcast rates (`tickRateHz`, `updateRateHz`), `maxInputRateHz`, `teams`, `roster`, `terrain`, `flagsPerTeam`, `jailLockSeconds` and `seed`. Each team has an `id`, `territory`, `jail` and flag bases. Read the current defaults before changing any values. |
| Field and terrain | Authored maps allow up to 9,000 units on each axis. The server generates terrain effects from the map's surface kinds. A manually configured field allows up to 10,000 units on each axis. Supply an `effect` for every non-wall terrain patch in a full configuration and omit it for walls. |
| Match listing | Select `gameId` from the listing and `teamId` from `playerJoining.openTeams[]`. Your reservation, when present, is `playerJoining.ownTeam` with a `claimId`. |
| Reservation | `{teamId, name, claimId, controllerWebsocketPath, credential}`. Give the whole object to the controller factory. Keep the replacement identifiers returned when resuming. |
| Owned arena | `arenaId`, `kind`, `hostWebsocketPath`, `controllerWebsocketPath` and `teams[]`. Team entries expose `teamId`, `hasCredential` and, when applicable, `credentialVersion` and `playerClaimed`. |
| Practice | Create a lobby with `{}` for the scripted course, `{"mapId":"grass_field"}` for a built-in field, or `{"preset":{"tournamentId":"…","stage":0,"side":0}}` for a released stage. The response includes `arenaId`, both socket paths and `controllerCredential`. An ordinary reset takes `radius`, `topSpeed`, `forwardAcceleration`, `rearwardAcceleration`, `lateralAcceleration`, `angularAcceleration` and `flagSpeedMultiplier`. |
| Tournament setup | `event` has a `title`, four `stages` and optional `manualAdvancement`. Each stage includes a `name`. Its `settings` accepts only `seed`, `tickRateHz`, `updateRateHz`, `maxInputRateHz`, `jailLockSeconds` and `roster`. Use the stage's `map` to change the field or terrain. The top-level `access` controls visibility. |
| Bracket detail | `tournament.rounds[stage][fixture]` holds teams, scores and the winner. `activeWave` is null or `{stage, fixtures}`. `liveFixtures[]` gives each arena's stage, index, watch path and phase. `myTeam` is null until registration. |
| Entrant progress | `{teamId, status, matchId, results, champion, tournamentCredential}`. Status is `waiting`, `playable`, `eliminated` or `complete`. A non-null `matchId` identifies the current fixture. |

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
| `joinable_matches` | List match lobbies with available reservations. Choose a gameId and a teamId from playerJoining.openTeams before joining. |
| `owned_arenas` | List arenas owned by this account with arenaId, kind, socket paths and team credential versions. Use these to resume hosting or rotate a key. |
| `watch_link` | Mint a single-use spectator URL for a match you own, reserved, or play in a live fixture. Share the entire URL including its fragment. An unused link expires after five minutes. |

### Reserve or host a match

| Method | When to use it |
| --- | --- |
| `join_match` | Reserve an open teamId in a match lobby using a display name and the private match password if required. Returns teamId, name, claimId, controllerWebsocketPath and credential. |
| `resume_team` | Recover your reservation using the match ID and current claimId. Save the returned replacement claimId and credential for subsequent calls. |
| `leave_team` | Release your lobby reservation using the match ID and current claimId. Success has an empty response body. |
| `match_defaults` | Fetch the complete default match configuration, including field, teams, roster and rates. Use it as the starting configuration for a new match. |
| `create_match` | Host a match. Supply access, optional config from match defaults, and playerJoining to open reservations. Returns matchId, watchPath, hostWebsocketPath, controllerWebsocketPath and controllerCredentials. |
| `end_match` | Close the match identified by matchId and release the owner's hosting slot. Success has an empty response body. |
| `rotate_credential` | Issue a team key as match owner. With `playerJoining` enabled, use `Some("*")` to claim only an open slot, the current `credentialVersion` to replace that key, or `None` for unconditional rotation. The response includes the new version. With `playerJoining` disabled (the default), rotation ignores the condition and returns only `teamId` and `credential`. Replacing a key disconnects its previous controller. |
| `release_credential` | As owner of a lobby with `playerJoining` enabled, reopen a team slot using its current `credentialVersion`. A stale version fails the precondition. Success has an empty response body. |

### Practice

| Method | When to use it |
| --- | --- |
| `create_practice` | Create a practice lobby. Use an empty object for the scripted course, mapId for a built-in field, or a released stage preset. The controller must signal readiness to start. Returns arenaId, hostWebsocketPath, controllerWebsocketPath and controllerCredential. |
| `rotate_practice_credential` | Replace the owned practice arena's controller key. Pass the returned credential and the owned arena to the practice controller factory. |
| `end_practice` | Close the practice arena identified by arenaId and release the owner's slot. Success has an empty response body. |

### Socket factories

| Method | When to use it |
| --- | --- |
| `controller` | Create a team socket from a reservation or tournament grant containing controllerWebsocketPath, teamId and credential. |
| `match_controller` | Create a team socket from a hosted match's controllerWebsocketPath and a credential containing teamId and credential. |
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
| `create_tournament` | As organizer, create an event with event.title, four entries in event.stages, optional event.manualAdvancement and access settings. Returns the tournament, including id, config and rounds. |
| `lock_registration` | As organizer, close registration and draw the event groups. Returns updated bracket detail. |
| `prepare_wave` | As organizer, provision the next wave's fixture arenas using its zero-based stage and a fixture index from activeWave. Returns updated bracket detail. |
| `start_wave` | As organizer, start the prepared wave using its zero-based stage and fixture index. Returns updated bracket detail. |
| `retry_event_fixture` | As organizer, request a retry for the specified zero-based stage and fixture index. Returns updated bracket detail. |
| `advance_stage` | As organizer, release the pending zero-based stage in a manually advanced event. Returns updated bracket detail. |
| `delete_tournament` | As organizer, end and archive the tournament by ID. Success has an empty response body. |

## Real-time controller

Use `Client::controller(url, team_id, credential)` or `Client::practice(url, credential)` for direct connections. `with_client_name` sets the join label and `team_id` exposes the selected team. Await `connect()` or `connect_with(ConnectOptions)` for a welcomed `Session`. Options take a `HeaderMap` and a `score_breaks` flag.

Each command that sends a game message returns its connection-local sequence on a successful send. Await `Session::next_event()` for the server's reply. Match a game command's sequence to `ServerMessage::Ack` or a recoverable `ServerMessage::Error`. A successful `ping` produces `ServerMessage::Pong`, which you match by nonce. Each `Event` carries a server tick and a typed message. A normal close yields `Ok(None)`. A fatal error ends the session with an `Error`. Use a fresh `player::LobbySetup` per session and feed its `apply` method each event to configure and ready a roster automatically.

| Command | Role and behavior |
| --- | --- |
| `configure_team` | Set your team's lobby display name and unit names or starting positions. Omitted fields keep their current values. During a round-ending countdown only starting-position changes are allowed. |
| `set_team_ready` | Set or clear your team's lobby readiness. In practice, setting true starts play, including after a reset. |
| `send_inputs` | Send a batch for your team during running play, once per unit ID. Each axis must be finite and within [-1, 1]. Refresh active controls within 250 ms of simulation time and respect maxInputRateHz. |
| `configure_match` | As host, apply a complete match configuration in the lobby. Fetch the defaults before editing field, teams, roster or timing. |
| `start_match` | As host, start the simulation from the lobby. Inspect teamSetup first if you want to wait for players. |
| `pause_match` | As host, pause a running standard match and retain the current field state. |
| `resume_match` | As host, continue a paused standard match. |
| `reset_match` | As host, reset a standard match to its lobby, clearing scores and team readiness. |
| `reset_practice` | As practice host, reset the arena with the supplied radius, movement stats and flagSpeedMultiplier. Released-stage presets have fixed stats. |
| `ping` | Send a nonce to be echoed in a pong. Use the matching nonce to measure round-trip time. |
| `close` | Close this connection and release its transport. A subsequent connection starts a new command sequence. |

### Browser Local Practice

Call `local_practice::Listener::bind().await?` and display `listener.code()`. For a development page use `Listener::for_origin(origin)` with its exact origin. Pass `&Client::local_practice()` to `listener.accept(...).await?` to receive the usual `Session`. Read the roster, optionally configure your team, send readiness and use the same event loop for movement. Dropping the listener before pairing cancels the invitation.

## Protocol types and units

Open `protocol` in rustdoc for the full index of configuration types, enums, messages, geometry helpers and protocol limits. Use `ClientMessage` and `ServerMessage` to inspect the payload carried by each wire message.

- **Steering.** `UnitInput` identifies one roster unit. All three axes are finite values from −1 to 1. Positive forward accelerates along its facing, positive lateral accelerates toward its local right, and positive turn rotates clockwise. Batch distinct owned units in a single command.
- **State.** `StateSnapshot` contains the phase, scores, team connections, units and flags at the event tick. `UnitState` positions use field units, velocities use field units per second, and heading uses radians. World X increases right and Y down. A heading of zero faces right. Use the optional carrying flag ID on a unit or the optional carrier ID on a flag to track possession.
- **Setup.** `UnitSetup` uses actual snapshot unit IDs. A starting position is a world-space center inside team territory. `ConfigureTeamPayload` can update the team name or selected units. Changing setup clears lobby readiness.
- **Replies.** `AckPayload` identifies the accepted sequence. For inputs it also gives the earliest eligible simulation tick. A newer batch from the same team can supersede the inputs before that tick. `PongPayload` echoes the ping nonce. An absent countdown in `ScoreBreakPayload` clears the score-break display.
