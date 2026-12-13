//! Drive one runner in hosted Practice.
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

fn controls(state: &StateSnapshot, team: &str) -> Vec<UnitInput> {
    let Some(unit) = state.units.iter().find(|unit| unit.team_id == team) else {
        return vec![];
    };
    if unit.jailed {
        return vec![];
    }
    // Set turn to 0.0 to drive straight on the next run.
    vec![UnitInput {
        unit_id: unit.id.clone(),
        forward: 0.5,
        lateral: 0.0,
        turn: 0.75,
    }]
}

async fn play(player: &PlayerClient, arena: &Value, duration: u64) -> Result<()> {
    let team = "player";
    let mut bot = player.practice_controller(arena, None)?.connect().await?;
    let watch = arena["watchPath"].as_str().ok_or("Missing watch path")?;
    println!("Watch practice: {}{}", player.origin(), watch);
    let mut interval = Duration::from_millis(100);
    let mut next_input = Instant::now();
    let mut lobby = program_the_flag_sdk::player::LobbySetup::default();
    let mut running = false;
    let mut setup = |state: &StateSnapshot| ConfigureTeamPayload {
        name: None,
        units: state
            .units
            .iter()
            .find(|u| u.team_id == team)
            .map(|unit| UnitSetup {
                unit_id: unit.id.clone(),
                name: Some("Scout".into()),
                starting_position: None,
                starting_rotation: None,
            })
            .into_iter()
            .collect(),
    };
    let mut deadline = None;
    let mut scores = vec![];
    loop {
        tokio::select! {
            _ = async { if let Some(at) = deadline { sleep_until(at).await; } else { std::future::pending::<()>().await; } } => {
                println!("Final score: {}", serde_json::to_string(&scores)?);
                return Ok(());
            }
            event = bot.next_event() => {
                let event = event?.ok_or("Controller disconnected")?;
                lobby.apply(&mut bot, &event, &mut setup).await?;
                match event.message {
                    ServerMessage::MatchConfig(config) => {
                        interval = Duration::from_secs_f64(1.0/f64::from(config.max_input_rate_hz.clamp(1,20)));
                    }
                    // A reset can return the arena to the lobby with an input still in flight.
                    ServerMessage::Error(error) if error.recoverable && error.code == "invalid_phase" => {}
                    ServerMessage::Error(error) if error.recoverable && error.code == "rate_limited" => {
                        next_input = Instant::now() + interval * 2;
                    }
                    ServerMessage::StateSnapshot(state) if state.phase == MatchPhase::Running => {
                        if !running {
                            running = true;
                            deadline = (duration > 0).then(|| Instant::now() + Duration::from_secs(duration));
                        }
                        let now = Instant::now();
                        if now >= next_input {
                            next_input = now + interval;
                            bot.send_inputs(controls(&state, team)).await?;
                        }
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
    let origin = reqwest::Url::parse(
        &env::var("PTF_SERVER_URL").unwrap_or_else(|_| "https://programtheflag.dev".into()),
    )?;
    let mut player = PlayerClient::new(origin.as_str())?;
    player.on_capacity_retry(|wait| {
        eprintln!("Server is at capacity. Retrying in {}s.", wait.as_secs());
    });
    let seconds: u64 = env::var("PTF_MATCH_SECONDS")
        .unwrap_or_else(|_| "0".into())
        .parse()?;
    if env::args().len() > 1 {
        return Err("Usage: practice-example".into());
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
        .create_practice(&json!({"mapId":"grass_field"}))
        .await?;
    let id = arena["arenaId"].as_str().ok_or("Missing arena ID")?;
    let result = tokio::select! {
        result = play(&player,&arena,seconds) => result,
        _ = interrupted => Ok(()),
    };
    player.end_practice(id).await?;
    result
}
