// Edit inputs and optional setup here. The SDK runner handles lobby phases and reconnects.
// From the SDK checkout, run npm run play -- bot test ../my-bot/bot.toml after edits.
// Lobby only: export function setup(state, { teamId, teamName }) { ... }
// Optional hook: export function onReset(reason, context) { ... }
// The first lobby calls setup directly. Clear match memory on "match" before the next setup.
// "round" signals a field reset during play. The clock continues and setup is skipped.

// inputs runs only during play and resumes after pauses. Calls can skip ticks.
// Use context.tick or destructure elapsedSeconds below for timing (e.g. elapsedSeconds < 3).
// The simulation clock freezes during pauses and advances during score breaks.
export function inputs(state, { teamId }) {
  // Return one command per free unit on every call, even while waiting.
  // Set all three axes to zero for neutral units. [] skips the entire send.
  return state.units.filter(unit => unit.teamId === teamId && !unit.jailed)
    .map(unit => ({ unitId: unit.id, forward: 1, lateral: 0, turn: 0 }));
}
