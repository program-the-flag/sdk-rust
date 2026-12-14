// Edit inputs and optional setup here. The SDK runner handles lobby phases and reconnects.
// From the SDK checkout, run cargo run --locked --bin ptf -- bot test after edits.
use program_the_flag_sdk::{
    protocol::{
        ConfigureTeamPayload, MatchConfig, StateSnapshot, SymmetryAxis, UnitInput, UnitSetup,
        UnitState, Vec2,
    },
    runner::{Context, ResetReason, Strategy},
};

pub struct Bot;

impl Strategy for Bot {
    // Optional. On ResetReason::Match, clear match memory before the next setup.
    // ResetReason::Round means the field reset without setup or a clock restart.
    fn on_reset(&mut self, _reason: ResetReason, _context: &Context) {}

    // Lobby only. The first setup has no preceding reset.
    // Use the assigned team ID to find our runners. The setup may also supply a custom team name.
    // The SDK sends this formation in the lobby and signals ready after acknowledgement.
    fn setup(&mut self, state: &StateSnapshot, context: &Context) -> ConfigureTeamPayload {
        let mut setup = ConfigureTeamPayload {
            name: Some(context.team_name.clone()),
            units: vec![],
        };
        let runners: Vec<_> = state
            .units
            .iter()
            .filter(|u| u.team_id == context.team_id)
            .collect();
        let Some(flag) = state.flags.iter().find(|f| f.team_id != context.team_id) else {
            return setup;
        };
        // Face the opposing flag from the assigned spawn on either side.
        if let [runner] = runners.as_slice() {
            setup.units.push(UnitSetup {
                unit_id: runner.id.clone(),
                name: None,
                starting_position: None,
                starting_rotation: Some((flag.position.y - runner.position.y).atan2(flag.position.x - runner.position.x)),
            });
            return setup;
        }
        if runners.len() != 2 || !context.config.as_ref().is_some_and(fits_opening) {
            return setup;
        }

        // Face the flag from opposite ends of midfield, just inside our own half.
        let x = if flag.position.x > 50.0 { 48.0 } else { 52.0 };
        for (i, unit) in runners.iter().enumerate() {
            let y = if i == 0 { 5.0 } else { 55.0 };
            setup.units.push(UnitSetup {
                unit_id: unit.id.clone(),
                name: Some(if i == 0 { "North" } else { "South" }.into()),
                starting_position: Some(Vec2 { x, y }),
                starting_rotation: Some((flag.position.y - y).atan2(flag.position.x - x)),
            });
        }
        setup
    }

    // Running only. Pausing stops inputs and the clock. Resuming continues both.
    // context.tick can skip. To wait three seconds, send zero controls while context.elapsed_seconds() < 3.0.
    fn inputs(&mut self, state: &StateSnapshot, context: &Context) -> Vec<UnitInput> {
        // Return one command per free unit on every call, even while waiting.
        // Set all three axes to zero for neutral units. An empty vector skips the entire send.
        let Some(config) = &context.config else {
            return vec![];
        };
        let Some(team) = config.teams.iter().find(|t| t.id == context.team_id) else {
            return vec![];
        };
        let home = team.territory.center();
        state
            .units
            .iter()
            .filter(|u| u.team_id == context.team_id && !u.jailed)
            .map(|unit| {
                if unit.carrying_flag_id.is_none() {
                    UnitInput {
                        unit_id: unit.id.clone(),
                        forward: 1.0,
                        lateral: 0.0,
                        turn: 0.0,
                    }
                } else {
                    let home_angle = (home.y - unit.position.y).atan2(home.x - unit.position.x);
                    return_with_flag(unit, home_angle)
                }
            })
            .collect()
    }
}

fn return_with_flag(unit: &UnitState, home_angle: f32) -> UnitInput {
    let error = heading_error(unit, home_angle);
    // Brake along the runner's nose, then turn in place.
    let (forward, turn) = if error.abs() > std::f32::consts::FRAC_PI_2
        && unit.velocity.x.hypot(unit.velocity.y) > 0.1
    {
        let speed_ahead =
            unit.velocity.x * unit.rotation.cos() + unit.velocity.y * unit.rotation.sin();
        (-speed_ahead.clamp(0.0, 1.0), 0.0)
    } else {
        let facing_home = error.abs() < 0.05 && unit.angular_velocity.abs() < 0.1;
        (if facing_home { 1.0 } else { 0.0 }, steer(unit, error))
    };
    UnitInput {
        unit_id: unit.id.clone(),
        forward,
        lateral: 0.0,
        turn,
    }
}

// Take the short turn and damp the remaining spin.
fn heading_error(unit: &UnitState, target: f32) -> f32 {
    let difference = target - unit.rotation;
    difference.sin().atan2(difference.cos())
}

fn steer(unit: &UnitState, error: f32) -> f32 {
    (2.0 * error - unit.angular_velocity).clamp(-1.0, 1.0)
}

// Other maps and larger rosters can use their ordinary starting formation.
fn fits_opening(config: &MatchConfig) -> bool {
    let Some(map) = &config.map else { return false };
    map.symmetry_axis == SymmetryAxis::Vertical
        && map.field.width == 100.0
        && map.field.height == 60.0
        && map.terrain.is_empty()
        && map.home.jail.x + map.home.jail.width < 45.0
        && map
            .home
            .flags
            .iter()
            .all(|f| f.position.x + map.flag_zone_radius < 45.0)
        && config.roster.iter().all(|r| r.radius <= 2.0)
}
