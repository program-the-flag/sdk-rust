//! SDK entry points for hosted Practice and ordinary matches.
use crate::{
    Result,
    app::resolve_lobby,
    bot::{Bot, Connection, Journal},
    enter, env_required, err,
};
use program_the_flag_sdk::{
    player::{PlayerClient, PlayerError},
    protocol::{ControllerType, MatchConfig, ServerMessage},
};
use serde_json::{Value, json};
use std::{env, time::Duration};
use zeroize::Zeroizing;

#[derive(clap::Subcommand)]
pub enum Match {
    /// Host a public match against the CPU.
    Host {
        /// Play against CPU - Advanced.
        #[arg(long)]
        advanced: bool,
        #[arg(long)]
        guest_link: bool,
    },
    /// Join a lobby by its short ID, full ID, or Games link.
    Join {
        id: String,
        /// Revoke this account's previous team key and disconnect its bot.
        #[arg(long)]
        replace: bool,
        #[arg(long)]
        guest_link: bool,
    },
}

pub enum Mode {
    Practice {
        preset: Option<&'static str>,
        advanced: bool,
    },
    Match(Match),
}

fn field<'a>(object: &'a Value, key: &str) -> Result<&'a str> {
    object[key]
        .as_str()
        .ok_or_else(|| err(format!("Missing {key}")))
}

fn controller(api: &PlayerClient, grant: &Value) -> Result<Connection> {
    Ok(Connection {
        url: api.websocket_url(field(grant, "controllerWebsocketPath")?)?,
        team_id: field(grant, "teamId")?.into(),
        team_name: grant["name"].as_str().unwrap_or_default().into(),
        credential: Zeroizing::new(field(grant, "credential")?.into()),
        role: "controller",
    })
}

// A browser-issued command carries a complete reservation. Never send its key
// to a different origin or fall through to a fresh claim on a mismatched ID.
fn browser_team(id: &str) -> Result<Option<Connection>> {
    let Ok(watch) = env::var("PTF_WATCH_URL") else {
        return Ok(None);
    };
    let api = PlayerClient::new(&env_required("PTF_SERVER_URL")?)?;
    let path = format!("/ws/v2/matches/{id}/controller");
    let watch = url::Url::parse(&watch)?;
    if id.len() != 32
        || !id.bytes().all(|b| b.is_ascii_hexdigit())
        || api.websocket_url(&path)? != env_required("PTF_URL")?
        || watch.origin().ascii_serialization() != api.origin()
        || !watch
            .path()
            .strip_prefix("/watch/")
            .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(err(
            "Browser reservation does not match this lobby. Copy a fresh command from Games.",
        ));
    }
    let connection = Connection {
        url: api.websocket_url(&path)?,
        team_id: env_required("PTF_TEAM_ID")?,
        team_name: env::var("PTF_TEAM_NAME").unwrap_or_default(),
        credential: Zeroizing::new(env_required("PTF_CREDENTIAL")?),
        role: "controller",
    };
    println!("Watch your match: {}{}", api.origin(), watch.path());
    Ok(Some(connection))
}

async fn join(
    api: &PlayerClient,
    input: &str,
    replace: bool,
    guest: bool,
    team_name: &str,
) -> Result<Connection> {
    let games = api.list_games().await?;
    let id = resolve_lobby(&games, &api.origin(), input)?;
    let game = games
        .as_array()
        .and_then(|list| list.iter().find(|g| g["gameId"] == id))
        .ok_or("Missing lobby")?;
    let slots = &game["playerJoining"];
    let own = &slots["ownTeam"];
    let watch = game["watchPath"]
        .as_str()
        .or(game["joinPath"].as_str())
        .ok_or("Missing watch link")?;
    let grant = if own.is_object() {
        let path = format!("/ws/v2/matches/{id}/controller");
        if replace {
            api.resume_team(&id, field(own, "claimId")?).await?
        } else if env::var("PTF_URL").ok().as_deref() == Some(&api.websocket_url(&path)?)
            && env::var("PTF_TEAM_ID").ok().as_deref() == own["teamId"].as_str()
        {
            json!({
                "controllerWebsocketPath": path,
                "credential": env_required("PTF_CREDENTIAL")?,
                "teamId": own["teamId"],
                "name": own["name"],
            })
        } else {
            return Err(err(
                "Team already reserved. Copy the command from Games or use --replace to revoke its key and disconnect its bot.",
            ));
        }
    } else {
        if slots["phase"] != "lobby" || !slots["openTeams"][0].is_object() {
            return Err(err(
                "Lobby full or already started. Choose an open lobby in Games.",
            ));
        }
        api.join_match(
            &id,
            Some(team_name),
            env::var("PTF_MATCH_PASSWORD").ok().as_deref(),
        )
        .await?
    };
    println!("Watch your match: {}{}", api.origin(), watch);
    if guest {
        println!("Single-use guest link: {}", api.watch_link(&id).await?);
    }
    controller(api, &grant)
}

pub(super) async fn run_bot(
    bot: &Bot,
    journal: &Journal,
    connection: Connection,
    seconds: u64,
) -> Result<()> {
    let mut child = bot.start(&connection, journal)?;
    let timer = async {
        if seconds == 0 {
            std::future::pending::<()>().await;
        }
        // Start timing at the first running snapshot, excluding lobby wait.
        while journal.score().is_none() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tokio::time::sleep(Duration::from_secs(seconds)).await;
    };
    tokio::select! {
        result = child.wait() => {
            let status = result?;
            if !status.success() {
                return Err(err(format!("Bot exited with {status}")));
            }
        }
        _ = timer => {
            println!("Final score: {}", journal.score().unwrap_or_default());
            child.stop().await;
        }
    }
    Ok(())
}

async fn host(
    api: &PlayerClient,
    arena: &Value,
    bot: &Bot,
    journal: &Journal,
    seconds: u64,
    guest: bool,
) -> Result<()> {
    let connection = controller(api, &arena["playerTeam"])?;
    let team = connection.team_id.clone();
    let mut host = api.host(arena)?.connect().await?;
    println!(
        "Watch your match: {}{}",
        api.origin(),
        field(arena, "watchPath")?
    );
    if guest {
        println!(
            "Single-use guest link: {}",
            api.watch_link(field(arena, "matchId")?).await?
        );
    }
    let manage = async {
        let mut started = false;
        while let Some(event) = host.next_event().await? {
            match event.message {
                ServerMessage::MatchConfig(cfg)
                    if !started
                        && cfg
                            .team_setup
                            .get(&team)
                            .is_some_and(|s| s.ready == Some(true)) =>
                {
                    host.start_match().await?;
                    started = true;
                }
                ServerMessage::Error(e) => return Err(err(format!("{}: {}", e.code, e.message))),
                _ => {}
            }
        }
        Err(err("Host disconnected"))
    };
    tokio::select! {
        result = manage => result,
        result = run_bot(bot, journal, connection, seconds) => result,
    }
}

// A transport disconnect alone is not proof of termination. Check the
// owner endpoint during the runner's reconnect delay, before a stale handshake.
pub(super) async fn practice_gone(api: &PlayerClient, id: &str) -> bool {
    matches!(api.practice_summary(id).await,
        Err(PlayerError::Api { status: 404, code, .. }) if code == "arena_not_found")
}

async fn external_end(api: &PlayerClient, id: &str, journal: &Journal) {
    let mut checked = false;
    loop {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let disconnected = journal.status().as_deref() == Some("disconnected");
        if disconnected && !checked && practice_gone(api, id).await {
            return;
        }
        checked = disconnected;
    }
}

pub async fn run(
    mode: Mode,
    bot: &Bot,
    journal: &Journal,
    interrupt: impl Future<Output = ()>,
) -> Result<()> {
    let seconds = env::var("PTF_MATCH_SECONDS")
        .unwrap_or_else(|_| "0".into())
        .parse::<u64>()
        .map_err(|_| err("PTF_MATCH_SECONDS must be a nonnegative integer"))?;
    tokio::pin!(interrupt);
    if let Mode::Match(Match::Join {
        id,
        replace: false,
        guest_link: false,
    }) = &mode
        && let Some(connection) = browser_team(id)?
    {
        return tokio::select! {
            biased;
            _ = &mut interrupt => Ok(()),
            result = run_bot(bot, journal, connection, seconds) => result,
        };
    }
    let (mut api, _, team_name) = tokio::select! {
        _ = &mut interrupt => return Ok(()),
        result = enter::account() => result?,
    };
    let team_name = env::var("PTF_TEAM_NAME")
        .ok()
        .filter(|n| !n.trim().is_empty())
        .unwrap_or(team_name);
    api.on_capacity_retry(|wait| {
        eprintln!("Server is at capacity. Retrying in {}s.", wait.as_secs())
    });
    // Finish creation before handling interrupts so we can release the exact arena we own.
    match mode {
        Mode::Match(Match::Join {
            id,
            replace,
            guest_link,
        }) => {
            let connection = join(&api, &id, replace, guest_link, &team_name).await?;
            tokio::select! {
                biased;
                _ = &mut interrupt => Ok(()),
                result = run_bot(bot, journal, connection, seconds) => result,
            }
        }
        Mode::Match(Match::Host {
            guest_link,
            advanced,
        }) => {
            let mut cfg: MatchConfig = serde_json::from_value(api.match_defaults().await?)?;
            let [player, cpu] = cfg.teams.as_mut_slice() else {
                return Err(err("Expected two default teams"));
            };
            player.controller_type = ControllerType::External;
            cpu.controller_type = if advanced {
                ControllerType::CpuAdvanced
            } else {
                ControllerType::Cpu
            };
            let arena = api
                .create_match(&json!({
                    "config": cfg,
                    "access": { "visibility": "public" },
                    "claimTeam": { "name": team_name },
                }))
                .await?;
            let id = field(&arena, "matchId")?;
            let result = tokio::select! {
                biased;
                _ = &mut interrupt => Ok(()),
                result = host(&api, &arena, bot, journal, seconds, guest_link) => result,
            };
            api.end_match(id).await?;
            result
        }
        Mode::Practice { preset, advanced } => {
            let mut settings = preset.map_or_else(
                || json!({"mapId":"grass_field"}),
                |id| json!({"presetId":id}),
            );
            if advanced {
                settings["opponent"] = json!(ControllerType::CpuAdvanced);
            }
            let arena = api.create_practice(&settings).await?;
            let id = field(&arena, "arenaId")?;
            let play = async {
                let watch = field(&arena, "watchPath")?;
                let label = if preset.is_some() {
                    "Watch"
                } else {
                    "Watch practice:"
                };
                println!("{label} {}{watch}", api.origin());
                let connection = Connection {
                    url: api.websocket_url(field(&arena, "controllerWebsocketPath")?)?,
                    team_id: "player".into(),
                    role: "practice",
                    team_name,
                    credential: Zeroizing::new(field(&arena, "controllerCredential")?.into()),
                };
                run_bot(bot, journal, connection, seconds).await
            };
            let result = tokio::select! {
                biased;
                _ = &mut interrupt => Ok(()),
                _ = external_end(&api, id, journal) => {
                    println!("Practice ended");
                    return Ok(());
                }
                result = play => result,
            };
            match api.end_practice(id).await {
                Err(PlayerError::Api {
                    status: 404, code, ..
                }) if code == "arena_not_found" => {
                    println!("Practice ended");
                    Ok(())
                }
                cleanup => {
                    result?;
                    cleanup?;
                    Ok(())
                }
            }
        }
    }
}
