use program_the_flag_sdk::{
    protocol::{StateSnapshot, UnitInput},
    runner::{ Context, Strategy},
};

pub struct Bot;

impl Strategy for Bot {
    fn inputs(&mut self, state: &StateSnapshot, context: &Context) -> Vec<UnitInput> {
        state.units.iter()
            .filter(|unit| unit.team_id == context.team_id && !unit.jailed)
            .map(|unit| UnitInput { unit_id: unit.id.clone(), forward: 1.0, lateral: 0.0, turn: 0.0 })
            .collect()
    }
}
