//! Host a two-team match and play against the built-in CPU.
use program_the_flag_sdk::{player::PlayerClient, protocol::*};
use serde_json::{Value, json};
use std::{
    env,
    error::Error,
    io::{self, IsTerminal, Write},
    time::Duration,
};
use tokio::time::{Instant, sleep_until};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn prompt(label: &str, secret: bool) -> Result<String> {
    print!("{label}");
    io::stdout().flush()?;
    if secret && io::stdin().is_terminal() {
        return Ok(rpassword::read_password()?);
    }
    let mut value = String::new();
    if io::stdin().read_line(&mut value)? == 0 {
        return Err("Input closed".into());
    }
    Ok(value.trim_end_matches(['\n', '\r']).into())
}

fn controls(state: &StateSnapshot, team: &str, home: Vec2) -> Vec<UnitInput> {
    state
        .units
        .iter()
        .filter(|unit| unit.team_id == team && !unit.jailed)
        .map(|unit| {
            let target = if unit.carrying_flag_id.is_some() {
                Some(home)
            } else {
                let distance = |p: Vec2| (p.x - unit.position.x).hypot(p.y - unit.position.y);
                state
                    .flags
                    .iter()
                    .filter(|flag| {
                        flag.team_id != team && !flag.captured && flag.carrier_unit_id.is_none()
                    })
                    .map(|flag| flag.position)
                    .min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
            };
            let (forward, turn) = target.map_or((0., 0.), |p| {
                let angle = (p.y - unit.position.y).atan2(p.x - unit.position.x) - unit.rotation;
                let error = angle.sin().atan2(angle.cos());
                (
                    if error.abs() < 1.9 { 1. } else { 0.2 },
                    (2. * error).clamp(-1., 1.),
                )
            });
            UnitInput {
                unit_id: unit.id.clone(),
                forward,
                lateral: 0.,
                turn,
            }
        })
        .collect()
}
async fn play(
    player: &PlayerClient,
    arena: &Value,
    id: &str,
    team: &TeamConfig,
    duration: Duration,
) -> Result<()> {
    let grant = player.join_match(id, &team.id, "SDK Runners", None).await?;
    let mut host = player.host(arena)?.connect().await?;
    let mut bot = player.controller(&grant)?.connect().await?;
    let mut lobby = program_the_flag_sdk::player::LobbySetup::default();
    let mut started = false;
    let mut running = false;
    let mut setup = |state: &StateSnapshot| ConfigureTeamPayload {
        name: Some("SDK Runners".into()),
        units: state
            .units
            .iter()
            .find(|u| u.team_id == team.id)
            .map(|unit| UnitSetup {
                unit_id: unit.id.clone(),
                name: Some("Scout".into()),
                starting_position: None,
            })
            .into_iter()
            .collect(),
    };
    let mut deadline = Instant::now() + Duration::from_secs(15);
    let mut scores = vec![];
    loop {
        tokio::select! {
            _ = sleep_until(deadline) => {
                if !running { return Err("Timed out waiting for running match".into()); }
                println!("Final score: {}", serde_json::to_string(&scores)?);
                return Ok(());
            }
            event = host.next_event() => {
                let message = event?.ok_or("Host disconnected")?.message;
                if let ServerMessage::Error(error) = message {
                    return Err(format!("{}: {}", error.code, error.message).into());
                }
            }
            event = bot.next_event() => {
                let event = event?.ok_or("Controller disconnected")?;
                lobby.apply(&mut bot, &event, &mut setup).await?;
                match event.message {
                    ServerMessage::MatchConfig(config) if !started && config.team_setup.get(&team.id).is_some_and(|setup| setup.ready == Some(true)) => {
                        started = true;
                        host.start_match().await?;
                    }
                    ServerMessage::StateSnapshot(state) if state.phase == MatchPhase::Running => {
                        if !running {
                            println!("Watch: {}", player.watch_link(id).await?);
                            running = true;
                            deadline = Instant::now() + duration;
                        }
                        bot.send_inputs(controls(&state, &team.id, team.territory.center())).await?;
                        scores = state.scores;
                    }
                    ServerMessage::Error(error) => return Err(format!("{}: {}", error.code, error.message).into()),
                    _ => {}
                }
            }
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let player = PlayerClient::new(
        &env::var("PTF_SERVER_URL").unwrap_or_else(|_| "https://programtheflag.dev".into()),
    )?;
    let seconds: u32 = env::var("PTF_DEMO_SECONDS")
        .unwrap_or_else(|_| "120".into())
        .parse()?;
    if seconds == 0 {
        return Err("PTF_DEMO_SECONDS must be positive".into());
    }
    if player.account().await?["enabled"] == true {
        let signup = prompt("Sign in [Enter] or create an account [signup]: ", false)? == "signup";
        let email = prompt("Email: ", false)?;
        let password = prompt("Password: ", true)?;
        if signup {
            player
                .signup(&email, &password, &prompt("Beta key: ", true)?)
                .await?;
        } else {
            player.login(&email, &password).await?;
        }
    }
    let mut config: MatchConfig = serde_json::from_value(player.match_defaults().await?)?;
    config.teams[0].controller_type = ControllerType::External;
    config.teams[1].controller_type = ControllerType::Cpu;
    // Register termination handlers before creation so a signal during the request
    // still lets us receive the new arena ID and release exactly that arena.
    #[cfg(unix)]
    let interrupted = {
        use tokio::signal::unix::{SignalKind, signal};
        let mut interrupt = signal(SignalKind::interrupt())?;
        let mut terminate = signal(SignalKind::terminate())?;
        async move {
            tokio::select! { _ = interrupt.recv() => {}, _ = terminate.recv() => {} }
        }
    };
    #[cfg(not(unix))]
    let interrupted = tokio::signal::ctrl_c();
    let arena = player
        .create_match(
            &json!({"access":{"visibility":"public"},"config":config,"playerJoining":true}),
        )
        .await?;
    let id = arena["matchId"].as_str().ok_or("Missing match ID")?;
    let result = tokio::select! {
        result = play(&player, &arena, id, &config.teams[0], Duration::from_secs(seconds.into())) => result,
        _ = interrupted => Ok(()),
    };
    player.end_match(id).await?;
    result
}
