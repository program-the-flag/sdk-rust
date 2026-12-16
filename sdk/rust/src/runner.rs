//! Standard controller runner for a local bot selected in the Program the Flag CLI.
use crate::{
    Client, Error, Event,
    player::LobbySetup,
    protocol::{
        ConfigureTeamPayload, GameEventKind, MatchConfig, MatchPhase, ServerMessage, StateSnapshot,
        UnitInput,
    },
};
use std::{env, error::Error as StdError, time::Duration};

/// Team and simulation clock for this callback.
pub struct Context {
    /// Resolved configuration for this fixture, including mirrored terrain.
    pub config: Option<MatchConfig>,
    /// Assigned team identifier.
    pub team_id: String,
    /// Requested display name.
    pub team_name: String,
    /// Server tick of this snapshot or reset event. Zero in the lobby.
    pub tick: u64,
}

impl Context {
    /// Simulation seconds since match start. Pauses freeze time, score breaks count,
    /// and a round reset keeps the clock running. Returns zero before configuration.
    pub fn elapsed_seconds(&self) -> f64 {
        self.config.as_ref().map_or(0.0, |config| {
            self.tick as f64 / f64::from(config.tick_rate_hz)
        })
    }
}

/// Why the strategy is being asked to clear persistent state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetReason {
    /// A match returned to the lobby or the next fixture began.
    Match,
    /// The field reset within the current match, with or without a score.
    Round,
}

/// Player-defined lobby setup and movement.
pub trait Strategy {
    /// Clear match or round memory. Match resets precede the next setup. Round resets
    /// arrive on the server event, which may follow the snapshot at the same tick.
    fn on_reset(&mut self, _reason: ResetReason, _context: &Context) {}

    /// Configure the team in the lobby.
    fn setup(&mut self, _state: &StateSnapshot, context: &Context) -> ConfigureTeamPayload {
        ConfigureTeamPayload {
            name: Some(context.team_name.clone()),
            units: vec![],
        }
    }

    /// Return inputs during running play only. Snapshots can skip simulation ticks.
    fn inputs(&mut self, state: &StateSnapshot, context: &Context) -> Vec<UnitInput>;
}

/// Keep match identity across connections. A host reset event can arrive on
/// either side of the lobby snapshot, so only the snapshot starts a new match.
#[derive(Default)]
struct Lifecycle {
    last_play_tick: Option<u64>,
    first_snapshot: bool,
    last_round_id: u64,
}

impl Lifecycle {
    fn observe(&mut self, event: &Event, context: &mut Context, strategy: &mut impl Strategy) {
        match &event.message {
            ServerMessage::StateSnapshot(state) => {
                let lobby = state.phase == MatchPhase::Lobby;
                let reset = self.last_play_tick.is_some_and(|previous| {
                    lobby || (self.first_snapshot && event.tick < previous)
                });
                self.first_snapshot = false;
                self.last_play_tick = (!lobby).then_some(event.tick);
                context.tick = if lobby { 0 } else { event.tick };
                if reset {
                    self.last_round_id = 0;
                    strategy.on_reset(ResetReason::Match, context);
                }
            }
            ServerMessage::GameEvent(game)
                if game.kind == GameEventKind::RoundReset && game.event_id > self.last_round_id =>
            {
                self.last_round_id = game.event_id;
                context.tick = event.tick;
                strategy.on_reset(ResetReason::Round, context);
            }
            _ => {}
        }
    }
}

fn status(event: &str) {
    println!("PTF_STATUS {{\"version\":1,\"event\":\"{event}\"}}");
}

struct Reconnects {
    tournament: bool,
    attempts: u8,
}

impl Reconnects {
    fn retry_transport(&mut self) -> bool {
        if self.attempts >= 5 || (!self.tournament && self.attempts == 0) {
            return false;
        }
        self.attempts += 1;
        true
    }

    fn disconnected(&mut self) -> bool {
        // A tournament normally closes the socket between successful fixtures.
        if self.tournament {
            self.attempts = 0;
        } else {
            self.attempts += 1;
        }
        self.attempts < 5
    }
}

/// Connect and run the strategy with the launcher environment.
pub async fn run(mut strategy: impl Strategy) -> Result<(), Box<dyn StdError>> {
    let result = play(&mut strategy).await;
    if result.is_err() {
        status("error");
    }
    result
}

async fn play(strategy: &mut impl Strategy) -> Result<(), Box<dyn StdError>> {
    let invite = env::var("PTF_LOCAL_INVITE").ok();
    let (url, credential) = if invite.is_some() {
        (String::new(), String::new())
    } else {
        (env::var("PTF_URL")?, env::var("PTF_CREDENTIAL")?)
    };
    let tournament = invite.is_none()
        && (env::var("PTF_ROLE").as_deref() == Ok("tournament")
            || url.contains("/ws/v2/tournaments/"));
    let client_is_practice = invite.is_none() && env::var("PTF_ROLE").as_deref() == Ok("practice");
    let client = if client_is_practice {
        Client::practice(url, credential)
    } else {
        Client::controller(url, env::var("PTF_TEAM_ID")?, credential)
    };
    let requested_name = env::var("PTF_TEAM_NAME")
        .ok()
        .filter(|name| !name.trim().is_empty());
    let mut context = Context {
        tick: 0,
        config: None,
        team_id: client.team_id().into(),
        team_name: requested_name.clone().unwrap_or_default(),
    };
    let mut lifecycle = Lifecycle::default();
    let mut reconnects = Reconnects {
        tournament,
        attempts: 0,
    };
    loop {
        let connection = if let Some(code) = &invite {
            let origin = env::var("PTF_LOCAL_ORIGIN")
                .unwrap_or_else(|_| "https://programtheflag.dev".into());
            crate::local_practice::Listener::invited(&origin, code)
                .await?
                .accept(&client)
                .await
        } else {
            client.connect().await
        };
        let mut session = match connection {
            Ok(session) => session,
            Err(Error::Handshake(410)) if tournament => {
                status("complete");
                return Ok(());
            }
            Err(Error::Handshake(409 | 503)) if tournament => {
                status("waiting");
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
            Err(Error::Transport(_)) if reconnects.retry_transport() => {
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        context.team_id = session.team_id().into();
        context.config = None;
        lifecycle.first_snapshot = true;
        status("connected");
        let mut lobby = LobbySetup::default();
        let mut interval = 1;
        let mut last_tick = None;
        let mut period = Duration::ZERO;
        let mut next_input = std::time::Instant::now();
        let timed = env::var_os("PTF_MATCH_SECONDS").is_some();
        let mut last_score = None;
        loop {
            let event = match session.next_event().await {
                Ok(Some(event)) => event,
                Ok(None) | Err(Error::Transport(_)) => break,
                Err(error) => return Err(error.into()),
            };
            // A late input can be rejected before the result frame is sent.
            if invite.is_none()
                && !client_is_practice
                && (matches!(&event.message, ServerMessage::MatchResult(_))
                    || matches!(&event.message, ServerMessage::Error(error)
                        if error.recoverable && error.code == "match_finished"))
            {
                if tournament {
                    break;
                }
                status("complete");
                return Ok(());
            }
            lifecycle.observe(&event, &mut context, strategy);
            let was_ready = lobby.is_ready();
            lobby
                .apply(&mut session, &event, &mut |state| {
                    strategy.setup(state, &context)
                })
                .await?;
            if !was_ready && lobby.is_ready() {
                status("ready");
            }
            match event.message {
                ServerMessage::MatchConfig(config) => {
                    period =
                        Duration::from_secs_f64(1.0 / f64::from(config.max_input_rate_hz.max(1)));
                    interval = u64::from(
                        config
                            .tick_rate_hz
                            .div_ceil(config.max_input_rate_hz.max(1)),
                    );
                    if requested_name.is_none()
                        && let Some(team) =
                            config.teams.iter().find(|team| team.id == context.team_id)
                    {
                        context.team_name = config
                            .team_setup
                            .get(&team.id)
                            .and_then(|setup| setup.name.as_ref())
                            .unwrap_or(&team.name)
                            .clone();
                    }
                    context.config = Some(config);
                }
                ServerMessage::StateSnapshot(state) if state.phase != MatchPhase::Running => {
                    last_tick = None;
                }
                ServerMessage::StateSnapshot(state)
                    if last_tick
                        .is_none_or(|tick| event.tick < tick || event.tick - tick >= interval) =>
                {
                    if timed && last_score.as_ref() != Some(&state.scores) {
                        println!(
                            "PTF_STATUS {}",
                            serde_json::json!({"version":1,"event":"score","scores":state.scores})
                        );
                        last_score = Some(state.scores.clone());
                    }
                    let now = std::time::Instant::now();
                    if invite.is_none() && !tournament && !client_is_practice && now < next_input {
                        continue;
                    }
                    let inputs = strategy.inputs(&state, &context);
                    if !inputs.is_empty() {
                        session.send_inputs(inputs).await?;
                        next_input = (next_input + period).max(now + period * 3 / 4);
                    }
                    last_tick = Some(event.tick);
                }
                // A running-state input may reach the server after a reset.
                ServerMessage::Error(error)
                    if error.recoverable && error.code == "invalid_phase" => {}
                ServerMessage::Error(error) if error.code == "rate_limited" => {
                    next_input = std::time::Instant::now() + period * 2;
                }
                ServerMessage::Error(error) => {
                    return Err(Error::Rejected(error).into());
                }
                _ => {}
            }
        }
        status("disconnected");
        if invite.is_some() {
            return Ok(());
        }
        if !reconnects.disconnected() {
            return Err("Controller disconnected repeatedly".into());
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[derive(Default)]
    struct Probe {
        resets: Vec<(ResetReason, u64, f64)>,
    }

    impl Strategy for Probe {
        fn on_reset(&mut self, reason: ResetReason, context: &Context) {
            self.resets
                .push((reason, context.tick, context.elapsed_seconds()));
        }

        fn inputs(&mut self, _: &StateSnapshot, context: &Context) -> Vec<UnitInput> {
            vec![UnitInput {
                unit_id: format!("{}-runner", context.team_id),
                forward: if context.elapsed_seconds() < 3.0 {
                    0.0
                } else {
                    1.0
                },
                lateral: 0.0,
                turn: 0.0,
            }]
        }
    }

    fn context(team: &str, hz: u16) -> Context {
        Context {
            team_id: team.into(),
            team_name: team.into(),
            config: Some(
                serde_json::from_value(json!({
                    "seed":1, "tickRateHz":hz, "updateRateHz":10, "field":{"width":100,"height":60},
                    "flagsPerTeam":1, "teams":[], "roster":[]
                }))
                .unwrap(),
            ),
            tick: 0,
        }
    }

    fn snapshot(phase: MatchPhase, tick: u64) -> Event {
        Event {
            tick,
            message: ServerMessage::StateSnapshot(StateSnapshot {
                jailbreak_cooldown_ticks: Default::default(),
                clock: None,
                phase,
                scores: vec![],
                teams: vec![],
                units: vec![],
                flags: vec![],
            }),
        }
    }

    fn game(kind: &str, id: u64, tick: u64) -> Event {
        Event {
            tick,
            message: ServerMessage::GameEvent(
                serde_json::from_value(json!({
                    "eventId":id, "kind":kind, "message":kind
                }))
                .unwrap(),
            ),
        }
    }

    #[test]
    fn opening_repeats_once_per_match_in_either_reset_order() {
        use MatchPhase::*;
        for (team, hz) in [("red", 20), ("blue", 59)] {
            let mut context = context(team, hz);
            let mut lifecycle = Lifecycle::default();
            let mut probe = Probe::default();
            let lobby = snapshot(Lobby, 0);
            lifecycle.observe(&lobby, &mut context, &mut probe);
            lifecycle.observe(&lobby, &mut context, &mut probe);
            assert!(probe.resets.is_empty());
            let start = 3 * u64::from(hz);
            for attempt in 0..3 {
                for (tick, forward) in [(1, 0.0), (start - 1, 0.0), (start, 1.0)] {
                    let frame = snapshot(Running, tick);
                    lifecycle.observe(&frame, &mut context, &mut probe);
                    let ServerMessage::StateSnapshot(state) = frame.message else {
                        unreachable!()
                    };
                    assert_eq!(probe.inputs(&state, &context)[0].forward, forward);
                }
                let reset = game("match_reset", attempt + 1, 0);
                if attempt == 0 {
                    lifecycle.observe(&reset, &mut context, &mut probe);
                }
                lifecycle.observe(&lobby, &mut context, &mut probe);
                if attempt == 1 {
                    lifecycle.observe(&reset, &mut context, &mut probe);
                }
                assert_eq!(
                    probe.resets,
                    vec![(ResetReason::Match, 0, 0.0); attempt as usize + 1]
                );
            }
        }
    }

    #[test]
    fn round_clock_follows_event_ticks_and_reconnects_preserve_match_state() {
        use MatchPhase::*;
        let mut context = context("blue", 20);
        let mut probe = Probe::default();
        let mut lifecycle = Lifecycle::default();
        for event in [
            snapshot(Running, 42),
            snapshot(Paused, 42),
            snapshot(Running, 42),
            game("scored", 1, 50),
            snapshot(Running, 122),
            game("round_reset", 2, 120),
            game("round_reset", 2, 120),
        ] {
            lifecycle.observe(&event, &mut context, &mut probe);
        }
        assert_eq!(probe.resets, [(ResetReason::Round, 120, 6.0)]);
        for event in [
            snapshot(Running, 122),
            snapshot(Paused, 150),
            snapshot(Running, 5),
            snapshot(Lobby, 0),
        ] {
            lifecycle.first_snapshot = true;
            lifecycle.observe(&event, &mut context, &mut probe);
        }
        assert_eq!(
            probe.resets[1..],
            [(ResetReason::Match, 5, 0.25), (ResetReason::Match, 0, 0.0)]
        );
    }

    #[test]
    fn tournament_retries_are_bounded_per_fixture() {
        let mut retries = Reconnects {
            tournament: true,
            attempts: 0,
        };
        for _ in 0..8 {
            assert!(retries.retry_transport());
            assert!(retries.disconnected());
        }
        for _ in 0..5 {
            assert!(retries.retry_transport());
        }
        assert!(!retries.retry_transport());
    }

    #[test]
    fn ordinary_matches_fail_fast_and_limit_reconnects() {
        let mut retries = Reconnects {
            tournament: false,
            attempts: 0,
        };
        assert!(!retries.retry_transport());
        for _ in 0..4 {
            assert!(retries.disconnected());
        }
        assert!(!retries.disconnected());
    }
}
