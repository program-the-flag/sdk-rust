// Edit inputs and optional setup here. The SDK runner handles lobby phases and reconnects.
// From the SDK checkout, run cargo run --locked --bin ptf -- bot test ../my-bot/bot.toml after edits.
use program_the_flag_sdk::{
    protocol::{StateSnapshot, UnitInput},
    runner::{self, Context, ResetReason, Strategy},
};

struct Bot;

impl Strategy for Bot {
    // Optional. On ResetReason::Match, clear match memory before the next setup.
    // ResetReason::Round means the field reset without setup or a clock restart.
    fn on_reset(&mut self, _reason: ResetReason, _context: &Context) {}

    // The default setup runs only in the lobby. The SDK handles readiness.
    // The first setup has no preceding reset.

    // Running only. Pausing stops inputs and the clock. Resuming continues both.
    // context.tick can skip. To wait three seconds, send zero controls while context.elapsed_seconds() < 3.0.
    fn inputs(&mut self, state: &StateSnapshot, context: &Context) -> Vec<UnitInput> {
        // Return one command per free unit on every call, even while waiting.
        // Set all three axes to zero for neutral units. An empty vector skips the entire send.
        state.units.iter()
            .filter(|unit| unit.team_id == context.team_id && !unit.jailed)
            .map(|unit| UnitInput { unit_id: unit.id.clone(), forward: 1.0, lateral: 0.0, turn: 0.0 })
            .collect()
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    runner::run(Bot).await
}
