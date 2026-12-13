// Edit inputs and optional setup here. The SDK runner handles lobby phases and reconnects.
// From the SDK checkout, run npm run play -- bot test ../my-bot/bot.toml after edits.
// Replace this strategy with your bot's decisions.
export function inputs(state, { teamId }) {
  return state.units.filter(unit => unit.teamId === teamId && !unit.jailed)
    .map(unit => ({ unitId: unit.id, forward: 1, lateral: 0, turn: 0 }));
}

// Optional: export function setup(state, { teamId, teamName }) { ... }
