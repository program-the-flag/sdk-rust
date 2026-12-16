//! Protocol-v2 MessagePack state frames. Only a fully validated keyframe can replace the baseline.
use crate::{Error, MAX_MESSAGE_BYTES, protocol::*};
use serde::Deserialize;
use std::{collections::HashSet, io::Cursor};

#[derive(Deserialize)]
struct Index(
    Vec<String>,
    Vec<(UnitId, TeamId, String)>,
    Vec<(FlagId, TeamId)>,
);

type TeamRow = (bool, Option<String>, Option<u64>);
#[derive(Deserialize)]
struct UnitRow(f32, f32, f32, f32, f32, f32, bool, Option<usize>, bool);

type FlagRow = (f32, f32, Option<usize>, bool, bool);

#[derive(Deserialize)]
struct Frame(
    u8,
    u8,
    u64,
    u64,
    u64,
    String,
    Option<Index>,
    Vec<u32>,
    Vec<TeamRow>,
    Vec<UnitRow>,
    Vec<FlagRow>,
    #[serde(default)] Option<(Option<MatchClock>, Vec<u32>)>,
    #[serde(default)] Option<Vec<u32>>,
);

fn identifier(value: &str) -> bool {
    !value.is_empty() && value.len() <= 256
}

impl Index {
    fn valid(&self) -> bool {
        let Index(team_ids, unit_ids, flag_ids) = self;
        let teams: HashSet<_> = team_ids.iter().collect();
        let mut units = HashSet::new();
        let mut flags = HashSet::new();
        teams.len() == team_ids.len()
            && teams.iter().all(|id| identifier(id))
            && unit_ids.iter().all(|(id, team, archetype)| {
                identifier(id) && identifier(archetype) && teams.contains(team) && units.insert(id)
            })
            && flag_ids
                .iter()
                .all(|(id, team)| identifier(id) && teams.contains(team) && flags.insert(id))
    }
}

#[derive(Default)]
pub(crate) struct Decoder {
    pub(crate) local_practice: bool,
    baseline: Option<(u64, Index)>,
    latest_version: u64,
}

pub(crate) enum Decoded {
    Snapshot(u64, StateSnapshot, bool),
    MissingBaseline,
    Stale,
}

impl Decoder {
    pub(crate) fn decode(&mut self, bytes: &[u8]) -> Result<Decoded, Error> {
        if bytes.len() > MAX_MESSAGE_BYTES {
            return Err(Error::protocol("state frame too large"));
        }
        let mut de = rmp_serde::Deserializer::new(Cursor::new(bytes));
        let Frame(
            wire,
            kind,
            version,
            base,
            tick,
            phase,
            new_index,
            scores,
            teams,
            units,
            flags,
            extra,
            cooldowns,
        ) = Frame::deserialize(&mut de).map_err(Error::protocol)?;
        if de.position() != bytes.len() as u64
            || !matches!(
                (wire, bytes[0], extra.is_some(), cooldowns.is_some()),
                (2, 0x9b, false, false) | (3, 0x9c, true, false) | (4, 0x9d, true, true)
            )
            || !(1..=MAX_WIRE_INTEGER).contains(&version)
            || tick > MAX_WIRE_INTEGER
        {
            return Err(Error::protocol("invalid state header or trailing bytes"));
        }
        let (clock, pickups) = extra.unwrap_or_else(|| (None, vec![0; scores.len()]));
        if cooldowns.as_ref().is_some_and(|ticks| {
            ticks.len() != scores.len()
                || ticks
                    .iter()
                    .any(|&v| v > u32::from(u16::MAX) * u32::from(MAX_TICK_RATE_HZ))
        }) {
            return Err(Error::protocol("invalid jailbreak cooldowns"));
        }
        if pickups.len() != scores.len() {
            return Err(Error::protocol("invalid flag pickup count"));
        }
        let phase = match phase.as_str() {
            "lobby" => MatchPhase::Lobby,
            "running" => MatchPhase::Running,
            "paused" => MatchPhase::Paused,
            _ => return Err(Error::protocol("invalid state phase")),
        };
        let max_units = if self.local_practice {
            LOCAL_MAX_TOTAL_UNITS
        } else {
            MAX_TOTAL_UNITS
        };
        if teams.len() > MAX_TEAMS
            || teams.len() != scores.len()
            || units.len() > max_units
            || flags.len() > MAX_TEAMS * MAX_FLAGS_PER_TEAM as usize
            || teams.iter().any(|(_, id, seq)| {
                id.as_deref().is_some_and(|id| !identifier(id))
                    || seq.is_some_and(|s| s > MAX_WIRE_INTEGER)
            })
            || units.iter().any(
                |&UnitRow(x, y, vx, vy, rot, spin, jailed, carried, jail_locked)| {
                    ![x, y, vx, vy, rot, spin].into_iter().all(f32::is_finite)
                        || carried.is_some_and(|i| i >= flags.len())
                        || jail_locked && !jailed
                },
            )
            || flags.iter().any(|&(x, y, carrier, _, _)| {
                !x.is_finite() || !y.is_finite() || carrier.is_some_and(|i| i >= units.len())
            })
        {
            return Err(Error::protocol("invalid state rows"));
        }
        let index = match (kind, base, &new_index) {
            (1, 0, Some(index)) if index.valid() => index,
            (2, 1.., None) if base < version => match &self.baseline {
                Some((saved, index)) if *saved == base => index,
                _ => return Ok(Decoded::MissingBaseline),
            },
            _ => {
                return Err(Error::protocol(
                    "invalid keyframe reference or identity table",
                ));
            }
        };
        let Index(team_ids, unit_ids, flag_ids) = index;
        if (teams.len(), units.len(), flags.len())
            != (team_ids.len(), unit_ids.len(), flag_ids.len())
        {
            return Err(Error::protocol("row counts differ from keyframe"));
        }
        if version <= self.latest_version {
            // A recovered baseline can precede the most recent snapshot.
            if let Some(index) = new_index
                && self
                    .baseline
                    .as_ref()
                    .is_none_or(|(saved, _)| version > *saved)
            {
                self.baseline = Some((version, index));
            }
            return Ok(Decoded::Stale);
        }
        let snapshot = StateSnapshot {
            jailbreak_cooldown_ticks: team_ids
                .iter()
                .zip(cooldowns.unwrap_or_default())
                .filter(|(_, left)| *left > 0)
                .map(|(id, left)| (id.clone(), left))
                .collect(),
            clock,
            phase,
            scores: scores
                .into_iter()
                .zip(team_ids)
                .zip(pickups)
                .map(|((score, id), flag_pickups)| TeamScore {
                    flag_pickups,
                    team_id: id.clone(),
                    score,
                })
                .collect(),
            teams: teams
                .into_iter()
                .zip(team_ids)
                .map(
                    |(
                        (controller_connected, controller_connection_id, last_processed_sequence),
                        id,
                    )| TeamState {
                        team_id: id.clone(),
                        controller_connected,
                        controller_connection_id,
                        last_processed_sequence,
                    },
                )
                .collect(),
            units: units
                .into_iter()
                .zip(unit_ids)
                .map(
                    |(
                        UnitRow(
                            x,
                            y,
                            vx,
                            vy,
                            rotation,
                            angular_velocity,
                            jailed,
                            flag,
                            jail_locked,
                        ),
                        (id, team, archetype),
                    )| UnitState {
                        id: id.clone(),
                        team_id: team.clone(),
                        archetype_id: archetype.clone(),
                        position: Vec2 { x, y },
                        velocity: Vec2 { x: vx, y: vy },
                        rotation,
                        angular_velocity,
                        jailed,
                        jail_locked,
                        carrying_flag_id: flag.map(|i| flag_ids[i].0.clone()),
                    },
                )
                .collect(),
            flags: flags
                .into_iter()
                .zip(flag_ids)
                .map(
                    |((x, y, carrier, at_base, captured), (id, team))| FlagState {
                        id: id.clone(),
                        team_id: team.clone(),
                        position: Vec2 { x, y },
                        at_base,
                        captured,
                        carrier_unit_id: carrier.map(|i| unit_ids[i].0.clone()),
                    },
                )
                .collect(),
        };
        if let Some(index) = new_index {
            self.baseline = Some((version, index));
        }
        self.latest_version = version;
        Ok(Decoded::Snapshot(tick, snapshot, kind == 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(kind: &str) -> Vec<u8> {
        let frames: serde_json::Value =
            serde_json::from_str(&crate::test_support::read_fixture("state-frames.json")).unwrap();
        let hex = frames[kind].as_str().unwrap();
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn jailbreak_cooldown_frames() {
        let mut decoder = Decoder::default();
        for (frame, remaining) in [("cooldown", 450), ("cooldownDynamic", 447)] {
            let Decoded::Snapshot(_, state, _) = decoder.decode(&fixture(frame)).unwrap() else {
                panic!("no snapshot")
            };
            assert_eq!(state.jailbreak_cooldown_ticks.len(), 1);
            assert_eq!(state.jailbreak_cooldown_ticks["blue"], remaining);
            assert!(state.clock.unwrap().overtime);
        }
    }

    #[test]
    fn overtime_state() {
        let mut decoder = Decoder::default();
        for (frame, remaining, steals) in [("overtime", 90, 3), ("overtimeDynamic", 89, 4)] {
            let Decoded::Snapshot(_, state, _) = decoder.decode(&fixture(frame)).unwrap() else {
                panic!("no snapshot")
            };
            assert_eq!(
                state.clock,
                Some(MatchClock {
                    overtime: true,
                    seconds_remaining: remaining
                })
            );
            assert_eq!(state.scores[1].flag_pickups, steals);
        }
    }

    #[test]
    fn decodes_jail_lock_and_recovers_its_own_baseline() {
        let mut decoder = Decoder::default();
        let Ok(Decoded::Snapshot(_, locked, true)) = decoder.decode(&fixture("keyframe")) else {
            panic!("expected a jail snapshot");
        };
        assert!(locked.units[1].jail_locked);
        let Ok(Decoded::Snapshot(_, unlocked, false)) = decoder.decode(&fixture("dynamic")) else {
            panic!("expected an unlocked snapshot");
        };
        assert!(unlocked.units[1].jailed);
        assert!(!unlocked.units[1].jail_locked);
    }

    #[test]
    fn retains_recovered_keyframe_without_replaying_an_older_snapshot() {
        let mut decoder = Decoder::default();
        let keyframe = fixture("keyframe");
        let mut dynamic: serde_json::Value = rmp_serde::from_slice(&fixture("dynamic")).unwrap();
        decoder.decode(&keyframe).unwrap();
        dynamic[2] = 4.into();
        decoder
            .decode(&rmp_serde::to_vec(&dynamic).unwrap())
            .unwrap();

        let mut recovered: serde_json::Value = rmp_serde::from_slice(&keyframe).unwrap();
        recovered[2] = 3.into();
        let bytes = rmp_serde::to_vec(&recovered).unwrap();
        assert!(matches!(decoder.decode(&bytes), Ok(Decoded::Stale)));
        assert!(matches!(decoder.decode(&keyframe), Ok(Decoded::Stale)));
        dynamic[2] = 5.into();
        dynamic[3] = 3.into();
        assert!(matches!(
            decoder.decode(&rmp_serde::to_vec(&dynamic).unwrap()),
            Ok(Decoded::Snapshot(..))
        ));
    }

    #[test]
    fn invalid_frames_preserve_the_last_good_index() {
        let mut decoder = Decoder::default();
        let keyframe = fixture("keyframe");
        assert!(matches!(
            decoder.decode(&keyframe),
            Ok(Decoded::Snapshot(20, _, true))
        ));
        let original: serde_json::Value = rmp_serde::from_slice(&keyframe).unwrap();
        for (row, replacement) in [
            (0, serde_json::json!(1)),
            (2, serde_json::json!(MAX_WIRE_INTEGER + 1)),
            (5, serde_json::json!("unknown")),
            (7, serde_json::json!([])),
            (10, serde_json::json!([[0, 0, 999, true, false]])),
        ] {
            let mut invalid = original.clone();
            invalid[2] = 3.into();
            invalid[row] = replacement;
            assert!(matches!(
                decoder.decode(&rmp_serde::to_vec(&invalid).unwrap()),
                Err(Error::Protocol(_))
            ));
        }
        let mut trailing = keyframe;
        trailing.push(0);
        assert!(decoder.decode(&trailing).is_err());
        assert!(matches!(
            decoder.decode(&fixture("dynamic")),
            Ok(Decoded::Snapshot(23, _, false))
        ));
    }
}
