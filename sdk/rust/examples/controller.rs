use program_the_flag_sdk::{
    Client,
    protocol::{MatchPhase, ServerMessage, UnitInput},
};
use std::{env, error::Error};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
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
    let mut input_interval = 1;
    let mut last_input_tick = None;
    while let Some(event) = session.next_event().await? {
        match event.message {
            ServerMessage::MatchConfig(config) => {
                input_interval = u64::from(config.tick_rate_hz.div_ceil(config.max_input_rate_hz));
            }
            ServerMessage::StateSnapshot(state) if state.phase == MatchPhase::Lobby => {
                last_input_tick = None;
                if !ready_sent {
                    session.set_team_ready(true).await?;
                    ready_sent = true;
                }
            }
            ServerMessage::StateSnapshot(state) => {
                ready_sent = false;
                if state.phase != MatchPhase::Running
                    || last_input_tick.is_some_and(|last| {
                        event.tick >= last && event.tick - last < input_interval
                    })
                {
                    continue;
                }
                let inputs = state
                    .units
                    .into_iter()
                    .filter(|unit| unit.team_id == client.team_id() && !unit.jailed)
                    .map(|unit| UnitInput {
                        unit_id: unit.id,
                        forward: 1.0,
                        lateral: 0.0,
                        turn: 0.0,
                    })
                    .collect();
                session.send_inputs(inputs).await?;
                last_input_tick = Some(event.tick);
            }
            ServerMessage::Error(error) => eprintln!("{}: {}", error.code, error.message),
            _ => {}
        }
    }
    Ok(())
}
