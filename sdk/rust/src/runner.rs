//! Standard controller runner for a local bot selected in the Program the Flag CLI.
use crate::{
    Client, Error,
    player::LobbySetup,
    protocol::{
        ConfigureTeamPayload, MatchConfig, MatchPhase, ServerMessage, StateSnapshot, UnitInput,
    },
};
use std::{env, error::Error as StdError, time::Duration};

/// Team assigned to the controller.
pub struct Context {
    /// Resolved configuration for this fixture, including mirrored terrain.
    pub config: Option<MatchConfig>,
    /// Assigned team identifier.
    pub team_id: String,
    /// Requested display name.
    pub team_name: String,
}

/// Player-defined lobby setup and movement.
pub trait Strategy {
    /// Configure the team in the lobby.
    fn setup(&mut self, _state: &StateSnapshot, context: &Context) -> ConfigureTeamPayload {
        ConfigureTeamPayload {
            name: Some(context.team_name.clone()),
            units: vec![],
        }
    }

    /// Return inputs for this snapshot.
    fn inputs(&mut self, state: &StateSnapshot, context: &Context) -> Vec<UnitInput>;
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
        config: None,
        team_id: client.team_id().into(),
        team_name: requested_name.clone().unwrap_or_default(),
    };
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
