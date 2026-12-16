# Program the Flag player guide

Start with the [game reference](GAME.md) for rules and [bot capabilities](GAME.md#what-do-you-want-your-bot-to-do). See the [runner contract](BOT_CONTRACT.md) for callbacks, credentials and input pacing. To check a strategy without signing in or opening a browser, [test your bot offline](#test-your-bot).

## Quickstart

Follow [How to Play](https://programtheflag.dev/how-to-play.html) to clone an SDK and install its prerequisites. From the checkout, start a 2v2 Local Practice match against the CPU on Grass Field with one command.

| SDK | Launch | Edit |
| --- | --- | --- |
| Node.js | `npm run play -- local --default` | `bot/controller.mjs` |
| Java | `./gradlew play local --default` | `bot/Controller.java` |
| Rust | `cargo run --locked --bin ptf -- local --default` | `bot/controller.rs` |

On Windows, use `.\gradlew.bat` for Java. Allow local network access if prompted. Play starts automatically without an account. Save your changes, close the match tab and rerun the same command. Resetting the match alone keeps the existing bot process.

## Demo

Start in the [Demo chapter](https://programtheflag.dev/documentation.html#demo). Paste the Browser tab’s JavaScript into the console, or select your SDK and run its `how-to-play-demo` command. The command opens the demo in your default browser and pairs automatically. The demo runs in your browser and connects to the bot on this computer. If the browser asks to connect to local apps and services, allow local-network access. If needed, choose **Connect manually** in the SDK tab and paste the pairing code from your terminal. One runner collects the flag, brakes, turns, and scores in the browser arena.

The capture demo has its own scripts. From your first match onward, the SDK uses your editable starter unless you select another project. Clone the public SDK without a GitHub account.

## Your first match

The Node and Java SDKs include the terminal launcher for Linux x64, Windows x64, and macOS on Intel or Apple silicon. On **Linux ARM64**, clone the [Rust SDK](https://github.com/program-the-flag/sdk-rust) and run `cargo run --bin ptf` from that checkout with Rust 1.99.1 or newer. To play with a Node or Java bot, also prepare its SDK checkout (Node.js 22+ and `npm ci`, or JDK 21).

On platforms with a bundled launcher, open the terminal with `npm run play` (Node, after `npm ci`) or `./gradlew play` (Java, `gradlew.bat play` on Windows). Rust users run `cargo run --bin ptf`. Choose **Local Practice**. In the browser, select `grass_field`, two runners per team, Team 1 external and Team 2 CPU, then click **Apply settings**. Check the roster and flags under **Applied settings**. In the terminal choose **Assign bot to …** for the external team. Accept the suggested controller, or enter the absolute path to `bot/controller.mjs` (Node), `bot/Controller.java` (Java) or `bot/controller.rs` (Rust) from the checkout you want to use. Click **Start match** in the browser once the team is ready.

Watch North and South run toward the flag. The carrier stops and turns before heading home. Follow [Build your bot with the SDK](https://programtheflag.dev/documentation.html#bot) to edit the same controller and turn while running.

## Build your bot

Replace only `returnWithFlag` (`return_with_flag` in Rust). Keep `setup` intact so a single runner faces the flag on either side of the field. To undo the change, expand **Restore the original return function** in the lesson, paste it over the edited function and restart the bot.

### Time a move and handle resets

The runner calls `setup` in the lobby and `inputs` during play. To hold your position for three seconds, return zero controls while `context.elapsedSeconds < 3` in Node, `context.elapsedSeconds() < 3` in Java or `context.elapsed_seconds() < 3.0` in Rust. Then run your usual strategy. The simulation clock stops on pause, advances through score breaks and starts over on a host reset.

Use the optional `onReset` hook (`on_reset` in Rust) to clear any saved targets. A match reset runs before the next lobby setup. A round reset happens during play and keeps the match clock. See [Controller lifecycle](BOT_CONTRACT.md#controller-lifecycle) for the reset reasons and an example. Test by resetting the match and starting again with the same bot process.

### Quickly test subsequent changes

To try another edit on the same field, save the file your bot is using and click **Reset match** in the browser. Reset keeps the current process running. Use the instructions for how you connected your bot and check that its connection number changes.

#### SDK terminal menu — Assign bot to …

1. In the SDK’s interactive terminal menu, select **Restart …** for your team. The terminal stops the old process and rebuilds the assigned controller. If the build fails, fix the error and choose **Assign bot to …** again.
2. In the browser, wait for **Ready**, then click **Start match**.

#### Browser — Connect bot

1. Click **Reconnect edited bot** for your team. If the old bot is still running, stop it in its terminal.
2. Select your SDK and shell, then click **Copy command**. The browser starts waiting automatically. Run the new command from the SDK checkout containing your edits.
3. If you copied the text manually or clipboard access failed, return to the browser and click **Connect**. Once your team shows **Ready**, click **Start match**.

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

If an unchanged Java starter hits the rate limit, keep the reported send interval and rate window and rerun once without editing. If it repeats, compare the timestamps with the input limit and report the failing check.

Every playable segment needs an input batch. To hold position, return a command with all three axes zero. An empty strategy list skips sending. Use Practice to judge movement, strategy and real network conditions.

Read the first **FAIL** in each section, then choose **View test logs** for exceptions. **SKIP** means a prerequisite failed. A **WARN** identifies something the test could not exercise. Edit the strategy, then choose **Run again**.

When following a tournament in the terminal, choose **Test and follow tournament** to launch automatically after a pass. You can retry, skip the test or cancel. Testing happens before a new key is issued or an existing one replaced. The `tournament join` and `enter` commands skip this menu, so run the test separately when scripting.

## Practice exercises

For signed-out local play choose **Main menu → Local Practice**. The **Obstacle Course · solo challenge** preset has one runner. The **Obstacle Course · team field** map uses your configured teams. Append `--advanced` or `--xtreme` to `local --preset 1v1`, `practice --preset 1v1`, `practice` or `match host` to choose your opponent.

In the **Practice** tab, below **Local Practice** and **Set up Online Practice**, choose a preset and select **Start locally** or **Start online**. You can also choose an exercise on the [Practice page](https://programtheflag.dev/practice/).

- **Obstacle Course** gives your bot one runner on the left and no opponent. Steer through the maze and over both ice crossings, collect the right flag and bring it back across midfield. The starting position and heading are fixed. The starter needs your steering logic to navigate the obstacles.
- **1v1** gives you one runner against a CPU runner on Grass Field. For a harder match, select **CPU - Advanced** or **xtreme-CPU** under **Opponent** and click **Apply settings**. A new session draws your side at random. Use your team ID to find your home territory and the opposing flag. Resets and reconnects keep the same side. To practice against another bot, choose **Second SDK bot** in the local browser lobby and apply settings before connecting.

Keep the Local Practice browser tab open while playing. Online Practice runs on the server and provides a watch link. To discover exercises from code, call `practicePresets()` in Node or Java, or `practice_presets().await` in Rust. Pass the selected exercise ID as `presetId`. For example, `{"presetId":"obstacle-course"}` starts the solo exercise. Its `start` field gives the fixed position, and the exercise ignores custom starting positions and headings.

### Practice with your own controller

On **Obstacle Course**, steer a free runner around a wall and across midfield. On **Grass Field**, bring an opposing flag into your territory. Watch the midfield crossing on the field. For a capture, look in the practice feed for the scoring team and flag, then check the scoreboard. For hints, see **Build your bot with the SDK**. In two-team matches, you also earn a point when every opposing unit is jailed, including units jailed by hazards.

Lava and other hazards return a carried flag to base and send the unit to the opponent’s jail. With three or more teams, each opposing jail is equally likely. Watch for `terrain_hazard` and check `jailed`, `jailLocked` and the [jailbreak cooldown](GAME.md#tagging-and-jail) before planning a rescue. The Match Feed announces the cooldown (15 seconds by default) and how many free units were caught when the dashed perimeter turned solid. In solo practice or a match with three or more teams, if every unit on the field is jailed, the round resets after one second without awarding points. On Obstacle Course, restart your route when you receive `round_reset`.

In **Online Practice**, check the roster, create the arena, and copy **Run your controller** for your SDK and shell. Run the command from your edited checkout. To find your runners in the input callback, filter the snapshot by your assigned team:

| SDK | Your runners |
| --- | --- |
| Node (`{ teamId }` from context) | `state.units.filter(unit => unit.teamId === teamId)` |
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

Each match requires unique team names. **Night Owls** and **night  owls** count as the same name, even with extra spaces. If you see `team_name_taken`, edit the name or clear the field for an automatic name.

New profiles start without a team name. **Profiles → Set default team name** saves the name you enter, including **Player**. To return to automatic names for matches and Quick Play, clear the field with Ctrl+U and press Enter.

Use the full lobby ID or the unique eight-character ID shown in Games. The join command reserves an available external team, signals ready, and waits for the host. For a new match, rerun with its ID. Set `PTF_TEAM_NAME` for a custom team name and `PTF_MATCH_PASSWORD` if required. If already reserved, copy the launch command from **Games → Connect your bot**. Use `--replace` only when you intend to revoke the existing key and disconnect its bot.

Open **Watch your match** or **Watch practice** in your browser with the same account. You can reopen that URL while the arena is live. For a guest, choose **Create a guest link** in the match console, or add `--guest-link` when launching a match. Each guest link admits one viewer. Keep the controller running. Ctrl+C releases arenas created by this command. A timed run uses `PTF_MATCH_SECONDS`.

Press Enter to sign in or type `signup` to create an account with a beta key. Browser and terminal sign-in are separate. If the OS credential store is unavailable, sign in again after closing the terminal.

### Read Online Practice results

Leave the bot running. In a second terminal in the same SDK checkout, use the same server profile and account. Replace `ARENA_ID` with the `watch` query value from your watch link.

| SDK | Read current results |
| --- | --- |
| Node.js | `npm run play -- practice-summary ARENA_ID` |
| Java | `./gradlew play practice-summary ARENA_ID` |
| Rust | `cargo run --locked --bin ptf -- practice-summary ARENA_ID` |

Append `--end` to print the result and end the arena. Ending it here or from the owner’s page also stops the managed runner. A connection error with an active arena still needs attention. The Practice page shows the same counters. In the summary, `flagReturns` counts scores with the enemy flag and `jailPoints` counts scores for jailing the opposing roster. The legacy `captures` counter adds both. On older servers, verify a flag return in the event feed.

## Find a team and play

The account client retains its session in memory. Server-returned paths resolve against the configured server. The SDK supplies the account session on host connections and the team credential on controller connections.

```js
import { PlayerClient } from "@program-the-flag/node-sdk";

const api = new PlayerClient();
await api.login(email, password);
const lobbyId = process.env.LOBBY_ID; // Full ID of the match you chose in Games.
if (!lobbyId) throw new Error("Set LOBBY_ID first");
const game = (await api.joinableMatches()).find(match => match.gameId === lobbyId);
if (!game) throw new Error("The selected match has no open teams");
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

Disconnecting keeps your team and its name. To reconnect, reuse your saved credential. If you lost it, read `playerJoining.ownTeam.claimId` from `listGames()` and call `resumeTeam`. This replaces the claim ID and controller credential. Save both new values. Use `leaveTeam` to release a lobby reservation.

Java exposes the same operations with Jackson `JsonNode` results. Rust uses snake_case methods, async network operations, and `serde_json::Value` for HTTP payloads. Both have typed controller snapshots, inputs, and team setup. The `match host` command starts your controller against a CPU opponent once your team is ready.

## Host a match or practice

- **Match.** Fetch `matchDefaults`, edit the map, teams, roster, or game settings, and call `createMatch` with the configuration and access settings. Set a team's `controllerType` to `cpu`, `cpu_advanced` or `cpu_xtreme` for a built-in opponent. A player joins an external slot with `joinMatch` and passes the grant to `controller`.
- **Host controls.** Call `host(arena)` and connect. Use `configureMatch` in the lobby, then `startMatch`, `pauseMatch`, `resumeMatch`, or `resetMatch`. An external team's ready signal is visible in `teamSetup`. Only the host starts an ordinary match. Use `ownedArenas` to recover the host connection and `endMatch` to release the match slot.
- **Reopen a slot.** From the lobby, the owner can call `reopenTeam` with the current `credentialVersion` from `ownedArenas`. This revokes the reservation and disconnects its controller.
- **Practice.** Choose one setup for `createPractice`. Use `{}` for the scripted course, `{presetId}` for a curated exercise, `{mapId}` for a built-in field, or `{preset: {tournamentId, stage, side}}` for a released event stage with fixed stats. For 1v1, a built-in field or a released stage, add `"opponent":"cpu_advanced"` or `"opponent":"cpu_xtreme"`. Omitting it keeps the standard CPU. Pass the created arena to `practiceController` (and `None` in Rust), or pass a resumed arena with its rotated grant. In the lobby, optionally configure the team and then call `setTeamReady(true)` (`set_team_ready(true)` in Rust). Send movement once the phase is `running`.
- **Practice resets and recovery.** The host can apply new unit stats with `resetPractice` on a scripted course, built-in field or curated exercise. The controller stays connected and keeps its team setup. Signal readiness again when the arena returns to the lobby. Use `ownedArenas`, `rotatePracticeCredential`, and `endPractice` to resume or clean up.
- **Match duration.** Set `timeLimitMinutes` to 1–118 minutes, or 0 for untimed play. The default is 5. The clock runs through score breaks and freezes on pause. See [overtime](GAME.md#overtime) for tied leads.
- **Arena lifetime.** The two-hour limit includes lobby time and pauses. A 118-minute match leaves 30 seconds for both before the 90-second overtime reserve. If you receive `insufficient_match_time` on start or resume, end the match and create a fresh arena. Ending early uses score alone.
- **Viewing.** Open the created match or public listing’s `watchPath` on your server origin for a reusable account view. Created and resumed Practice arenas also expose an owner-only `watchPath`. A match owner, reserved player, or entrant in the live fixture can call `watchLink(matchId)`. Open the full URL, including the part after `#`, to admit one guest spectator. It expires after five minutes if unused. An admitted spectator can continue watching the live match. Mint a fresh link for another viewer or reconnection.

A Practice arena created through the SDK can run headlessly, even if you later open it in the browser. For an arena created on the Practice page, keep that tab visible while you run your bot. Five continuous minutes in the background ends the arena. Closing or leaving the page gives you 15 seconds from the detected disconnect to return. After expiry, connect your bot using the new arena’s URL and credential.

### Run the complete player examples

Use two terminals with different beta accounts. In each SDK checkout set `PTF_SERVER_URL` to the server origin, `PTF_EMAIL` and `PTF_PASSWORD` to that player’s login and `PTF_GAME_PASSWORD` to the same private game password (at least eight characters). Use a secure environment or a hidden prompt for passwords. For Node.js run `npm ci` and `npm run build` first.

Run `host` or `organize` first. In the second terminal set `PTF_GAME_ID` to the printed match or cup ID and run `join` or `enter` respectively. Each host plays too. The private match runs for ten seconds after both teams are ready. The organizer counts `tournament.config.teams`, locks registration at two, prepares the final and waits for `readyTeams` to reach two while its own bot follows the bracket. Keep both terminals open through the result. Each bot reads `maxInputRateHz` and paces its commands.

| SDK and example | Host | Join | Organize | Enter |
| --- | --- | --- | --- | --- |
| [Node.js](https://github.com/program-the-flag/sdk-node/blob/main/examples/player.mjs) | `node examples/player.mjs host` | `node examples/player.mjs join` | `node examples/player.mjs organize` | `node examples/player.mjs enter` |
| [Java](https://github.com/program-the-flag/sdk-java/blob/main/examples/PlayerExample.java) | `./gradlew playerExample --args=host` | `./gradlew playerExample --args=join` | `./gradlew playerExample --args=organize` | `./gradlew playerExample --args=enter` |
| [Rust](https://github.com/program-the-flag/sdk-rust/blob/main/sdk/rust/examples/player.rs) | `cargo run --locked -p program-the-flag-sdk --example player -- host` | `cargo run --locked -p program-the-flag-sdk --example player -- join` | `cargo run --locked -p program-the-flag-sdk --example player -- organize` | `cargo run --locked -p program-the-flag-sdk --example player -- enter` |

## Practice on your computer

Open [Local Practice](https://programtheflag.dev/practice/local/). Pick the map, roster and controller type of each team. Apply the settings to preview the field. Local custom matches allow up to 200 runners per team and 400 total. Choose a larger field if the starting formations do not fit. For matches above 200 total, use an SDK with support for 400-runner Local Practice snapshots. For 20v20, choose `grass_field_2_flags`, set **Runners per team** to **20**, and select **External** and **CPU - Advanced**. Click **Apply settings** and confirm two flags per side under **Applied settings**. For three flags, switch to `grass_field_large_3_flags` and apply again.

In 1v1 and Obstacle Course, choose **Apply settings** or **Discard changes** after editing the opponent or shared unit values. **Start match** stays disabled while edits are pending. Correct any highlighted values before applying.

Local Practice runs in your browser. To reach your bot or terminal on this computer, the browser may ask to connect to local apps and services. Allow local-network access if prompted. To watch without connecting a bot, choose **Custom match**, set both teams to CPU and apply the settings.

If the lobby stays at **Waiting for bot…**, check that the command is running and allow local-network access in the browser’s site settings. Choose **Cancel** to stop waiting, then **Connect** to retry. If the command changes, stop the old bot and run the new command.

Open **Connect bot** for your external team and select your SDK and shell. **Copy command** starts waiting automatically. Run the command from your SDK checkout. If you copy the text manually or clipboard access fails, return to the browser and click **Connect**. Allow local-network access, wait for **Ready**, then click **Start match**. Keep the command private. The browser tab owns the simulation.

For a second strategy, choose another external team and run its command in that checkout. To manage several projects from one terminal, use **Manage bots in one terminal** or open **Local Practice** in `ptf`. **Reset match** returns the connected bots to the lobby with the same code. After an edit, use **Reconnect edited bot** for a manual connection or **Restart …** in the terminal for a managed bot. Wait for **Ready** with a new connection number.

If pairing times out, check the bot is running and allow local-network access in the browser’s site settings, then click **Connect** again. If the terminal reports an occupied port, choose **New command** and run the replacement. For a terminal connection use **Connect terminal**.

In the local terminal lobby, choose **Assign bot to …** for each external team and confirm the controller path. Once the teams are ready, click **Start match** in the browser. Keep that tab open. Terminal-launched exercises such as `ptf local --preset 1v1` start automatically when ready.

## Host and enter tournaments

See [how the runner follows fixtures](GAME.md#how-do-i-connect-to-subsequent-tournament-matches) for byes, retries, side changes and fresh lobby setup.

Open **Tournaments**, select your event, register a team and follow it with your selected bot. Keep the terminal open between rounds. Open a live fixture to watch it in the browser or a recorded fixture to review the result and replay. Replace a credential only if you lost your key.

Tournaments use self-registration. The browser’s **Create team** button and `enterEvent` register a team in the same tournament. The browser’s **Get controller credential** button and `tournamentCredential` issue the same type of reusable key.

Choose a unique name for the entire tournament. If registration returns `team_name_taken`, edit the name or retry the tournament join command with `--team "New name"`. Your registered name stays with you through disconnects, retries and later fixtures. Reuse your key to reconnect.

Browser and terminal hosting default to **Full placement** with a standalone grand final. In the terminal choose `full` or `single`, then `standalone` or `parallel`. The optional placement preset file contains a single stage object with a name, map options and optional `settings.roster`. A full tournament request file overrides the form. When using the API, select `format: "fullPlacement"` explicitly. Omitting the format keeps single elimination.

In full placement keep the bot running after losses. Check `participation(id).positions` for the range of possible places. Equal endpoints confirm a rank and the runner finishes even if the grand final is pending. The controller key stays the same. Read each new match configuration because all placement matches share a separate map and roster. Practice it with `placement: true` in the released stage preset.

Group standings award 3 `points` for a win, 1 for a draw and 0 for a loss. The `captures` field sums the team's match points from flag captures and jailing the entire opposing roster. The `differential` field subtracts match points conceded from match points scored.

| Action | SDK calls |
| --- | --- |
| Discover | `listTournaments` for active or archived tournaments, `tournament` for bracket detail, `ownedTournament` to resume hosting. Private spectators can use `unlockTournament` and pass the returned grant to `tournament`. |
| Host | Call `createTournament({event: {title, stages, manualAdvancement, format: "fullPlacement"}, access})`. Use `lockRegistration`, `prepareWave`, `startWave`, and `retryEventFixture`. The host starts each wave and the server records official results. For manual stage advancement, call `advanceStage(id, target)` when the next stage is pending. Wave requests take the zero-based stage and a fixture index from `activeWave`. |
| Register | Call `enterEvent(id, teamName)` while registration is open. For a private tournament, unlock it and pass the returned grant to registration (Rust uses `enter_event_with_grant`). The same account can retrieve its live fixture and results throughout the tournament. |
| Connect manually | Poll `participation(id)` for the account's team, completed results, status, and playable match ID. Issue the team key once using the table below or use the details you already saved from the bracket. Keep the same controller details for reconnects, retries, and later fixtures. Request replacement explicitly if the key was lost. |
| Follow automatically | `runTournament` waits through byes, connects to the assigned arena, invokes the controller setup for replacement arenas and subsequent fixtures, reports progress, and returns on completion or elimination. `deleteTournament` is the organizer's operation to end and archive a tournament. |

| SDK | First key | Replace a lost key only |
| --- | --- | --- |
| Node.js | `await api.tournamentCredential(id)` | `await api.tournamentCredential(id, true)` |
| Java | `api.tournamentCredential(id, false)` | `api.tournamentCredential(id, true)` |
| Rust | `api.tournament_credential(&id, false).await?` | `api.tournament_credential(&id, true).await?` |

Replacement disconnects the previous bot. Keep the same key when a fixture finishes or the organizer retries it.

```js
await api.runTournament(tournamentId, (bot, fixture) => {
  bot.lobbySetup = state => chooseSetup(state, fixture.teamId);
  // Read the limit for each fixture, including replacement matches.
  let interval, nextInput = 0;
  bot.onConfig = config => { interval = 1000 / config.maxInputRateHz; };
  bot.onSnapshot = state => {
    const now = performance.now();
    if (state.phase !== "running" || !interval || now < nextInput) return;
    nextInput = now + interval;
    bot.sendInputs(yourStrategy(state, fixture.teamId));
  };
}, {onProgress: state => console.log(state.status, state.results)});
```

Java's runner takes controller-setup and progress callbacks and a credential-replacement flag. Install `bot.lobbySetup(...)`, `bot.onConfig(...)` and `bot.onSnapshot(...)` in the setup callback. Rust's `run_tournament` takes the tournament ID, replacement flag, a roster-setup closure, an async controller event handler, and a progress callback. For these low-level calls, read `maxInputRateHz` from each configuration and pace input batches during running play. The editable starter’s runner does this for you. The SDK waits for the server to acknowledge setup before signaling readiness. Cancel using an abort signal in Node, a thread interruption in Java, or by dropping the runner future in Rust.

Let the runner issue the key when it first connects. If a key is already issued, use the saved key. Replace it only if it is lost.

## Enter or resume from a terminal

In your SDK checkout, use the invitation page's command. Node uses `npm run tournament -- join ID`, Java uses `./gradlew tournament join ID`, and Rust uses `cargo run --bin ptf -- tournament join ID`. The same command registers your team if needed and follows every fixture. For first registration, add `--team "Night Owls"` or save a default name in **Profiles**. Returning players keep their registered name even if the profile changes.

Use your signed-in CLI profile, or provide the beta origin in `PTF_SERVER_URL` and your account in `PTF_EMAIL` and `PTF_PASSWORD`. For a private invitation set `PTF_EVENT_PASSWORD`.

When a final input reaches the server after the fixture ends, the follower resumes polling on a recoverable `match_finished` response. If an older client exits, restart the same command with the same key. Keep it running through byes, retries and later fixtures. Organizers should check `readyTeams` for each live fixture before starting a wave. Connections alone can include bots still submitting their setup.

If the bracket has already issued a key, select your SDK and shell and run the supplied-key command. Choose **Copy team key** and paste the value at the hidden prompt. This sets `PTF_CREDENTIAL` only for that launch. For other storage options open **No credential store or already have a key?** before the first launch.

The runner reuses the event key in the account's OS credential store. On a headless Mac or Linux machine, append `--credential-file .ptf-team-key` on every launch. Keep the file private and use a separate path per tournament. If the website or another client already issued a key, supply it via `PTF_CREDENTIAL` and append `--supplied`. Use `--replace` only when intentionally replacing an inaccessible key. The server disconnects a controller using the old key.
