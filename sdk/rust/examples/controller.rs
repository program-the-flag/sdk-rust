use program_the_flag_sdk::{
    Client,
    protocol::{MatchPhase, ServerMessage, UnitInput},
};
use std::{env, error::Error};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    if env::args().skip(1).any(|arg| arg == "--local-practice")
        || env::var("PTF_ROLE").as_deref() == Ok("local")
    {
        let origin =
            env::var("PTF_LOCAL_ORIGIN").unwrap_or_else(|_| "https://programtheflag.dev".into());
        let invite = env::var("PTF_LOCAL_INVITE")
            .map_err(|_| "Open Local Practice and run the command shown for your team")?;
        let listener =
            program_the_flag_sdk::local_practice::Listener::invited(&origin, &invite).await?;
        let client = Client::controller("", env::var("PTF_TEAM_ID")?, "");
        println!("Listening for browser");
        let mut session = listener.accept(&client).await?;
        return play(&client, &mut session).await;
    }
    let url = env::var("PTF_URL")?;
    let credential = env::var("PTF_CREDENTIAL")?;
    let tournament = url.contains("/ws/v2/tournaments/");
    let client = if env::var("PTF_ROLE").as_deref() == Ok("practice") {
        Client::practice(url, credential)
    } else {
        Client::controller(
            url,
            env::var("PTF_TEAM_ID").unwrap_or_else(|_| "red".into()),
            credential,
        )
    };
    loop {
        match client.connect().await {
            Ok(mut session) => {
                if let Err(error) = play(&client, &mut session).await {
                    if !tournament {
                        return Err(error);
                    }
                    eprintln!("{error}");
                }
            }
            Err(program_the_flag_sdk::Error::Handshake(409 | 503)) if tournament => {}
            Err(program_the_flag_sdk::Error::Handshake(410)) if tournament => return Ok(()),
            Err(error) => return Err(error.into()),
        }
        if !tournament {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
}

async fn play(
    client: &Client,
    session: &mut program_the_flag_sdk::Session,
) -> Result<(), Box<dyn Error>> {
    let mut ready_sent = false;
    let mut interval = std::time::Duration::from_millis(100);
    let mut next_input = tokio::time::Instant::now();
    let mut acknowledged = false;
    while let Some(event) = session.next_event().await? {
        match event.message {
            ServerMessage::MatchConfig(config) => {
                interval = std::time::Duration::from_secs_f64(
                    1.0 / f64::from(config.max_input_rate_hz.clamp(1, 20)),
                );
            }
            ServerMessage::StateSnapshot(state) if state.phase == MatchPhase::Lobby => {
                if !ready_sent {
                    session.set_team_ready(true).await?;
                    ready_sent = true;
                }
            }
            ServerMessage::StateSnapshot(state) => {
                ready_sent = false;
                let now = tokio::time::Instant::now();
                if state.phase != MatchPhase::Running || now < next_input {
                    continue;
                }
                next_input = now + interval;
                let inputs = state
                    .units
                    .into_iter()
                    .find(|unit| unit.team_id == client.team_id())
                    .filter(|unit| !unit.jailed)
                    .into_iter()
                    .map(|unit| UnitInput {
                        unit_id: unit.id,
                        forward: 0.5,
                        lateral: 0.0,
                        turn: 0.75,
                    })
                    .collect();
                session.send_inputs(inputs).await?;
            }
            ServerMessage::Ack(ack) if !acknowledged && ack.applied_tick.is_some() => {
                acknowledged = true;
                println!("Input acknowledged at tick {}", ack.applied_tick.unwrap());
            }
            ServerMessage::Error(error) => eprintln!("{}: {}", error.code, error.message),
            _ => {}
        }
    }
    Ok(())
}
