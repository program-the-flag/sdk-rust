# Program the Flag game reference

Edit the player's controller in this checkout. Node.js uses `bot/controller.mjs`, Java uses `bot/Controller.java` and Rust uses `bot/controller.rs`. The capture demo runs separate code. Keep the player's existing strategy unless the requested change calls for replacing it.

## What do you want your bot to do?

- **Strategy** — implement this in the editable controller.
- **Client** — use the lower-level SDK connection. The strategy callbacks alone cannot do this.
- **Runner / CLI** — use the existing runner or a terminal command.

| I want to… | Capability | Where to look |
| --- | --- | --- |
| Choose starting positions | Strategy | [Lobby `setup` and placement constraints](#formations) |
| Change starting direction | Strategy | [Starting rotation](#formations) |
| Move, turn or brake | Strategy | [`inputs` and steering](#movement-and-physics) |
| Find my own units and enemies | Strategy | [Team ID and snapshot units](#understanding-state) |
| Find my territory | Strategy | [Resolved team configuration](#understanding-state) |
| Locate enemy flags | Strategy | [Owner, base and current position](#flags-and-scoring) |
| Detect flag possession | Strategy | [Unit and flag carrier fields](#flags-and-scoring) |
| Detect jailed teammates and rescue them | Strategy | [Jail and lock state](#tagging-and-jail) |
| Avoid walls and hazards | Strategy | [Terrain and unit radius](#maps-and-terrain) |
| Wait three seconds before moving | Strategy | [Simulation time](#wait-three-seconds-after-kickoff) |
| Remember targets between decisions | Strategy | [Persistent strategy state](#strategy-memory) |
| Clear memory after a round | Strategy | [Round reset hook](#strategy-memory) |
| Clear memory before a new match | Strategy | [Match reset hook](#strategy-memory) |
| Detect a score change | Strategy | [Snapshot scores](#flags-and-scoring) |
| Receive score countdown events | Client | [Score-break subscription](#score-break-examples) |
| Change formation after scoring | Client | [Round-ending countdown and team configuration](#can-i-change-team-positions-after-a-flag-is-captured) |
| Handle pauses | Runner / CLI | [Automatic input suspension](#match-lifecycle) |
| Join subsequent tournament matches | Runner / CLI | [Automatic fixture following](#how-do-i-connect-to-subsequent-tournament-matches) |
| Reconnect after closing the terminal | Runner / CLI | [Saved tournament credentials](PLAYER_GUIDE.md#enter-or-resume-from-a-terminal) |
| Test lifecycle handling | Runner / CLI | [Offline `bot test`](PLAYER_GUIDE.md#test-your-bot) |
| Test actual movement | Runner / CLI | [Local and Online Practice](#testing-strategies) |

See the [runner contract](BOT_CONTRACT.md#controller-lifecycle) for callback order, [API.md](API.md) for signatures in this SDK and the [player guide](PLAYER_GUIDE.md) for setup and recovery.

## Game overview

You control a team of units. Send a runner into an opponent's territory, pick up a flag and carry it into your own territory for a point. Leave defenders at home to tag invaders. In two-team play you can also score by jailing the entire opposing roster.

A match can span many rounds. Aim for the highest total when play ends. A single score can reset the field while the match continues. The host controls ordinary matches. Official fixtures have a clock and [tournament rules](#tournament-lifecycle). Practice lets you measure a specific skill independently of the final score.

## Understanding state

Each decision combines a live **snapshot** (`state`) with your assignment, simulation time and resolved **configuration** (`context`). Treat these as read-only. Save IDs for later decisions and look them up again in the newest snapshot.

| Read | Node.js | Java | Rust |
| --- | --- | --- | --- |
| Assignment | `context.teamId` | `context.teamId()` | `context.team_id` |
| Configuration | `context.config` | `context.config()` | `context.config.as_ref()` |
| Live units | `state.units` | `state.units()` | `state.units` |
| Unit identity | `u.id`, `u.teamId`, `u.archetypeId` | `u.id()`, `u.teamId()`, `u.archetypeId()` | `u.id`, `u.team_id`, `u.archetype_id` |
| Period clock | `state.clock` | `state.clock()` | `state.clock` |
| Flags and scores | `state.flags`, `state.scores` | `state.flags()`, `state.scores()` | `state.flags`, `state.scores` |
| Territory for a configured team | `team.territory` | `team.path("territory")` | `team.territory` |
| Patches and unit classes | `config.terrain`, `config.roster` | `config.path("terrain")`, `config.path("roster")` | `config.terrain`, `config.roster` |

1. Match the unit's team ID to your assignment. Other IDs identify opponents. Your free units have `jailed` false. Use the actual unit ID in commands, never a list index or display name.
2. Find the entry in `config.teams` whose `id` equals your assigned ID. Read its `territory`, `jail` and flag bases. Snapshot `teams` reports connection status. It has no territory. A team can start on either side.
3. Match each unit's archetype ID to `roster[].id` for its `radius`, `topSpeed` and acceleration limits (`forwardAcceleration`, `rearwardAcceleration`, `lateralAcceleration`, `angularAcceleration`). Rust uses `top_speed`, `forward_acceleration`, `rearward_acceleration`, `lateral_acceleration` and `angular_acceleration`. Teams normally share a roster. Solo Practice can have an undefended target.
4. Check for missing configuration before planning. Node can receive `undefined`, Java `null` and Rust `None`. Java uses Jackson JSON for configuration and typed records for snapshots. Multiword JSON fields use camelCase. Rust exposes typed fields in snake_case. Map definitions, setup overrides and carrier IDs can be absent. Use the resolved field even when `map` is missing.

## Movement and physics

The origin is at the top left. Positive x points right and positive y points down. `position` is the unit's center and `velocity` is in field units per second. `rotation` is in radians, clockwise from right. A heading of π/2 points down. `angularVelocity` (Rust `angular_velocity`) measures radians per second.

Return one `UnitInput` per free teammate on each `inputs` call. Supply its `unitId` (Rust `unit_id`) and three finite numbers in **[−1, 1]**.

| Axis | Positive | Negative |
| --- | --- | --- |
| `forward` | Accelerate along the heading | Accelerate backward using the rearward limit |
| `lateral` | Accelerate to the runner's right | Accelerate to its left |
| `turn` | Accelerate clockwise | Accelerate counterclockwise |

The simulation scales the forward/lateral vector down to length one if needed, then applies the respective acceleration limits. Turn is independent. Aiming at a waypoint? Compute `target = atan2(dy, dx)` and wrap `target - rotation` to the shortest turn with `atan2(sin(error), cos(error))`. Reduce turn as angular velocity builds. To brake, oppose the velocity along the runner's forward and sideways axes. Zero controls let damping slow the runner over time.

Return explicit zeros to wait. An empty strategy result skips the send and can leave previous controls active. Each accepted batch replaces earlier controls. The runner paces sends using the fixture's limits. A direct client should [refresh inputs](BOT_CONTRACT.md#controller-lifecycle) within the 250 ms simulation grace period and respect the configured input limit.

| Rate per second | Default | Node.js and Java configuration | Rust |
| --- | --- | --- | --- |
| Simulation steps | 30 | `tickRateHz` | `tick_rate_hz` |
| Target snapshot updates | 20 | `updateRateHz` | `update_rate_hz` |
| Maximum input batches per controller | 30 | `maxInputRateHz` | `max_input_rate_hz` |

### Wait three seconds after kickoff

Inside `inputs`, after selecting each free teammate and before any attack or return logic, use the test below. While true, give that unit zero for all three axes. Continue the existing strategy from the first callback at or after three seconds.

| SDK | Wait while | How to edit the starter |
| --- | --- | --- |
| Node.js | `context.elapsedSeconds < 3` | Add `elapsedSeconds` to the destructured context. While `elapsedSeconds < 3`, return `{ unitId: unit.id, forward: 0, lateral: 0, turn: 0 }` inside the map callback. |
| Java | `context.elapsedSeconds() < 3` | Add `new UnitInput(unit.id(), 0, 0, 0)` to `commands` and `continue`. |
| Rust | `context.elapsed_seconds() < 3.0` | Return a `UnitInput` with `unit_id: unit.id.clone()` and each axis set to `0.0` from the mapping closure. |

Elapsed time is the server tick divided by the configured tick rate. Callbacks can skip ticks. Avoid sleeps, counting callbacks or waiting for an exact tick. Pauses freeze time, score breaks advance it and a host reset restarts it. To wait after every round, also save the round hook's time and measure from there.

## Maps and terrain

Read [the fixture map](BOT_CONTRACT.md#read-the-fixture-map) on every new configuration. Use the full resolved `terrain` and `teams`. Authored maps can be asymmetric and jails can be diagonally opposite. Rectangles use `x`, `y`, `width` and `height`. Territory membership uses the unit's center. A shared edge belongs to the rectangle starting there. The outer field edge is inclusive.

- Keep your center at least one unit radius from the field boundary, solid walls and your own jail. For a route through a gap, allow a full diameter plus steering margin. Check the segment to the next waypoint as well as its endpoint.
- Read each patch's `kind` and `bounds`. Walls block the unit's disk. Other surfaces apply their `effect` at its center. Higher `priority` wins, with later patches winning ties.
- Grass is ordinary ground. By default ice reduces acceleration and damping, water slows movement and lava is hazardous. Check the actual acceleration and speed multipliers, linear damping and `effect.hazard`. Start braking before a slippery turn. Leave clearance around hazards even though only the center triggers them.

## Flags and scoring

Find flags whose team ID differs from yours. The flag's team ID identifies its **owner** even while an opponent carries it. Read the base from the owner's configured flags and the live position from the snapshot.

| Check | Node.js | Java | Rust |
| --- | --- | --- | --- |
| Unit carries a flag | `u.carryingFlagId` | `u.carryingFlagId()` | `u.carrying_flag_id` |
| Flag carrier | `f.carrierUnitId` | `f.carrierUnitId()` | `f.carrier_unit_id` |
| Available at base | `f.atBase` | `f.atBase()` | `f.at_base` |
| Already scored | `f.captured` | `f.captured()` | `f.captured` |
| Pickup total | `s.flagPickups` | `s.flagPickups()` | `s.flag_pickups` |
| Score entry | `s.teamId`, `s.score` | `s.teamId()`, `s.score()` | `s.team_id`, `s.score` |

- A free, empty-handed unit picks up an enemy flag automatically within its own radius plus 0.8 field units of the flag. In regulation the unit must be in the owner's territory. Look for an uncaptured flag with no carrier. A drifting flag can be available while `atBase` is false.
- Once carrying, steer into your own territory. You can score even if your own flag is away. The roster's `flagSpeedMultiplier` (Rust `flag_speed_multiplier`) scales top speed while carrying, by default to 99%, in addition to terrain effects. A tag or hazard returns the flag to its base without a capture.
- Each capture normally awards one point. A captured flag stays out of play until the field resets. When **all flags of any one owner** have been captured, the round ends for everyone. Merely picking up the last flag does not end it.
- In two-team play outside solo Practice, jailing every opposing unit simultaneously earns one point and ends the round. Hazards count. Captures by the same scoring team on that tick add no extra points. Both teams can score on one tick.
- To detect a change, compare `scores` to saved totals keyed by team ID, then replace the saved totals. A score delta alone cannot identify the cause or the placement window. For that window use the [score-break subscription](#score-break-examples).

## Overtime

Normal matches have five minutes of regulation by default. Hosts can choose 1–118 minutes or set the limit to zero for untimed play. Practice is untimed. If first place is tied at the buzzer, **all teams** keep playing for up to 90 seconds. The first team alone in the lead after a scoring tick wins.

Loose flags drift along random paths. On a field with a route to an opponent, each flag has about a 50% chance of reaching opposing territory within a minute of uninterrupted drift. Follow its current position. You can steal an enemy flag anywhere, even at home. The defender exclusion circle stays at the original base. A tag or hazard sends the flag back there to drift again.

Ending a match early uses score alone. If the lead is still tied at 90 seconds, compare successful flag pickups by the tied leaders across the entire match. Repeat steals count, even if the carrier never scores. A remaining tie is a draw in a normal match. In tournaments, each team still tied has an equal chance to win.

While play continues the phase stays `running`. Read `state.clock?.overtime` and `state.clock?.secondsRemaining` in Node.js. In Java, check `state.clock() != null` before calling `overtime()` or `secondsRemaining()` on it. In Rust, `state.clock` is an `Option<MatchClock>` with `overtime` and `seconds_remaining`. The clock counts down the current period and freezes on pause. An untimed match has no clock. If you steal a flag in your own territory, stay home through the next scoring tick.

## Tagging and jail

A free defender tags a free invader when their centers are both in the defender's territory and their disks touch or overlap. Your home territory is safe from tags. Defenders must stay outside their own uncaptured flag's exclusion circle, even while the flag is carried. An attacker fully inside the ring is sheltered from those defenders. Contact at the edge can still tag it. Give the base `defenderExclusionRadius` (Rust `defender_exclusion_radius`) plus your radius when defending.

A tag sends the invader to the defender's jail. A hazard sends it to the opponent's jail, choosing uniformly among opposing jails with three or more teams.

### Rescue a teammate

1. Find jailed teammates. Inspect `jailed` and `jailLocked` in Node, `jailed()` and `jailLocked()` in Java, or `jailed` and `jail_locked` in Rust. Locate the holding jail by comparing their positions with opposing jail rectangles.
2. Wait for the lock to clear. It lasts **five seconds of active play by default** (`jailLockSeconds` or `jail_lock_seconds`). Pauses and score breaks do not count. An unlocked prisoner can steer inside the jail but cannot free itself.
3. Send a free teammate from outside the jail so its **center crosses inside** without being tagged. That entry frees all unlocked teammates there, in place. A single entry can free multiple prisoners. Waiting inside cannot trigger another rescue.
4. **Leave the jail immediately.** Successful rescues on the same tick start one shared cooldown for that jail. For 15 seconds of active play by default (`jailbreakCooldownSeconds`, minimum 1), no team can rescue anyone there. When the dashed outline becomes solid, every free unit whose center is inside or on the edge goes to jail. That includes rescuers and late arrivals. They return their flags and start normal locks. Existing prisoners keep their locks.
5. Check the jail owner’s remaining ticks in `state.jailbreakCooldownTicks[ownerId] ?? 0` (Node), `state.jailbreakCooldownTicks().getOrDefault(ownerId, 0)` (Java) or `state.jailbreak_cooldown_ticks.get(owner_id).copied().unwrap_or(0)` (Rust). Divide by the tick rate for seconds. Pauses and score breaks freeze cooldowns. Field resets clear them. Wait for both the cooldown and the prisoner’s lock to end before crossing in again.

Solo Practice and games with three or more teams have no jail points. If **every unit on the field** is jailed, the field resets after one second without a score countdown or placement window.

## Formations

Read the lobby snapshot's unit positions and rotations for the current formation. The optional `teamSetup` entries keyed by team ID (Rust `team_setup`) record overrides and readiness. They can omit units placed by the game.

Return a `ConfigureTeamPayload` from `setup`. Set optional names and a list of unit overrides. Use each controlled unit ID at most once. You can change facing while keeping the assigned position, as the starter does in 1v1.

| SDK | Per-unit override |
| --- | --- |
| Node.js | `{ unitId, startingPosition: { x, y }, startingRotation: angle }` |
| Java | `new UnitSetup(unitId, null, new Vec2(x, y), angle)` with floats |
| Rust | `UnitSetup { unit_id, name: None, starting_position: Some(Vec2 { x, y }), starting_rotation: Some(angle) }` |

Omit a field to retain its existing override (Java `null`, Rust `None`). Angles must be finite radians. The whole unit disk must fit in your territory and the field, clear of walls, your jail, your flag zones and other starting disks. Its center must be off hazardous terrain. The game places units without position overrides in available slots. Leave the formation unchanged if unsure of clearance.

Changing lobby setup clears readiness. The runner waits for the setup acknowledgement before signaling ready. Official tournaments keep the registered team name. **Obstacle Course** fixes both spawn and heading and ignores overrides.

Team names are unique within a match. If your bot requests another team's name, the server rejects the whole setup with `team_name_taken` and keeps your previous setup. Choose a different name or omit it to keep the assigned one. Repeating your own setup after a disconnect is safe.

### Can I change team positions after a flag is captured?

**Only during a round-ending score break.** Look at the countdown's `resetsField` (Rust `resets_field`). The scoring team's identity alone cannot tell you whether the field will reset.

| Score break | What happens | What your team can change |
| --- | --- | --- |
| Ordinary capture, 3 seconds | The owner still has flags in play and no other score ends the round. Movement freezes, then continues from the same field. | No placement changes. Reassess targets in `inputs`. |
| Round-ending score, 5 seconds | A team lost its last flag or a jail point ended the round. With **2 seconds remaining**, flags return, prisoners are freed and units appear at their next starts. | Either side can submit valid starting positions and/or rotations throughout the running countdown, including after the reveal. Omit team and unit names. |

Submit early. Accepted changes before the reveal affect the next formation. Later changes during the window update the revealed formation immediately. If you send nothing, existing starting overrides carry forward. The score break stays in the running phase unless the host pauses. Placement is unavailable while paused.

The editable controller's `setup` only runs in a lobby. A score break has no lobby. The round `onReset` (Rust `on_reset`) arrives **after placement closes**, and an ordinary capture has no reset hook. The strategy receives snapshots in `inputs`, but has no countdown callback or team configuration command.

### Score-break examples

Use a lower-level **controller** connection for these fragments. Enable score breaks when connecting to the hosted game. Keep your normal lobby, input, acknowledgement, error and reconnect handling. See [API.md](API.md) for the client and [runner contract](BOT_CONTRACT.md#controller-lifecycle) for the responsibilities you take on.

Each example sends one update on the five-second announcement. Use a current teammate's ID (`unitId` or `unit_id`), a legal `start` point and an `angle` in radians calculated for this fixture. The countdown also supplies the scoring `teamIds` (Rust `team_ids`). A null countdown (Rust `None`) clears the break. If you connect late, act once on the first remaining round-ending update while running instead of requiring exactly five seconds. Check the acknowledgement or rejection before assuming placement changed.

In **Node.js**, use a `ProgramTheFlagClient` and a `{ x, y }` start.

```js
client.onScoreBreak = ({ countdown }) => {
  if (countdown?.resetsField && countdown.secondsRemaining === 5) {
    client.configureTeam({ units: [
      { unitId, startingPosition: start, startingRotation: angle }
    ] });
  }
};
await client.connect({ scoreBreaks: true });
```

In **Java**, use a `ProgramTheFlagClient`, a `Protocol.Vec2` start and a `float` angle.

```java
client.onScoreBreak((scoreBreak, tick) -> {
    var c = scoreBreak.countdown();
    if (c != null && c.resetsField() && c.secondsRemaining() == 5) {
        var unit = new Protocol.UnitSetup(unitId, null, start, angle);
        client.configureTeam(new Protocol.ConfigureTeamPayload(null, java.util.List.of(unit)));
    }
});
client.connect(java.util.Map.of(), true).join();
```

In **Rust**, use a `Client`, a `Vec2` start and an `f32` angle. Fold the score branch into your event loop.

```rust
use program_the_flag_sdk::{ConnectOptions, protocol::{ConfigureTeamPayload, ServerMessage, UnitSetup}};

let mut session = client.connect_with(ConnectOptions {
    score_breaks: true, ..Default::default()
}).await?;
while let Some(event) = session.next_event().await? {
    if let ServerMessage::ScoreBreak(score) = event.message {
        if score.countdown.is_some_and(|c| c.resets_field && c.seconds_remaining == 5) {
            session.configure_team(ConfigureTeamPayload {
                name: None,
                units: vec![UnitSetup {
                    unit_id: unit_id.clone(), name: None,
                    starting_position: Some(start), starting_rotation: Some(angle),
                }],
            }).await?;
        }
    }
}
```

## Match lifecycle

```text
Lobby → setup() → acknowledgement → Ready → start → Running → inputs()
                                                    ├─ Pause → resume → inputs()
                                                    ├─ Ordinary capture → 3s break → continue
                                                    ├─ Round-ending score → 5s formation window
                                                    │                      └─ reveal at 2s left
                                                    │                         → round reset → continue
                                                    ├─ Host reset → lobby → match hook → setup()
                                                    └─ End of match → disconnect or wait for fixture
```

The snapshot phases are `lobby`, `running` and `paused` (Rust `MatchPhase::Lobby`, `Running`, `Paused`). Ready is a team signal. The host starts a normal match. Online Practice starts on readiness. In a manual Local Practice lobby, start in the browser.

The runner calls `inputs` only on eligible running snapshots. A pause suspends calls, clears active controls and freezes the simulation clock. A score break freezes physics, jail locks and jailbreak cooldowns while ticks and eligible callbacks continue. A scoreless all-jailed retry also ends with a round reset. Match completion is signaled through the session or tournament result. There is no `finished` strategy phase.

## Tournament lifecycle

### How do I connect to subsequent tournament matches?

**Run one join command from the SDK root and keep it running.** Replace `TOURNAMENT_ID` with the event ID. Sign in with the entrant's account. To register a new team, append `--team "Night Owls"` or use the name saved in your profile. The command resumes an existing team with its registered name.

| SDK | Join or resume |
| --- | --- |
| Node.js | `npm run tournament -- join TOURNAMENT_ID` |
| Java | `./gradlew tournament join TOURNAMENT_ID` (Windows `gradlew.bat tournament join TOURNAMENT_ID`) |
| Rust | `cargo run --locked --bin ptf -- tournament join TOURNAMENT_ID` |

```text
Register or resume → follow with the same tournament key → waiting
  waiting ├─ bye → advance without playing → waiting
          ├─ fixture opens → new lobby → setup() → Ready → play
          │   ├─ connection lost → reconnect to current play or lobby
          │   ├─ organizer retries → waiting → replacement fixture → new lobby
          │   └─ official result → waiting for next fixture or stage
          └─ eliminated or event complete → runner exits
```

- The runner reuses the tournament controller URL, team ID and key. It waits and retries on HTTP 409 or 503, and stops on 410. A rejected credential (401) needs attention. A socket closing between fixtures is normal. You do not need a match reservation for each game.
- Treat each fresh lobby, including a replacement, as a new setup. **Your side can change** even when your team ID stays the same. Re-read territory, flag bases, roster, unit IDs, terrain, tick rate and input limit. The runner updates its pacing. A reconnect directly into play can skip the lobby.
- In groups, a win earns 3 standings points and a loss earns 0. Qualification depends on group standings. Every stage uses the same [overtime rules](#overtime). The winner of the final is champion.
- If you close the terminal, rerun the same command with the same server and account. The CLI reuses the key in the OS credential store. If using `--credential-file`, pass the same private file on both launches. For an already issued key, supply it privately through `PTF_CREDENTIAL` and add `--supplied`. Use `--replace` only to revoke a lost key and disconnect its old controller. Never log or commit keys.

See [terminal recovery and private invitations](PLAYER_GUIDE.md#enter-or-resume-from-a-terminal) and [manual connection alternatives](PLAYER_GUIDE.md#host-and-enter-tournaments). For a custom account client, use `participation` to poll progress or `runTournament` (Rust `run_tournament`) to follow automatically. Check the key issuance rules there before switching clients.

## Strategy memory

The simulation owns the field, score, clock, flags, jail locks and accepted setup. Your bot owns its targets, timers and assignments. The runner retains the same strategy across snapshots and reconnects in one process. A process restart loses in-memory decisions even if the CLI has saved a key.

Keep state in Node module variables, Java `Controller` instance fields or Rust `Bot` fields. The Rust starter uses a unit struct. If adding fields, initialize them when constructing `controller::Bot` in `bot/main.rs`, for example with `#[derive(Default)]` and `controller::Bot::default()`.

| Transition | Simulation and runner | Your strategy |
| --- | --- | --- |
| New snapshot | Updated positions, possession and scores | Recalculate decisions. Drop targets that disappeared or became unavailable. |
| Pause and resume | Same match and time on resume | Preserve the plan and issue fresh inputs when called. |
| Ordinary capture | Score changes without a reset hook | Reassess possession, targets and remaining flags. |
| Round reset | Field restored, scores and clock continue, no lobby | Clear round-specific targets, assignments and timers in the round hook. |
| Host reset after play | Lobby, zero clock and scores, readiness cleared, previous setup can remain | Clear match and round memory in the match hook before the next `setup`. |
| Reconnect to ongoing match | First snapshot can already be running | Reconcile retained memory with current IDs, configuration, score and possession. |
| New tournament fixture | New configuration and roster, possibly a different side | Rebuild assignments, paths and timing using the new limits. |

| SDK | Hook | Round | Match |
| --- | --- | --- | --- |
| Node.js | `export function onReset(reason, context)` | `"round"` | `"match"` |
| Java | `onReset(BotRunner.ResetReason reason, BotRunner.Context context)` | `BotRunner.ResetReason.ROUND` | `BotRunner.ResetReason.MATCH` |
| Rust | `on_reset(&mut self, reason: ResetReason, context: &Context)` | `ResetReason::Round` | `ResetReason::Match` |

The first lobby goes straight to setup. After play, the next lobby triggers the match hook before setup even if a reset event arrives late. If a reconnect misses the lobby and its first tick is lower than the last observed tick, the runner also signals a new match. Initialize from the current state even when no hook ran. A `round_reset` event can arrive after its snapshot. The hook reports the event tick. See [controller lifecycle](BOT_CONTRACT.md#controller-lifecycle).

## Testing strategies

First run the build check in [AGENTS.md](AGENTS.md) and [test the selected bot offline](PLAYER_GUIDE.md#test-your-bot) with `bot test`. After dependencies are installed, this uses scripted local connections and requires no account. It checks readiness, input batches, pauses, resets, reconnects and tournament progression. It accepts neutral commands. A pass cannot prove a particular route, timing or capture.

| Behavior to verify | Scenario and observation |
| --- | --- |
| Opening delay or memory | Test decisions just below and at three seconds, including skipped ticks. In [Local Practice](PLAYER_GUIDE.md#practice-on-your-computer), pause, resume and reset without restarting the bot. Only a new match should repeat a match opening. |
| Side, pursuit and return | Start fresh [1v1 sessions](PLAYER_GUIDE.md#practice-exercises) until you see both sides. A reset keeps the same side. Check pickup, braking and the carrier crossing home. |
| Clearance and hazards | Use Obstacle Course for walls, ice and lava. Check that the runner restarts its route after a scoreless reset. |
| Jail rescue | Use multiple teammates in Local Practice. Watch a free teammate enter after unlock. Test a premature entry followed by exit and re-entry. |
| Formation changes | Use a match with multiple flags per team. Compare an ordinary capture and a last-flag score. Check the countdown, setup acknowledgement and revealed positions. |
| Real server inputs | With permission, run private Online Practice. [Read the summary](PLAYER_GUIDE.md#read-online-practice-results) for commanded units, crossings, pickups, `flagReturns` and `jailPoints`. Verify the requested behavior in the watch view. |

For a comparison, keep the map, roster, side and opponent the same. Record what you observed. To load edited code, restart the bot after resetting the match. A reset alone keeps the same process.
