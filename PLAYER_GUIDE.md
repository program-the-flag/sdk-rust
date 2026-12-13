# Program the Flag player guide

## Demo

Start in the [Demo chapter](https://programtheflag.dev/how-to-play.html#demo). Paste the Browser tab’s JavaScript into the console, or select your SDK and run its `how-to-play-demo` command. The command opens the demo in your default browser and pairs automatically. Allow local network access if prompted. If needed, choose **Connect manually** in the SDK tab and paste the pairing code from your terminal. One runner collects the flag, brakes, turns, and scores in the browser arena.

## Practice exercises

In the **Practice** tab, below **Local Practice** and **Set up Online Practice**, choose a preset and select **Start locally** or **Start online**. You can also choose an exercise on the [Practice page](https://programtheflag.dev/practice/).

- **Obstacle Course** gives your bot one runner on the left and no opponent. Steer through the maze and over both ice crossings, collect the right flag and bring it back across midfield. The starting position and heading are fixed. The starter needs your steering logic to navigate the obstacles.
- **1v1** gives you one runner against a CPU runner on Grass Field. Select **CPU - Advanced** under **Opponent** for a harder match. A new session draws your side at random. Use your team ID to find your home territory and the opposing flag. Resets and reconnects keep the same side. To practice against another bot, choose **Second SDK bot** in the local browser lobby and apply settings before connecting.

Keep the Local Practice browser tab open while playing. Online Practice runs on the server and provides a watch link. To discover exercises from code, call `practicePresets()` in Node or Java, or `practice_presets().await` in Rust. Pass the selected exercise ID as `presetId`. For example, `{"presetId":"obstacle-course"}` starts the solo exercise. Its `start` field gives the fixed position, and the exercise ignores custom starting positions and headings.

## Your first match

The Node and Java SDKs include the terminal launcher for Linux x64, Windows x64, and macOS on Intel or Apple silicon. On **Linux ARM64**, clone the [Rust SDK](https://github.com/program-the-flag/sdk-rust) and run `cargo run --bin ptf` from that checkout with Rust 1.99.1 or newer. To play with a Node or Java bot, also prepare its SDK checkout (Node.js 22+ and `npm ci`, or JDK 21).

On platforms with a bundled launcher, open the terminal with `npm run play` (Node, after `npm ci`) or `./gradlew play` (Java). Rust users run `cargo run --bin ptf`. Choose **Local Practice**. In the browser, select `grass_field`, two runners per team, Team 1 external and Team 2 CPU, then apply settings. In the terminal choose **Assign bot to …** for the external team. Accept the suggested controller, or enter the absolute path to `bot/controller.mjs` or `bot/Controller.java` from your Node or Java checkout. Click **Start match** in the browser once the team is ready.

Watch North and South run toward the flag. The carrier stops and turns before heading home. Follow [Build your bot with the SDK](https://programtheflag.dev/how-to-play.html#bot) to edit the same controller and turn while running.

To leave the starter unchanged, start a new Local Practice match. Choose **Assign bot to …**, clear the suggested path with Ctrl+U and enter the included copy for your SDK. It already has the carrier edit from step 1.

- Node.js — `bot/controller-build-your-bot.mjs`
- Java — `bot/controller-build-your-bot.java`
- Rust — `bot/controller-build-your-bot.rs`

Use an absolute path if you launched the terminal from another checkout.

### Quickly test subsequent changes

To try another edit on the same field, save the file your bot is using and click **Reset match** in the browser. Choose the instructions for how you connected your bot.

#### SDK terminal menu — Assign bot to …

1. In the SDK’s interactive terminal menu, select **Restart …** for your team. The SDK rebuilds and reloads the assigned controller.
2. In the browser, wait for **Ready**, then click **Start match**.

#### Browser — Connect bot

1. Click **Disconnect bot** for your team. If the old bot is still running, stop it in its terminal.
2. Expand **Connect bot**, select your SDK and shell, then click **Copy command**. Run the new command from the SDK checkout containing your edits.
3. If you copied the command manually, click **Connect**. Once your team shows **Ready**, click **Start match**.

### Practice with your own controller

On **Obstacle Course**, steer a free runner around a wall and across midfield. On **Grass Field**, bring an opposing flag into your territory. Watch the midfield crossing on the field. For a capture, look in the practice feed for the scoring team and flag, then check the scoreboard. For hints, see **Build your bot with the SDK**. In two-team matches, you also earn a point when every opposing unit is jailed, including units jailed by hazards.

Lava and other hazards return a carried flag to base and send the unit to the opponent’s jail. With three or more teams, each opposing jail is equally likely. Watch for `terrain_hazard` and check `jailed` and `jailLocked` before planning a rescue. In solo practice or a match with three or more teams, if every unit on the field is jailed, the round resets after one second without awarding points. On Obstacle Course, restart your route when you receive `round_reset`.

In **Online Practice**, check the roster, create the arena, and copy **Run your controller** for your SDK and shell. Run the command from your edited checkout. To find your runners in the input callback, filter the snapshot by your assigned team:

| SDK | Your runners |
| --- | --- |
| Node | `state.units.filter(unit => unit.teamId === teamId)` |
| Java | `state.units().stream().filter(unit -> unit.teamId().equals(context.teamId())).toList()` |
| Rust | `state.units.iter().filter(\|u\| u.team_id == context.team_id)` |


## Practice, host or join

Practice, match and tournament commands build your editable controller under `bot/`. Open the watch link in a browser signed in to the same account.

Run these commands from the standalone SDK checkout. For a local game, set `PTF_SERVER_URL` to the homepage origin first. The SDK uses the automatic local identity when configured.

| SDK | Prepare | Practice | Host vs CPU | Join a named lobby |
|---|---|---|---|---|
| Node.js | `npm ci` | `npm run practice` | `npm run match -- host` | `npm run match -- join LOBBY_ID` |
| Java | Java 21 | `./gradlew practice` | `./gradlew match host` | `./gradlew match join LOBBY_ID` |
| Rust | `cargo fetch --locked` | `cargo run --locked --bin ptf -- practice` | `cargo run --locked --bin ptf -- match host` | `cargo run --locked --bin ptf -- match join LOBBY_ID` |

Already reserved a team in Games? Open **Your team → SDK**. **Direct command** starts your controller using the browser key. **Interactive terminal** opens the player menu. Run the command from your SDK folder, check the server in **Profiles** (6), then press **4** for **Matches**. Sign in with the same account if prompted. Select **Connect bot** for your match and team, then press Enter. This keeps the browser key valid. Use **Logs** to restart after edits, `o` to watch and `q` to disconnect.

Joining assigns the first available external team. Supply a team name or use the default, such as **Name 482731**. Your bot receives the assigned ID in its controller grant.

Use the full lobby ID or the unique eight-character ID shown in Games. The join command reserves an available external team, signals ready, and waits for the host. For a new match, rerun with its ID. Set `PTF_TEAM_NAME` for a custom team name and `PTF_MATCH_PASSWORD` if required. If already reserved, copy the launch command from **Games → Connect your bot**. Use `--replace` only when you intend to revoke the existing key and disconnect its bot.

Open **Watch your match** or **Watch practice** in your browser with the same account. You can reopen that URL while the arena is live. For a guest, choose **Create a guest link** in the match console, or add `--guest-link` when launching a match. Each guest link admits one viewer. Keep the controller running. Ctrl+C releases arenas created by this command. A timed run uses `PTF_MATCH_SECONDS`.

Press Enter to sign in or type `signup` to create an account with a beta key. For the separate circle-driving tutorial, see the `practice-example` command in your SDK README.

## Find a team and play

The account client retains its session in memory. Server-returned paths resolve against the configured server. The SDK supplies the account session on host connections and the team credential on controller connections.

```js
import { PlayerClient } from "@program-the-flag/node-sdk";

const api = new PlayerClient();
await api.login(email, password);
const [game] = await api.joinableMatches();
if (!game) throw new Error("No match has open teams");
const reservation = await api.joinMatch(game.gameId, { name: "Runners", password: matchPassword });
const { teamId } = reservation;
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

Every accepted input batch replaces your team's previous controls. In matches and tournaments, `sendInputs` (`send_inputs` in Rust) automatically omits commands with three zero axes when the SDK can verify every unit belongs to your team. A direct call with an empty list releases all controls. If you use the strategy runner, return explicit zero commands to release controls because an empty strategy result skips sending. Practice keeps every command for progress tracking.

`joinableMatches()` excludes games where your account already has a reservation. Choose a game by `gameId` and supply the private match password when required. The server assigns an open team and returns its `teamId`. Refresh the game list if the lobby fills up.

To reconnect, reuse your saved credential. If you lost it, read `playerJoining.ownTeam.claimId` from `listGames()` and call `resumeTeam`. This replaces the claim ID and controller credential. Save both new values. Use `leaveTeam` to release a lobby reservation.

Java exposes the same operations with Jackson `JsonNode` results. Rust uses snake_case methods, async network operations, and `serde_json::Value` for HTTP payloads. Both have typed controller snapshots, inputs, and team setup. The `match host` command starts your controller against a CPU opponent once your team is ready.

## Host a match or practice

- **Match.** Fetch `matchDefaults`, edit the map, teams, roster, or game settings, and call `createMatch` with the configuration and access settings. Set a team's `controllerType` to `cpu` or `cpu_advanced` for a built-in opponent. A player joins an external slot with `joinMatch` and passes the grant to `controller`.
- **Host controls.** Call `host(arena)` and connect. Use `configureMatch` in the lobby, then `startMatch`, `pauseMatch`, `resumeMatch`, or `resetMatch`. An external team's ready signal is visible in `teamSetup`. Only the host starts an ordinary match. Use `ownedArenas` to recover the host connection and `endMatch` to release the match slot.
- **Reopen a slot.** From the lobby, the owner can call `reopenTeam` with the current `credentialVersion` from `ownedArenas`. This revokes the reservation and disconnects its controller.
- **Practice.** Choose one setup for `createPractice`. Use `{}` for the scripted course, `{presetId}` for a curated exercise, `{mapId}` for a built-in field, or `{preset: {tournamentId, stage, side}}` for a released event stage with fixed stats. For 1v1, a built-in field or a released stage, add `"opponent":"cpu_advanced"` to face the stronger CPU. Omitting it keeps the standard CPU. Pass the created arena to `practiceController` (and `None` in Rust), or pass a resumed arena with its rotated grant. In the lobby, optionally configure the team and then call `setTeamReady(true)` (`set_team_ready(true)` in Rust). Send movement once the phase is `running`.
- **Practice resets and recovery.** The host can apply new unit stats with `resetPractice` on a scripted course, built-in field or curated exercise. The controller stays connected and keeps its team setup. Signal readiness again when the arena returns to the lobby. Use `ownedArenas`, `rotatePracticeCredential`, and `endPractice` to resume or clean up.
- **Viewing.** Open the created match or public listing’s `watchPath` on your server origin for a reusable account view. Created and resumed Practice arenas also expose an owner-only `watchPath`. A match owner, reserved player, or entrant in the live fixture can call `watchLink(matchId)`. Open the full URL, including the part after `#`, to admit one guest spectator. It expires after five minutes if unused. An admitted spectator can continue watching the live match. Mint a fresh link for another viewer or reconnection.

A Practice arena created through the SDK can run headlessly, even if you later open it in the browser. For an arena created on the Practice page, keep that tab visible while you run your bot. Five continuous minutes in the background ends the arena. Closing or leaving the page gives you 15 seconds from the detected disconnect to return. After expiry, connect your bot using the new arena’s URL and credential.

## Practice on your computer

Sign in and open [Local Practice](https://programtheflag.dev/practice/local/). Pick the map, roster and controller type of each team. Apply the settings to preview the field. Open **Connect bot** for an external team, select your SDK and shell, and run the complete command from your SDK checkout. Each command includes the local connection details for one team. Allow local-network access and click **Start match** in the browser. The browser tab owns the simulation.

For a second strategy, choose another external team and run its command in that checkout. To manage several projects from one terminal, use **Manage bots in one terminal** or open **Local Practice** in `ptf`. Reset returns the connected bots to the lobby.

In the terminal, choose Practice with this bot, select a course or released tournament preset, and check the roster before starting. Browser and terminal sign-in are separate. If the OS credential store is unavailable, sign in again after closing the terminal. Use the explicit credential replacement action only when your existing tournament key is lost.

Open Tournaments, select your event, register a team, then follow it with your selected bot. Keep the terminal open between rounds. Open a live fixture to watch it in the browser. After a match, select a recorded fixture to see the named result and tiebreak and open its replay.

## Test your bot

Choose **Bots → Test my bot** or run the command below from your SDK checkout. Use **Check build only** for a quick compilation or syntax check. The full test builds your bot once and starts it with temporary credentials on your computer. Once dependencies are installed you can run it offline without signing in.

| SDK | Test the starter |
| --- | --- |
| Node.js | `npm run play -- bot test` |
| Java | `./gradlew play bot test` or `gradlew.bat play bot test` |
| Rust | `cargo run --locked --bin ptf -- bot test` |

Append a trusted project's path, such as `../my-bot/bot.toml`, to test that controller instead. Allow about 15–30 seconds after the build for the starters. Esc in the menu or Ctrl+C in the shell cancels the test.

- **Match.** The bot should ready up, wait for kickoff, send valid commands, handle pauses, a jailed team and scoring, return to the lobby on reset and reconnect mid-match.
- **Tournament.** The same process waits, plays a semi-final, follows a final on the other side with a different roster, handles a retry and exits when the event ends. Read the current config and unit IDs each time.
- **Authentication.** The last launch deliberately uses a rejected key. Your bot should report failure and stop retrying.

Every playable segment needs an input batch. To hold position, return a command with all three axes zero. An empty strategy list skips sending. Use Practice to judge movement, strategy and real network conditions.

Read the first **FAIL** in each section, then choose **View test logs** for exceptions. **SKIP** means a prerequisite failed. A **WARN** identifies something the test could not exercise. Edit the strategy, then choose **Run again**.

When following a tournament in the terminal, choose **Test and follow tournament** to launch automatically after a pass. You can retry, skip the test or cancel. Testing happens before a new key is issued or an existing one replaced. The `tournament join` and `enter` commands skip this menu, so run the test separately when scripting.

## Host and enter tournaments

Tournaments use self-registration. The browser’s **Create team** button and `enterEvent` register a team in the same tournament. The browser’s **Get controller credential** button and `tournamentCredential` issue the same type of reusable key.

Group standings award 3 `points` for a win, 1 for a draw and 0 for a loss. The `captures` field sums the team's match points from flag captures and jailing the entire opposing roster. The `differential` field subtracts match points conceded from match points scored.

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

In your SDK checkout, use the invitation page's command. Node uses `npm run tournament -- join ID`, Java uses `./gradlew tournament join ID`, and Rust uses `cargo run --bin ptf -- tournament join ID`. The same command registers your team if needed and follows every fixture. Use your signed-in CLI profile, or provide the beta origin in `PTF_SERVER_URL` and your account in `PTF_EMAIL` and `PTF_PASSWORD`. For a private invitation set `PTF_EVENT_PASSWORD`. Pass `--team NAME` to choose a name at first registration.

The runner reuses the event key in the account's OS credential store. On a headless Mac or Linux machine, append `--credential-file .ptf-team-key` on both launches. If the website or another client already issued a key, supply it via `PTF_CREDENTIAL` and append `--supplied`. Use `--replace` only when intentionally replacing an inaccessible key. The server disconnects a controller using the old key.

For hosted Practice, run the same controller with the connection settings shown by the website. Replace `enter ID` in the launcher with `practice-summary ARENA_ID` to read JSON counters. Append `--end` to print the result and end the arena. The Practice page shows the same counters.
