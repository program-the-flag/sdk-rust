# Program the Flag player guide

Use a `PlayerClient` to sign in, host or enter games, and connect your bot. Each SDK includes a demo that starts a match against the built-in CPU and prints a spectator link.

The demos use `https://programtheflag.dev` by default. Press Enter to sign in with your Program the Flag account email and password. Type `signup` to create an account with a beta key. Set `PTF_SERVER_URL` for another beta service or a local development server. Set `PTF_DEMO_SECONDS` to change the playing time. Ctrl+C ends the demo's arena. If your account already hosts a match, the demo reports the server's quota error.

## Find a team and play

The account client retains its session in memory. Server-returned paths resolve against the configured server. The SDK supplies the account session on host connections and the team credential on controller connections.

```js
import { PlayerClient } from "@program-the-flag/node-sdk";

const api = new PlayerClient();
await api.login(email, password);
const [game] = await api.joinableMatches();
if (!game) throw new Error("No match has open teams");
const {teamId} = game.playerJoining.openTeams[0];
const reservation = await api.joinMatch(game.gameId, teamId, "Runners", matchPassword);
const bot = api.controller(reservation);
bot.lobbySetup = state => ({
  name: "Runners",
  units: [{unitId: state.units.find(u => u.teamId === teamId).id, name: "Scout"}],
});
bot.onSnapshot = state => {
  if (state.phase === "running") bot.sendInputs(yourStrategy(state, teamId));
};
await bot.connect();
```

Pass the private match password when required. Refresh the game list if another player takes the slot. To recover a reservation, read `playerJoining.ownTeam.claimId` from `listGames()` and call `resumeTeam`. This returns a new claim ID and controller credential. Use the new claim ID for subsequent operations. Use the original credential to reconnect a disconnected bot when you still have it. Use `leaveTeam` to release a lobby reservation.

Java exposes the same operations with Jackson `JsonNode` results. Rust uses snake_case methods, async network operations, and `serde_json::Value` for HTTP payloads. Both have typed controller snapshots, inputs, and team setup. The demo in each SDK shows account prompts, acknowledged setup, the CPU opponent, scoring, and cleanup. Run it using the command in the SDK README.

## Host a match or practice

- **Match.** Fetch `matchDefaults`, edit the map, teams, roster, or game settings, and call `createMatch` with the configuration and access settings. Enable `playerJoining` for account reservations. For a host-managed slot, pass the arena and the issued team credential to `matchController`.
- **Host controls.** Call `host(arena)` and connect. Use `configureMatch` in the lobby, then `startMatch`, `pauseMatch`, `resumeMatch`, or `resetMatch`. An external team's ready signal is visible in `teamSetup`. Only the host starts an ordinary match. Use `ownedArenas` to recover the host connection and `endMatch` to release the match slot.
- **Team credentials.** Use `rotateCredential` to issue or replace a team key. For an open slot, pass `"*"` as the version to claim it conditionally. For an existing versioned slot, pass the version from the owned arena. `releaseCredential` releases the versioned slot. Replacing a key disconnects its previous controller.
- **Practice.** Call `createPractice` with `{}` for the scripted course, `{mapId}` for a built-in field, or `{preset: {tournamentId, stage, side}}` for a released event stage with fixed stats. Pass the created arena to `practiceController` (and `None` in Rust), or pass a resumed arena with its rotated grant. In the lobby, optionally configure the team and then call `setTeamReady(true)` (`set_team_ready(true)` in Rust). Send movement once the phase is `running`.
- **Practice resets and recovery.** The host can apply new unit stats with `resetPractice` on a scripted course or built-in field. The controller stays connected and keeps its team setup. Signal readiness again when the arena returns to the lobby. Use `ownedArenas`, `rotatePracticeCredential`, and `endPractice` to resume or clean up.
- **Viewing.** A match owner, reserved player, or entrant in the live fixture can call `watchLink(matchId)`. Open the full URL, including the part after `#`, to admit one guest spectator. It expires after five minutes if unused. An admitted spectator can continue watching the live match. Mint a fresh link for another viewer or reconnection.

A Practice arena created through the SDK can run headlessly, even if you later open it in the browser. For an arena created on the Practice page, keep that tab visible while you run your bot. Five continuous minutes in the background ends the arena. Closing or leaving the page gives you 15 seconds from the detected disconnect to return. After expiry, connect your bot using the new arena’s URL and credential.

## Host and enter tournaments

New tournaments use self-registration. The browser’s **Create team** button and `enterEvent` register a team in the same tournament. The browser’s **Get controller credential** button and `tournamentCredential` issue the same type of reusable key.

| Action | SDK calls |
| --- | --- |
| Discover | `listTournaments` for active or archived tournaments, `tournament` for bracket detail, `ownedTournament` to resume hosting. Private spectators can use `unlockTournament` and pass the returned grant to `tournament`. |
| Host | Call `createTournament({event: {title, stages, manualAdvancement}, access})`. Use `lockRegistration`, `prepareWave`, `startWave`, and `retryEventFixture`. The host starts each wave and the server records official results. For manual stage advancement, call `advanceStage(id, target)` when the next stage is pending. Wave requests take the zero-based stage and a fixture index from `activeWave`. |
| Register | Call `enterEvent(id, teamName)` while registration is open. For a private tournament, unlock it and pass the returned grant to registration (Rust uses `enter_event_with_grant`). The same account can retrieve its live fixture and results throughout the tournament. |
| Connect manually | Poll `participation(id)` for the account's team, completed results, status, and playable match ID. Issue the team key once with `tournamentCredential(id)` or use the details you already saved from the bracket. Keep the same controller details for reconnects, retries, and later fixtures. Request replacement explicitly if the key was lost. |
| Follow automatically | `runTournament` waits through byes, connects to the assigned arena, invokes the controller setup for replacement arenas and subsequent fixtures, reports progress, and returns on completion or elimination. `deleteTournament` is the organizer's operation to end and archive a tournament. |

```js
await api.runTournament(tournamentId, (bot, fixture) => {
  bot.lobbySetup = state => chooseSetup(state, fixture.teamId);
  bot.onSnapshot = state => {
    if (state.phase === "running") bot.sendInputs(yourStrategy(state, fixture.teamId));
  };
}, {onProgress: state => console.log(state.status, state.results)});
```

Java's runner takes controller-setup and progress callbacks and a credential-replacement flag. Install `bot.lobbySetup(...)` and `bot.onSnapshot(...)` in the setup callback. Rust's `run_tournament` takes the tournament ID, replacement flag, a roster-setup closure, an async controller event handler, and a progress callback. The SDK waits for the server to acknowledge setup before signaling readiness. Cancel using an abort signal in Node, a thread interruption in Java, or by dropping the runner future in Rust.

Let the runner issue the key when it first connects. If a key is already issued, connect manually with that key or enable the runner’s replacement option to revoke it and get a new one.
