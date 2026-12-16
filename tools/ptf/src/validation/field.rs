//! Small scripted fields. The SDK export contains only public wire types.
use super::protocol::*;
use std::collections::HashSet;

pub struct Field {
    pub config: MatchConfig,
    pub state: StateSnapshot,
    pub side: usize,
}

impl Field {
    pub fn new(team_id: &str, side: usize, large: bool) -> Self {
        let half = if large { 65.0 } else { 50.0 };
        let archetype = if large { "scout" } else { "runner" };
        let count = if large { 4 } else { 2 };
        let opponent = match (team_id.starts_with("team-"), large) {
            (true, true) => "team-952106b160acf50d96a71834",
            (true, false) => "team-417296ca185084cd9bfa9172",
            (false, _) => "417296",
        };
        let mut teams = Vec::new();
        let mut state = StateSnapshot {
            jailbreak_cooldown_ticks: Default::default(),
            clock: None,
            phase: MatchPhase::Lobby,
            teams: vec![],
            scores: vec![],
            units: vec![],
            flags: vec![],
        };
        for index in 0..2 {
            let mine = index == side;
            let id = if mine { team_id } else { opponent };
            let x = if index == 0 { 0.0 } else { half };
            let flag = FlagConfig {
                id: format!("{id}-flag"),
                position: Vec2 {
                    x: if index == 0 { 8.0 } else { half * 2.0 - 8.0 },
                    y: 30.0,
                },
                defender_exclusion_radius: 4.0,
            };
            state.flags.push(FlagState {
                id: flag.id.clone(),
                team_id: id.into(),
                position: flag.position,
                carrier_unit_id: None,
                at_base: true,
                captured: false,
            });
            teams.push(TeamConfig {
                controller_type: ControllerType::External,
                id: id.into(),
                name: if mine { "Test team" } else { "Visitors" }.into(),
                color: if index == 0 { "#ef5b5b" } else { "#4f8ff7" }.into(),
                territory: Rect {
                    x,
                    y: 0.0,
                    width: half,
                    height: 60.0,
                },
                jail: Rect {
                    x: if index == 0 { 0.0 } else { half * 2.0 - 12.0 },
                    y: 0.0,
                    width: 12.0,
                    height: 8.0,
                },
                flags: vec![flag],
            });
            state.scores.push(TeamScore {
                flag_pickups: 0,
                team_id: id.into(),
                score: 0,
            });
            state.teams.push(TeamState {
                team_id: id.into(),
                controller_connected: true,
                controller_connection_id: Some(format!("seat-{index}")),
                last_processed_sequence: None,
            });
            for n in 1..=count {
                state.units.push(UnitState {
                    id: unit_id(id, archetype, n),
                    team_id: id.into(),
                    archetype_id: archetype.into(),
                    position: Vec2 {
                        x: x + half / 2.0,
                        y: 60.0 * f32::from(n) / f32::from(count + 1),
                    },
                    velocity: Vec2::ZERO,
                    rotation: if index == 0 {
                        0.0
                    } else {
                        std::f32::consts::PI
                    },
                    angular_velocity: 0.0,
                    jailed: false,
                    jail_locked: false,
                    carrying_flag_id: None,
                });
            }
        }
        let config = MatchConfig {
            seed: 1,
            tick_rate_hz: 30,
            update_rate_hz: 15,
            max_input_rate_hz: if large { 10 } else { 15 },
            jail_lock_seconds: 5,
            jailbreak_cooldown_seconds: 15,
            field: FieldConfig {
                width: 2.0 * half,
                height: 60.0,
            },
            flags_per_team: 1,
            teams,
            roster: vec![UnitArchetype {
                id: archetype.into(),
                count,
                radius: 1.2,
                top_speed: 12.0,
                forward_acceleration: 24.0,
                rearward_acceleration: 16.0,
                lateral_acceleration: 14.0,
                angular_acceleration: 8.0,
                flag_speed_multiplier: DEFAULT_FLAG_SPEED_MULTIPLIER,
            }],
            terrain: vec![],
            map: None,
            team_setup: Default::default(),
        };
        Self {
            config,
            state,
            side,
        }
    }

    pub fn team(&self) -> &str {
        &self.config.teams[self.side].id
    }

    fn owned(&self, id: &str) -> bool {
        self.state
            .units
            .iter()
            .any(|u| u.id == id && u.team_id == self.team())
    }

    pub fn inputs(&self, batch: &UnitInputsPayload) -> Result<(), &'static str> {
        let mut seen = HashSet::new();
        for row in &batch.inputs {
            if !self.owned(&row.unit_id) {
                return Err(
                    "Unknown or opposing unit. Read your current team and unit IDs from this fixture.",
                );
            }
            if !seen.insert(&row.unit_id) {
                return Err("Duplicate unit. Send one command per unit per batch.");
            }
            if !row.is_valid() {
                return Err("All control axes must be finite values between -1 and 1.");
            }
        }
        Ok(())
    }

    pub fn setup(&mut self, patch: ConfigureTeamPayload) -> Result<(), &'static str> {
        let team = &self.config.teams[self.side];
        let mut seen = HashSet::new();
        let mut setup = self
            .config
            .team_setup
            .get(self.team())
            .cloned()
            .unwrap_or_default();
        let invalid = |s: &String| s.trim().is_empty() || s.len() > 128;
        if patch.name.as_ref().is_some_and(invalid) {
            return Err("Use a nonblank team name of at most 128 bytes.");
        }
        setup.name = patch.name.or(setup.name);
        for unit in patch.units {
            if !self.owned(&unit.unit_id) || !seen.insert(unit.unit_id.clone()) {
                return Err("Configure each unit once using the assigned team's current unit IDs.");
            }
            if unit.name.as_ref().is_some_and(invalid)
                || unit.starting_rotation.is_some_and(|r| !r.is_finite())
            {
                return Err("Check unit names and starting rotations.");
            }
            if let Some(old) = setup.units.iter_mut().find(|u| u.unit_id == unit.unit_id) {
                old.name = unit.name.or(old.name.take());
                old.starting_position = unit.starting_position.or(old.starting_position);
                old.starting_rotation = unit.starting_rotation.or(old.starting_rotation);
            } else {
                setup.units.push(unit);
            }
        }
        // Both scripted fields have a single unit radius and no obstacles.
        let radius = self.config.roster[0].radius;
        let mut positions = Vec::new();
        for entry in &setup.units {
            if let Some(p) = entry.starting_position {
                let t = team.territory;
                let j = team.jail;
                let distance = |q: Vec2| (q.x - p.x).hypot(q.y - p.y);
                if !(t.x + radius..=t.x + t.width - radius).contains(&p.x)
                    || !(t.y + radius..=t.y + t.height - radius).contains(&p.y)
                    || distance(Vec2 {
                        x: p.x.clamp(j.x, j.x + j.width),
                        y: p.y.clamp(j.y, j.y + j.height),
                    }) < radius
                    || team
                        .flags
                        .iter()
                        .any(|f| distance(f.position) < f.defender_exclusion_radius + radius)
                    || positions.iter().any(|q| distance(*q) < 2.0 * radius)
                {
                    return Err(
                        "Place units inside their territory, clear of the jail, flag zones and each other.",
                    );
                }
                positions.push(p);
            }
            let unit = self
                .state
                .units
                .iter_mut()
                .find(|u| u.id == entry.unit_id)
                .unwrap();
            if let Some(p) = entry.starting_position {
                unit.position = p;
            }
            if let Some(r) = entry.starting_rotation {
                unit.rotation = r;
            }
        }
        self.config.team_setup.insert(team.id.clone(), setup);
        Ok(())
    }

    // Same compact v2 rows as the server. Identity order stays fixed for a
    // fixture. None of the scripted snapshots have a flag in transit.
    pub fn frame(
        &self,
        tick: u64,
        version: u64,
        baseline: u64,
    ) -> Result<Vec<u8>, rmp_serde::encode::Error> {
        let s = &self.state;
        let index = (baseline == 0).then(|| {
            (
                s.teams.iter().map(|t| &t.team_id).collect::<Vec<_>>(),
                s.units
                    .iter()
                    .map(|u| (&u.id, &u.team_id, &u.archetype_id))
                    .collect::<Vec<_>>(),
                s.flags
                    .iter()
                    .map(|f| (&f.id, &f.team_id))
                    .collect::<Vec<_>>(),
            )
        });
        let scores = s.scores.iter().map(|v| v.score).collect::<Vec<_>>();
        let teams = s
            .teams
            .iter()
            .map(|t| {
                (
                    t.controller_connected,
                    &t.controller_connection_id,
                    t.last_processed_sequence,
                )
            })
            .collect::<Vec<_>>();
        let units = s
            .units
            .iter()
            .map(|u| {
                (
                    u.position.x,
                    u.position.y,
                    u.velocity.x,
                    u.velocity.y,
                    u.rotation,
                    u.angular_velocity,
                    u.jailed,
                    (),
                    u.jail_locked,
                )
            })
            .collect::<Vec<_>>();
        let flags = s
            .flags
            .iter()
            .map(|f| (f.position.x, f.position.y, (), f.at_base, f.captured))
            .collect::<Vec<_>>();
        rmp_serde::to_vec(&(
            PROTOCOL_VERSION,
            if baseline == 0 { 1 } else { 2 },
            version,
            baseline,
            tick,
            s.phase,
            index,
            scores,
            teams,
            units,
            flags,
        ))
    }
}
