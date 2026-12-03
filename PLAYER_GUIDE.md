# Program the Flag player guide

## Practice, host or join

The demo moves the first unit on your team in a circle on open grass. It sends steady forward and turn inputs, and waits while that unit is jailed.

Run these commands from the standalone SDK checkout. For a local game, set `PTF_SERVER_URL` to the homepage origin first. The SDK uses the automatic local identity when configured.

| SDK | Prepare | Practice | Host vs CPU | Join a named lobby |
|---|---|---|---|---|
| Node.js | `npm ci` | `npm run demo -- practice` | `npm run demo -- host` | `npm run demo -- join LOBBY_ID` |
| Java | `gradle installDist` | `build/install/ptf-demo/bin/ptf-demo practice` | `build/install/ptf-demo/bin/ptf-demo host` | `build/install/ptf-demo/bin/ptf-demo join LOBBY_ID` |
| Rust | `cargo fetch --locked` | `cargo run --locked -p program-the-flag-sdk --example demo -- practice` | `cargo run --locked -p program-the-flag-sdk --example demo -- host` | `cargo run --locked -p program-the-flag-sdk --example demo -- join LOBBY_ID` |

Use the full lobby ID or the unique eight-character ID shown in Games. The join command reserves an available external team, signals ready, and waits for the host. For a new match, rerun with its ID. Set `PTF_MATCH_PASSWORD` if required. If already reserved, copy the launch command from **Games → Connect your bot**. Use `--replace` only when you intend to revoke the existing key and disconnect its bot.

Open **Watch your match** or **Watch practice** in your browser with the same account. You can reopen that URL while the arena is live. For a guest, choose **Create a guest link** in the match console, or add `--guest-link` when launching the demo. Each guest link admits one viewer. Keep the controller running. Ctrl+C releases arenas created by this command. A timed run uses `PTF_DEMO_SECONDS`.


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
let interval = 100, nextInput = 0;
bot.onConfig = cfg => { interval = 1000 / Math.min(20, cfg.maxInputRateHz); };
bot.onSnapshot = state => {
  const now = performance.now();
  if (state.phase !== "running" || now < nextInput) return;
  nextInput = now + interval;
  bot.sendInputs(yourStrategy(state, teamId));
};
await bot.connect();
```

Pass the private match password when required. Refresh the game list if another player takes the slot. To recover a reservation, read `playerJoining.ownTeam.claimId` from `listGames()` and call `resumeTeam`. This returns a new claim ID and controller credential. Use the new claim ID for subsequent operations. Use the original credential to reconnect a disconnected bot when you still have it. Use `leaveTeam` to release a lobby reservation.

Java exposes the same operations with Jackson `JsonNode` results. Rust uses snake_case methods, async network operations, and `serde_json::Value` for HTTP payloads. Both have typed controller snapshots, inputs, and team setup. The demo in each SDK shows account prompts, acknowledged setup, the CPU opponent, scoring, and cleanup. Run it using the command in the SDK README.

## Host a match or practice

- **Match.** Fetch `matchDefaults`, edit the map, teams, roster, or game settings, and call `createMatch` with the configuration and access settings. Enable `playerJoining` for account reservations. For a host-managed slot, pass the arena and the issued team credential to `matchController`.
- **Host controls.** Call `host(arena)` and connect. Use `configureMatch` in the lobby, then `startMatch`, `pauseMatch`, `resumeMatch`, or `resetMatch`. An external team's ready signal is visible in `teamSetup`. Only the host starts an ordinary match. Use `ownedArenas` to recover the host connection and `endMatch` to release the match slot.
- **Team credentials.** In a match with `playerJoining` enabled, pass `"*"` to `rotateCredential` to claim only an open slot. Pass its current `credentialVersion` to replace that key and save the new version from the response. In the lobby, `releaseCredential` reopens a slot using its current version. With `playerJoining` disabled (the default), rotation ignores the condition and returns only `teamId` and `credential`. Replacing a key disconnects its previous controller.
- **Practice.** Call `createPractice` with `{}` for the scripted course, `{mapId}` for a built-in field, or `{preset: {tournamentId, stage, side}}` for a released event stage with fixed stats. Pass the created arena to `practiceController` (and `None` in Rust), or pass a resumed arena with its rotated grant. In the lobby, optionally configure the team and then call `setTeamReady(true)` (`set_team_ready(true)` in Rust). Send movement once the phase is `running`.
- **Practice resets and recovery.** The host can apply new unit stats with `resetPractice` on a scripted course or built-in field. The controller stays connected and keeps its team setup. Signal readiness again when the arena returns to the lobby. Use `ownedArenas`, `rotatePracticeCredential`, and `endPractice` to resume or clean up.
- **Viewing.** Open the created match or public listing’s `watchPath` on your server origin for a reusable account view. Created and resumed Practice arenas also expose an owner-only `watchPath`. A match owner, reserved player, or entrant in the live fixture can call `watchLink(matchId)`. Open the full URL, including the part after `#`, to admit one guest spectator. It expires after five minutes if unused. An admitted spectator can continue watching the live match. Mint a fresh link for another viewer or reconnection.

A Practice arena created through the SDK can run headlessly, even if you later open it in the browser. For an arena created on the Practice page, keep that tab visible while you run your bot. Five continuous minutes in the background ends the arena. Closing or leaving the page gives you 15 seconds from the detected disconnect to return. After expiry, connect your bot using the new arena’s URL and credential.

## Practice on your computer

Sign in, open [Local Practice](https://programtheflag.dev/local_practice), and choose a map. Start a listener from your SDK checkout.

| SDK | Command |
| --- | --- |
| Node | `npm run local-practice` |
| Java | `gradle run --args=--local-practice` |
| Rust | `cargo run --example controller -- --local-practice` |

Paste its pairing code into the page, select **Connect bot**, and allow loopback access. Your bot receives the lobby roster, can configure the player team, and sends `set_team_ready` to begin. Watch play in the same tab. Reset keeps the connection and requires a fresh ready signal. Disconnecting the bot pauses play. Pair a fresh code in the same tab to resume. Closing the tab ends the simulation.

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

## Enter or resume from a terminal

In your SDK checkout, use the invitation page's command. Node uses `npm run play -- enter ID`, Java uses `./gradlew play enter ID`, and Rust uses `cargo run --bin ptf -- enter ID`. The same command registers your team if needed and follows every fixture. Use your signed-in CLI profile, or provide the beta origin in `PTF_SERVER_URL` and your account in `PTF_EMAIL` and `PTF_PASSWORD`. For a private invitation set `PTF_EVENT_PASSWORD`. Pass `--team NAME` to choose a name at first registration.

The runner reuses the event key in the account's OS credential store. On a headless Mac or Linux machine, append `--credential-file .ptf-team-key` on both launches. If the website or another client already issued a key, supply it via `PTF_CREDENTIAL` and append `--supplied`. Use `--replace` only when intentionally replacing an inaccessible key. The server disconnects a controller using the old key.

For hosted Practice, run the same controller with the connection settings shown by the website. Replace `enter ID` in the launcher with `practice-summary ARENA_ID` to read JSON counters. Append `--end` to print the result and end the arena. The Practice page shows the same counters.
