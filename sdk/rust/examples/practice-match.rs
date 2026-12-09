//! Drive one runner in hosted Practice. Use host or join to play a multiplayer match.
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
fn browser_reservation(origin: &reqwest::Url, id: &str) -> Option<Value> {
    let path = format!("/ws/v2/matches/{id}/controller");
    let mut ws = origin.join(&path).ok()?;
    ws.set_scheme(if origin.scheme() == "https" {
        "wss"
    } else {
        "ws"
    })
    .ok()?;
    let watch = reqwest::Url::parse(&env::var("PTF_WATCH_URL").ok()?).ok()?;
    let watch_id = watch.path().strip_prefix("/watch/")?;
    if env::var("PTF_URL").ok()? != ws.as_str()
        || watch.origin() != origin.origin()
        || watch_id.len() != 64
        || !watch_id.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    Some(
        json!({"controllerWebsocketPath":path, "teamId":env::var("PTF_TEAM_ID").ok()?, "credential":env::var("PTF_CREDENTIAL").ok()?,
        "watchPath":watch.path(), "gameId":id, "name":env::var("PTF_TEAM_NAME").unwrap_or_else(|_|"SDK Runners".into())}),
    )
}

async fn reserve(
    player: &PlayerClient,
    origin: &reqwest::Url,
    id: &str,
    replace: bool,
) -> Result<(Value, Value)> {
    if !matches!(id.len(), 8 | 32) || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Use the eight-character lobby ID from Games or the full ID.".into());
    }
    let games = player.list_games().await?;
    let mut matches = games
        .as_array()
        .ok_or("Invalid game list")?
        .iter()
        .filter(|g| {
            g["gameType"] == "match"
                && g["gameId"]
                    .as_str()
                    .is_some_and(|s| s.starts_with(&id.to_ascii_lowercase()))
        });
    let game = matches.next().ok_or("Lobby not found. Check Games.")?;
    if matches.next().is_some() {
        return Err("Ambiguous lobby ID. Use the full ID.".into());
    }
    let id = game["gameId"].as_str().ok_or("Missing game ID")?;
    let slots = &game["playerJoining"];
    let own = &slots["ownTeam"];
    let grant = if own.is_object() {
        let path = format!("/ws/v2/matches/{id}/controller");
        let url = env::var("PTF_URL")
            .ok()
            .and_then(|v| reqwest::Url::parse(&v).ok());
        let team = own["teamId"].as_str();
        let mut expected = origin.join(&path)?;
        expected
            .set_scheme(if origin.scheme() == "https" {
                "wss"
            } else {
                "ws"
            })
            .map_err(|_| "Invalid WebSocket scheme")?;
        if !replace
            && let Ok(key) = env::var("PTF_CREDENTIAL")
            && url.as_ref() == Some(&expected)
            && env::var("PTF_TEAM_ID").ok().as_deref() == team
        {
            json!({"controllerWebsocketPath":path,"credential":key,"teamId":team})
        } else if replace {
            player
                .resume_team(id, own["claimId"].as_str().ok_or("Missing reservation ID")?)
                .await?
        } else {
            return Err("You already reserved this team. Copy the launch command from Games, or pass --replace to revoke its key and disconnect its bot.".into());
        }
    } else {
        let team = slots["openTeams"][0]["teamId"]
            .as_str()
            .filter(|_| slots["phase"] == "lobby")
            .ok_or("Lobby full or already started. Choose an open lobby in Games.")?;
        player
            .join_match(
                id,
                team,
                "SDK Runners",
                env::var("PTF_MATCH_PASSWORD").ok().as_deref(),
            )
            .await?
    };
    Ok((game.clone(), grant))
}

async fn play(
    player: &PlayerClient,
    origin: &reqwest::Url,
    arena: &Value,
    mode: &str,
    grant: Option<&Value>,
    duration: u64,
    guest: bool,
) -> Result<()> {
    let team = if mode == "practice" {
        "player"
    } else {
        grant
            .and_then(|g| g["teamId"].as_str())
            .ok_or("Missing team ID")?
    };
    let mut host = if mode == "host" {
        Some(player.host(arena)?.connect().await?)
    } else {
        None
    };
    let mut bot = match grant {
        Some(grant) => player.controller(grant)?,
        None => player.practice_controller(arena, None)?,
    }
    .connect()
    .await?;
    let watch = arena["watchPath"]
        .as_str()
        .or(arena["joinPath"].as_str())
        .ok_or("Missing watch path")?;
    println!(
        "{}: {}",
        if mode == "practice" {
            "Watch practice"
        } else {
            "Watch your match"
        },
        origin.join(watch)?
    );
    if guest && mode != "practice" {
        let id = arena["matchId"]
            .as_str()
            .or(arena["gameId"].as_str())
            .ok_or("Missing match ID")?;
        println!("Single-use guest link: {}", player.watch_link(id).await?);
    }
    let mut interval = Duration::from_millis(100);
    let mut next_input = Instant::now();
    let mut lobby = program_the_flag_sdk::player::LobbySetup::default();
    let mut started = false;
    let mut running = false;
    let mut setup = |state: &StateSnapshot| ConfigureTeamPayload {
        name: Some(
            grant
                .and_then(|g| g["name"].as_str())
                .unwrap_or("SDK Runners")
                .into(),
        ),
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
            event = async { match &mut host {Some(h) => h.next_event().await, None => std::future::pending().await} } => {
                let message = event?.ok_or("Host disconnected")?.message;
                if let ServerMessage::Error(error) = message {
                    return Err(format!("{}: {}", error.code, error.message).into());
                }
            }
            event = bot.next_event() => {
                let event = event?.ok_or("Controller disconnected")?;
                lobby.apply(&mut bot, &event, &mut setup).await?;
                match event.message {
                    ServerMessage::MatchConfig(config) => {
                        interval = Duration::from_secs_f64(1.0/f64::from(config.max_input_rate_hz.clamp(1,20)));
                        if let Some(host) = host.as_mut() && !started && config.team_setup.get(team).is_some_and(|s|s.ready == Some(true)) {
                            started = true;
                            host.start_match().await?;
                        }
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
    let args: Vec<_> = env::args().skip(1).collect();
    let mode = args
        .iter()
        .find(|v| !v.starts_with("--"))
        .map_or("practice", String::as_str);
    let guest = args.iter().any(|v| v == "--guest-link");
    let lobby_id = args
        .iter()
        .skip_while(|v| v.as_str() != "join")
        .nth(1)
        .map_or("", String::as_str);
    let saved = (mode == "join" && !guest && !args.iter().any(|arg| arg == "--replace"))
        .then(|| browser_reservation(&origin, lobby_id))
        .flatten();
    if saved.is_none() && player.account().await?["enabled"] == true {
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
    if mode == "join" {
        let (game, grant) = match saved {
            Some(grant) => (grant.clone(), grant),
            None => {
                reserve(
                    &player,
                    &origin,
                    lobby_id,
                    args.iter().any(|v| v == "--replace"),
                )
                .await?
            }
        };
        return tokio::select! {
            result=play(&player,&origin,&game,mode,Some(&grant),seconds,guest) => result,
            _=interrupted => Ok(()),
        };
    }
    let arena = match mode {
        "host" => {
            let mut cfg: MatchConfig = serde_json::from_value(player.match_defaults().await?)?;
            cfg.teams[0].controller_type = ControllerType::External;
            cfg.teams[1].controller_type = ControllerType::Cpu;
            player
                .create_match(&json!({
                    "config": cfg,
                    "access": { "visibility": "public" },
                    "claimTeam": { "teamId": cfg.teams[0].id, "name": "SDK Runners" }
                }))
                .await?
        }
        "practice" => {
            player
                .create_practice(&json!({"mapId":"grass_field"}))
                .await?
        }
        _ => return Err("Choose host, practice or join LOBBY_ID".into()),
    };
    let id = arena["matchId"]
        .as_str()
        .or(arena["arenaId"].as_str())
        .ok_or("Missing arena ID")?;
    let result = tokio::select! {
        result = play(&player,&origin,&arena,mode,arena.get("playerTeam"),seconds,guest) => result,
        _ = interrupted => Ok(()),
    };
    if mode == "host" {
        player.end_match(id).await?;
    } else {
        player.end_practice(id).await?;
    }
    result
}
