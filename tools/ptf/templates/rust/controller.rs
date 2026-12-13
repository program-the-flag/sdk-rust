// Edit inputs and optional setup here. The SDK runner handles lobby phases and reconnects.
// From the SDK checkout, run cargo run --locked --bin ptf -- bot test ../my-bot/bot.toml after edits.
use program_the_flag_sdk::{
    protocol::{StateSnapshot, UnitInput},
    runner::{self, Context, Strategy},
};

struct Bot;

impl Strategy for Bot {
    fn inputs(&mut self, state: &StateSnapshot, context: &Context) -> Vec<UnitInput> {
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
