//! Run two copies with separate accounts. See PLAYER_GUIDE.md.
use program_the_flag_sdk::{
    Event, Session,
    player::{LobbySetup, PlayerClient},
    protocol::{ConfigureTeamPayload, MatchPhase, ServerMessage, UnitInput},
};
use serde_json::{Value, json};
use std::{
    env::var,
    time::{Duration, Instant},
};
use tokio::time::sleep;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const POLL: Duration = Duration::from_millis(500);

fn setup() -> ConfigureTeamPayload {
    ConfigureTeamPayload {
        name: None,
        units: vec![],
    }
}

// Refresh the rate on every fixture. Never spend idle time on a burst.
struct Driver {
    period: Option<Duration>,
    next: Instant,
}
impl Driver {
    fn new() -> Self {
        Self {
            period: None,
            next: Instant::now(),
        }
    }
    async fn play(
        &mut self,
        session: &mut Session,
        event: Event,
    ) -> std::result::Result<(), program_the_flag_sdk::Error> {
        match event.message {
            ServerMessage::MatchConfig(cfg) => {
                self.period = Some(Duration::from_secs_f64(
                    1.0 / f64::from(cfg.max_input_rate_hz),
                ));
                self.next = Instant::now();
            }
            ServerMessage::StateSnapshot(state) if state.phase == MatchPhase::Running => {
                let Some(period) = self.period else {
                    return Ok(());
                };
                let now = Instant::now();
                if now < self.next {
                    return Ok(());
                }
                self.next = now + period;
                let inputs = state
                    .units
                    .into_iter()
                    .filter(|u| u.team_id == session.team_id() && !u.jailed)
                    .map(|u| UnitInput {
                        unit_id: u.id,
                        forward: 1.,
                        lateral: 0.,
                        turn: 0.,
                    })
                    .collect();
                session.send_inputs(inputs).await?;
            }
            _ => {}
        }
        Ok(())
    }
}

async fn join(api: &PlayerClient, id: &str, name: &str, password: &str) -> Result<()> {
    let grant = api.join_match(id, Some(name), Some(password)).await?;
    let mut bot = api.controller(&grant)?.connect().await?;
    let mut lobby = LobbySetup::default();
    let mut driver = Driver::new();
    while let Some(event) = bot.next_event().await? {
        // LobbySetup waits for the configuration acknowledgement before readiness.
        lobby.apply(&mut bot, &event, &mut |_| setup()).await?;
        driver.play(&mut bot, event).await?;
    }
    Ok(())
}

async fn host(api: &PlayerClient, password: &str) -> Result<()> {
    let mut config = api.match_defaults().await?;
    for team in config["teams"].as_array_mut().ok_or("Missing teams")? {
        team["controllerType"] = json!("external");
    }
    let arena = api
        .create_match(
            &json!({"config":config,"access":{"visibility":"private","password":password}}),
        )
        .await?;
    let id = arena["matchId"].as_str().ok_or("Missing match ID")?;
    println!("Match {id}");
    let manage = async {
        let mut host = api.host(&arena)?.connect().await?;
        while let Some(event) = host.next_event().await? {
            if let ServerMessage::MatchConfig(cfg) = event.message
                && cfg.teams.iter().all(|team| {
                    cfg.team_setup
                        .get(&team.id)
                        .is_some_and(|s| s.ready == Some(true))
                })
            {
                host.start_match().await?;
                sleep(Duration::from_secs(10)).await;
                break;
            }
        }
        Ok(())
    };
    // Drive both sockets until the ten-second match ends or a connection fails.
    let result = tokio::select! {
        result = manage => result,
        result = join(api, id, "Home", password) => result,
    };
    api.end_match(id).await?;
    result
}

async fn enter(api: &PlayerClient, id: &str, name: &str, password: &str) -> Result<()> {
    let access = api.unlock_tournament(id, password).await?;
    api.enter_event_with_grant(
        id,
        name,
        Some(access["grant"].as_str().ok_or("Missing grant")?),
    )
    .await?;
    let mut driver = Driver::new();
    api.run_tournament(
        id,
        false,
        |_, _| setup(),
        async |bot, event, _| driver.play(bot, event).await,
        |state| println!("{}", state["status"]),
    )
    .await?;
    Ok(())
}

async fn draw(api: &PlayerClient, id: &str) -> Result<()> {
    // Two entrants draw just one final. Count registered teams, then ready teams.
    while api.tournament(id, None).await?["tournament"]["config"]["teams"]
        .as_array()
        .ok_or("Missing teams")?
        .len()
        < 2
    {
        sleep(POLL).await;
    }
    let wave = &api.lock_registration(id).await?["activeWave"];
    let stage = wave["stage"].as_u64().ok_or("Missing stage")? as usize;
    let index = wave["fixtures"][0].as_u64().ok_or("Missing fixture")? as usize;
    api.prepare_wave(id, stage, index).await?;
    loop {
        let detail = api.tournament(id, None).await?;
        match detail["liveFixtures"][0]["readyTeams"].as_u64() {
            Some(2) => break,
            Some(_) => sleep(POLL).await,
            None => {
                api.delete_tournament(id).await?;
                return Err(
                    "The server did not report fixture readiness. Example cup closed.".into(),
                );
            }
        }
    }
    api.start_wave(id, stage, index).await?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let api = PlayerClient::new(&var("PTF_SERVER_URL")?)?;
    api.login(&var("PTF_EMAIL")?, &var("PTF_PASSWORD")?).await?;
    let password = var("PTF_GAME_PASSWORD")?;
    match std::env::args().nth(1).as_deref() {
        Some("host") => host(&api, &password).await?,
        Some("join") => join(&api, &var("PTF_GAME_ID")?, "Away", &password).await?,
        Some("enter") => enter(&api, &var("PTF_GAME_ID")?, "Away", &password).await?,
        Some("organize") => {
            let stages: Vec<Value> = ["Groups", "Quarter-finals", "Semi-finals", "Final"]
                .iter()
                .map(|name| json!({"name":name}))
                .collect();
            let cup = api
                .create_tournament(&json!({
                    "access":{"visibility":"private","password":password},
                    "event":{"title":"Two-team cup","stages":stages}
                }))
                .await?;
            let id = cup["id"].as_str().ok_or("Missing cup ID")?;
            println!("Cup {id}");
            tokio::try_join!(draw(&api, id), enter(&api, id, "Home", &password))?;
        }
        _ => return Err("Choose host, join, organize or enter".into()),
    }
    Ok(())
}
