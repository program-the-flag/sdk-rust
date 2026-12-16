//! Invoked by scripts/sdk-player-smoke.mjs against a disposable beta service.
use program_the_flag_sdk::{player::PlayerClient, protocol::*};
use serde_json::json;
use std::{env, error::Error, time::Duration};

async fn wait_for_phase(
    session: &mut program_the_flag_sdk::Session,
    phase: MatchPhase,
) -> Result<(), Box<dyn Error>> {
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(event) = session.next_event().await? {
            if matches!(event.message, ServerMessage::StateSnapshot(ref state) if state.phase == phase) {
                return Ok(());
            }
        }
        Err(program_the_flag_sdk::Error::Closed)
    }).await??;
    Ok(())
}

async fn private_match(api: &PlayerClient) -> Result<(), Box<dyn Error>> {
    let password = env::var("PTF_TEST_PASSWORD")?;
    let other = PlayerClient::new(&env::var("PTF_SERVER_URL")?)?;
    other.login("rival@example.test", &password).await?;
    let arena = api
        .create_match(&json!({"access":{"visibility":"private","password":password},"claimTeam":{"name":"   "}}))
        .await?;
    let id = arena["matchId"].as_str().unwrap();
    let host_grant = &arena["playerTeam"];
    assert!(
        !api.joinable_matches()
            .await?
            .iter()
            .any(|game| game["gameId"] == id)
    );
    assert_eq!(
        host_grant["name"],
        format!("Name {}", host_grant["teamId"].as_str().unwrap())
    );
    assert!(
        other
            .joinable_matches()
            .await?
            .iter()
            .any(|game| game["gameId"] == id)
    );
    assert!(matches!(
        other.join_match(id, host_grant["name"].as_str(), Some(&password)).await,
        Err(program_the_flag_sdk::player::PlayerError::Api { status: 409, code, message })
            if code == "team_name_taken" && message.contains("this match")
    ));
    let claim = other.join_match(id, Some("Red"), Some(&password)).await?;
    assert_eq!(claim["name"], "Red");
    assert_ne!(claim["teamId"], host_grant["teamId"]);
    assert!(matches!(
        other.join_match(id, Some("Late"), Some(&password)).await,
        Err(program_the_flag_sdk::player::PlayerError::Api { status: 409, .. })
    ));
    let grant = other
        .resume_team(id, claim["claimId"].as_str().unwrap())
        .await?;
    let mut host = api.host(&arena)?.connect().await?;
    let bot = other.controller(&grant)?.connect().await?;
    host.start_match().await?;
    wait_for_phase(&mut host, MatchPhase::Running).await?;
    host.pause_match().await?;
    wait_for_phase(&mut host, MatchPhase::Paused).await?;
    host.resume_match().await?;
    wait_for_phase(&mut host, MatchPhase::Running).await?;
    host.reset_match().await?;
    wait_for_phase(&mut host, MatchPhase::Lobby).await?;
    bot.close().await?;
    host.close().await?;
    other
        .leave_team(id, grant["claimId"].as_str().unwrap())
        .await?;
    api.end_match(id).await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires the SDK smoke tournament"]
async fn participates_via_sdk() -> Result<(), Box<dyn Error>> {
    let api = PlayerClient::new(&env::var("PTF_SERVER_URL")?)?;
    api.login("rust@example.test", &env::var("PTF_TEST_PASSWORD")?)
        .await?;
    private_match(&api).await?;
    let maps = api.practice_maps().await?;
    assert!(
        maps.as_array()
            .unwrap()
            .iter()
            .any(|map| map["id"] == "red_gulch" && map["name"] == "Red Gulch")
    );
    assert_eq!(api.practice_roster_size(None, None).await?, 8);
    let practice = api.create_practice(&json!({"mapId":"red_gulch"})).await?;
    let arena_id = practice["arenaId"].as_str().unwrap();
    let mut host = api.host(&practice)?.connect().await?;
    let grant = api.rotate_practice_credential(arena_id).await?;
    let bot = api
        .practice_controller(&practice, Some(&grant))?
        .connect()
        .await?;
    let sequence = host
        .reset_practice(PracticeUnitStats {
            top_speed: 14.,
            ..Default::default()
        })
        .await?;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let event = host.next_event().await.unwrap().unwrap();
            if matches!(event.message, ServerMessage::Ack(ack) if ack.acknowledged_sequence == sequence) {
                break;
            }
        }
    }).await?;
    bot.close().await?;
    host.close().await?;
    api.end_practice(arena_id).await?;
    let id = env::var("PTF_TEST_TOURNAMENT")?;
    let grant = api
        .unlock_tournament(&id, &env::var("PTF_TEST_PASSWORD")?)
        .await?;
    let token = grant["grant"].as_str();
    assert!(api.practice_roster_size(Some((&id, 0, 1)), token).await? > 0);
    let arena = api
        .create_practice_with_grant(
            &json!({"preset":{"tournamentId":id,"stage":0,"side":1}}),
            token,
        )
        .await?;
    api.end_practice(arena["arenaId"].as_str().unwrap()).await?;
    api.enter_event_with_grant(&id, "Rust team", token).await?;
    let final_state = api
        .run_tournament(
            &id,
            false,
            |_, _| ConfigureTeamPayload {
                name: Some("Rust team".into()),
                units: vec![],
            },
            async |session, event, fixture| {
                if let ServerMessage::StateSnapshot(state) = event.message
                    && state.phase == MatchPhase::Running
                {
                    let team = fixture["teamId"].as_str().unwrap();
                    let inputs = state
                        .units
                        .into_iter()
                        .filter(|unit| unit.team_id == team && !unit.jailed)
                        .map(|unit| UnitInput {
                            unit_id: unit.id,
                            forward: 1.,
                            lateral: 0.,
                            turn: 0.,
                        })
                        .collect();
                    session.send_inputs(inputs).await?;
                }
                Ok(())
            },
            |_| {},
        )
        .await?;
    assert_eq!(final_state["status"], "complete");
    Ok(())
}
