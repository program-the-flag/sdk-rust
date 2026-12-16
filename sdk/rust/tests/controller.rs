mod support;

use futures_util::{SinkExt, StreamExt};
use program_the_flag_sdk::{
    Client, ConnectOptions, Error, Session,
    protocol::{
        ClientEnvelope, ClientMessage, ConfigureTeamPayload, ServerMessage, UnitInput,
        UnitInputsPayload,
    },
};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_tungstenite::{
    WebSocketStream, accept_async, accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{Request, Response},
    },
};

const FRAMES: &str = "state-frames.json";
const EVENTS: &str = "controller-events.json";
const SETUP: &str = "configure-team.json";
const READY: &str = "set-team-ready.json";
const INPUTS: &str = "unit-inputs.json";

type Peer = WebSocketStream<TcpStream>;

fn frame(name: &str) -> Message {
    let frames: Value = serde_json::from_str(&support::read_fixture(FRAMES)).unwrap();
    let hex = frames[name].as_str().unwrap();
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    Message::binary(bytes)
}

async fn command(peer: &mut Peer) -> Value {
    let message = peer.next().await.unwrap().unwrap();
    serde_json::from_str(message.to_text().unwrap()).unwrap()
}

async fn reply(peer: &mut Peer, kind: &str, tick: u64, payload: Value) {
    peer.send(Message::text(
        json!({"sequence":1,"type":kind,"tick":tick,"payload":payload}).to_string(),
    ))
    .await
    .unwrap();
}

async fn join(peer: &mut Peer, team: Option<&str>) {
    let join = command(peer).await;
    assert_eq!(
        (join["sequence"].as_u64(), join["tick"].as_u64()),
        (Some(1), Some(0))
    );
    let role = if team.is_some() {
        "controller"
    } else {
        "practice"
    };
    assert_eq!(join["type"], "join");
    assert_eq!(join["payload"]["role"], role);
    assert_eq!(join["payload"]["teamId"], json!(team));
    assert_eq!(join["payload"]["credential"], "fixture");
    reply(peer, "welcome", 10, json!({"connectionId":"test","role":role,"teamId":team.unwrap_or("player"),"phase":"lobby"})).await;
}

fn neutral(id: &str) -> UnitInput {
    UnitInput {
        unit_id: id.into(),
        forward: 0.0,
        lateral: -0.0,
        turn: 0.0,
    }
}

async fn assert_inputs(
    session: &mut Session,
    peer: &mut Peer,
    rows: &[UnitInput],
    expected: &[UnitInput],
) {
    let sequence = session.send_inputs(rows.to_vec()).await.unwrap();
    let sent = command(peer).await;
    assert_eq!(sent["type"], "unit_inputs");
    assert_eq!(sent["sequence"], sequence);
    assert_eq!(sent["payload"]["inputs"], json!(expected));
}

async fn connect_peer(
    client: &Client,
    listener: &TcpListener,
    team: Option<&str>,
) -> (Session, Peer) {
    let (session, peer) = tokio::join!(client.connect(), async {
        let mut peer = accept_async(listener.accept().await.unwrap().0)
            .await
            .unwrap();
        join(&mut peer, team).await;
        peer
    });
    (session.unwrap(), peer)
}

#[tokio::test]
async fn send_inputs_validates_before_omitting_owned_neutral_rows() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = Client::controller(
        format!("ws://{}", listener.local_addr().unwrap()),
        "red",
        "fixture",
    );
    let (mut session, mut peer) = connect_peer(&client, &listener, Some("red")).await;
    let zeros = [neutral("red-runner-1")];
    assert_inputs(&mut session, &mut peer, &zeros, &zeros).await;
    peer.send(frame("keyframe")).await.unwrap();
    let event = session.next_event().await.unwrap().unwrap();
    let ServerMessage::StateSnapshot(mut snapshot) = event.message else {
        panic!("snapshot")
    };
    assert_inputs(&mut session, &mut peer, &zeros, &[]).await;
    assert_inputs(&mut session, &mut peer, &[], &[]).await;
    let mut second = snapshot
        .units
        .iter()
        .find(|u| u.team_id == "red")
        .unwrap()
        .clone();
    second.id = "red-runner-2".into();
    snapshot.units.push(second);
    reply(&mut peer, "state_snapshot", 21, json!(snapshot)).await;
    session.next_event().await.unwrap().unwrap();
    let turn = UnitInput {
        turn: 0.125,
        ..neutral("red-runner-2")
    };
    let mixed = [zeros[0].clone(), turn.clone()];
    for invalid in [
        zeros[0].clone(),
        neutral(" "),
        UnitInput {
            turn: f32::NAN,
            ..turn.clone()
        },
    ] {
        assert!(matches!(
            session.send_inputs(vec![zeros[0].clone(), invalid]).await,
            Err(Error::InvalidCommand(_))
        ));
    }
    assert_eq!(session.send_inputs(mixed.to_vec()).await.unwrap(), 5);
    assert_eq!(
        command(&mut peer).await["payload"]["inputs"],
        json!(&mixed[1..])
    );
    for other in ["blue-runner-1", "unknown"] {
        let rows = [zeros[0].clone(), neutral(other)];
        assert_inputs(&mut session, &mut peer, &rows, &rows).await;
        let oversized = [zeros[0].clone(), turn.clone(), neutral(other)];
        assert_inputs(&mut session, &mut peer, &oversized, &oversized).await;
    }
    reply(
        &mut peer,
        "match_config",
        22,
        json!({
            "seed":1, "tickRateHz":30, "updateRateHz":20, "field":{"width":100,"height":60},
            "flagsPerTeam":1, "teams":[], "roster":[]
        }),
    )
    .await;
    session.next_event().await.unwrap().unwrap();
    assert_inputs(&mut session, &mut peer, &zeros, &zeros).await;
    reply(&mut peer, "state_snapshot", 23, json!(snapshot)).await;
    session.next_event().await.unwrap().unwrap();
    assert_inputs(&mut session, &mut peer, &zeros, &[]).await;
    session.close().await.unwrap();
    let (mut session, mut peer) = connect_peer(&client, &listener, Some("red")).await;
    assert_inputs(&mut session, &mut peer, &zeros, &zeros).await;
}

#[tokio::test]
async fn send_inputs_keeps_neutral_rows_in_hosted_and_invited_local_practice() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hosted = Client::practice(format!("ws://{}", socket.local_addr().unwrap()), "fixture");
    let (mut session, mut peer) = connect_peer(&hosted, &socket, None).await;
    let mut snapshot = json!({"phase":"running", "scores":[], "teams":[], "flags":[], "units":[{
        "id":"runner", "teamId":"player", "archetypeId":"runner", "position":{"x":0,"y":0},
        "velocity":{"x":0,"y":0}, "rotation":0, "angularVelocity":0, "jailed":false
    }]});
    let rows = [neutral("runner")];
    reply(&mut peer, "state_snapshot", 1, snapshot.clone()).await;
    session.next_event().await.unwrap().unwrap();
    assert_inputs(&mut session, &mut peer, &rows, &rows).await;

    let client = Client::controller("", "red", "");
    let listener = program_the_flag_sdk::local_practice::Listener::bind()
        .await
        .unwrap();
    let (port, secret) = listener.code().split_once('.').unwrap();
    let address = format!("127.0.0.1:{port}");
    let mut request = format!("ws://{address}/practice/{secret}")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("origin", "https://programtheflag.dev".parse().unwrap());
    let (session, mut peer) = tokio::join!(listener.accept(&client), async {
        let stream = TcpStream::connect(address).await.unwrap();
        let (mut peer, _) = tokio_tungstenite::client_async(request, stream)
            .await
            .unwrap();
        assert_eq!(
            peer.next().await.unwrap().unwrap().into_text().unwrap(),
            "stateFrame=4"
        );
        assert_eq!(command(&mut peer).await["type"], "join");
        reply(
            &mut peer,
            "welcome",
            0,
            json!({"connectionId":"test","role":"controller","teamId":"red","phase":"running"}),
        )
        .await;
        peer
    });
    let mut session = session.unwrap();
    snapshot["units"][0]["teamId"] = json!("red");
    reply(&mut peer, "state_snapshot", 1, snapshot).await;
    session.next_event().await.unwrap().unwrap();
    assert_inputs(&mut session, &mut peer, &rows, &rows).await;
}

#[tokio::test]
async fn lobby_setup_survives_either_reset_delivery_order() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let server = async {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut peer = accept_async(tcp).await.unwrap();
        join(&mut peer, Some("red")).await;
        let snapshot =
            |phase| json!({"phase":phase, "scores":[], "teams":[], "units":[], "flags":[]});
        for snapshot_first in [true, false] {
            let reset = json!({"eventId":1, "kind":"match_reset", "message":"match reset"});
            reply(&mut peer, "state_snapshot", 8, snapshot("running")).await;
            if !snapshot_first {
                reply(&mut peer, "game_event", 0, reset.clone()).await;
            }
            reply(&mut peer, "state_snapshot", 0, snapshot("lobby")).await;
            let setup = command(&mut peer).await;
            assert_eq!(setup["type"], "configure_team");
            if snapshot_first {
                reply(&mut peer, "game_event", 0, reset).await;
            }
            reply(
                &mut peer,
                "ack",
                0,
                json!({"acknowledgedSequence":setup["sequence"]}),
            )
            .await;
            let ready = command(&mut peer).await;
            assert_eq!(ready["type"], "set_team_ready");
            reply(
                &mut peer,
                "ack",
                0,
                json!({"acknowledgedSequence":ready["sequence"]}),
            )
            .await;
        }
        peer.close(None).await.unwrap();
    };
    let bot = async {
        let mut session = Client::controller(url, "red", "fixture")
            .connect()
            .await
            .unwrap();
        let mut lobby = program_the_flag_sdk::player::LobbySetup::default();
        let mut ready_count = 0;
        while let Some(event) = session.next_event().await.unwrap() {
            let was_ready = lobby.is_ready();
            lobby
                .apply(&mut session, &event, &mut |_| ConfigureTeamPayload {
                    name: Some("Runners".into()),
                    units: vec![],
                })
                .await
                .unwrap();
            if !was_ready && lobby.is_ready() {
                ready_count += 1;
            }
        }
        assert_eq!(ready_count, 2);
    };
    timeout(Duration::from_secs(8), async { tokio::join!(server, bot) })
        .await
        .unwrap();
}

#[tokio::test]
async fn reports_matching_acks_and_running_state_gaps() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let server = async {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut peer = accept_async(tcp).await.unwrap();
        assert_eq!(command(&mut peer).await["type"], "join");
        reply(&mut peer, "welcome", 10, json!({
            "connectionId":"fixture","role":"controller","teamId":"red","phase":"running","connectionMetrics":true
        })).await;
        let input = command(&mut peer).await;
        assert_eq!(input["type"], "unit_inputs");
        let mut state = json!({"phase":"running","scores":[],"teams":[],"units":[],"flags":[]});
        reply(&mut peer, "state_snapshot", 11, state.clone()).await;
        tokio::time::sleep(Duration::from_millis(120)).await;
        reply(&mut peer, "state_snapshot", 15, state.clone()).await;
        reply(
            &mut peer,
            "ack",
            15,
            json!({"acknowledgedSequence":input["sequence"],"appliedTick":16}),
        )
        .await;
        state["phase"] = json!("paused");
        reply(&mut peer, "state_snapshot", 16, state.clone()).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        state["phase"] = json!("running");
        reply(&mut peer, "state_snapshot", 17, state).await;
        let report = command(&mut peer).await;
        assert_eq!(report["type"], "connection_samples");
        for samples in [
            &report["payload"]["ackMs"],
            &report["payload"]["stateGapMs"],
        ] {
            let samples = samples.as_array().unwrap();
            assert_eq!(samples.len(), 1);
            assert!(samples[0].as_u64().unwrap() >= 100);
        }
    };
    let client = async {
        let mut session = Client::controller(url, "red", "fixture")
            .connect()
            .await
            .unwrap();
        session.send_inputs(vec![]).await.unwrap();
        loop {
            if session.next_event().await.unwrap().unwrap().tick == 17 {
                break;
            }
        }
    };
    timeout(Duration::from_secs(6), async {
        tokio::join!(server, client);
    })
    .await
    .unwrap();
}

#[tokio::test]
#[expect(
    clippy::result_large_err,
    reason = "the WebSocket handshake callback uses Tungstenite's response type"
)]
async fn negotiates_events_and_sends_controller_commands() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let events: Vec<Value> = serde_json::from_str(&support::read_fixture(EVENTS)).unwrap();
    let server = async {
        for team in [Some("Équipe A"), None] {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut peer = accept_hdr_async(tcp, |req: &Request, mut response: Response| {
                let query: Vec<_> = req.uri().query().unwrap().split('&').collect();
                assert!(query.contains(&"asymmetricMaps=1"));
                assert!(query.contains(&"diagonalJails=1"));
                assert_eq!(query.contains(&"connectionMetrics=1"), team.is_some());
                assert_eq!(query.contains(&"matchResult=1"), team.is_some());
                assert_eq!(req.headers()["x-ptf-controller-credential"], "fixture");
                assert_eq!(
                    req.headers()
                        .get("x-ptf-team-id")
                        .map(|value| value.to_str().unwrap()),
                    team.map(|_| "%C3%89quipe%20A")
                );
                assert_eq!(req.headers()["cf-access-token"], "fixture-token");
                assert_eq!(
                    req.headers()["sec-websocket-protocol"],
                    "ptf-score-break-v2"
                );
                response.headers_mut().insert(
                    "sec-websocket-protocol",
                    "ptf-score-break-v2".parse().unwrap(),
                );
                Ok(response)
            })
            .await
            .unwrap();
            join(&mut peer, team).await;
            for fixture in [SETUP, READY] {
                assert_eq!(
                    command(&mut peer).await,
                    serde_json::from_str::<Value>(&support::read_fixture(fixture)).unwrap()
                );
            }
            for event in &events {
                peer.send(Message::text(event.to_string())).await.unwrap();
            }
            for state in ["dynamic", "dynamic", "keyframe", "keyframe", "dynamic"] {
                peer.send(frame(state)).await.unwrap();
            }
            let recovery = command(&mut peer).await;
            assert_eq!(recovery["type"], "request_keyframe");
            assert_eq!(recovery["sequence"], 4);
            let inputs = command(&mut peer).await;
            let fixture: Value = serde_json::from_str(&support::read_fixture(INPUTS)).unwrap();
            assert_eq!(inputs["payload"], fixture["payload"]);
            assert_eq!(inputs["sequence"], 5);
            assert_eq!(inputs["tick"], 23);
            let ping = command(&mut peer).await;
            assert_eq!(ping["payload"]["nonce"], "bot-ping");
            peer.close(None).await.unwrap();
        }
    };
    let bot = async {
        for client in [
            Client::controller(&url, "Équipe A", "fixture"),
            Client::practice(&url, "fixture"),
        ] {
            let mut options = ConnectOptions {
                score_breaks: true,
                ..Default::default()
            };
            options
                .headers
                .insert("cf-access-token", "fixture-token".parse().unwrap());
            options
                .headers
                .insert("x-ptf-controller-credential", "wrong".parse().unwrap());
            options
                .headers
                .insert("x-ptf-team-id", "wrong".parse().unwrap());
            let mut session = client.connect_with(options).await.unwrap();
            let setup: ClientEnvelope =
                serde_json::from_str(&support::read_fixture(SETUP)).unwrap();
            let ClientMessage::ConfigureTeam(setup) = setup.message else {
                panic!("fixture")
            };
            assert_eq!(session.configure_team(setup).await.unwrap(), 2);
            assert_eq!(session.set_team_ready(true).await.unwrap(), 3);
            for expected in &events {
                let event = session.next_event().await.unwrap().unwrap();
                assert_eq!(event.tick, expected["tick"].as_u64().unwrap());
                let message = serde_json::to_value(event.message).unwrap();
                assert_eq!(message["type"], expected["type"]);
                assert_eq!(message["payload"], expected["payload"]);
            }
            for tick in [20, 23] {
                let event = session.next_event().await.unwrap().unwrap();
                assert_eq!(event.tick, tick);
                let ServerMessage::StateSnapshot(snapshot) = event.message else {
                    panic!("expected snapshot")
                };
                assert_eq!(snapshot.scores[0].score, u32::MAX);
                assert_eq!(
                    snapshot.units[0].carrying_flag_id.as_deref(),
                    Some("red-flag")
                );
                assert_eq!(
                    snapshot.flags[1].carrier_unit_id.as_deref(),
                    Some("blue-runner-1")
                );
                if tick == 23 {
                    assert_eq!(snapshot.units[0].position.x, 1.5);
                }
            }
            let invalid = UnitInput {
                unit_id: "u".into(),
                forward: f32::NAN,
                lateral: 0.,
                turn: 0.,
            };
            assert!(matches!(
                session.send_inputs(vec![invalid]).await,
                Err(Error::InvalidCommand(_))
            ));
            let message: Value = serde_json::from_str(&support::read_fixture(INPUTS)).unwrap();
            let payload: UnitInputsPayload =
                serde_json::from_value(message["payload"].clone()).unwrap();
            assert_eq!(session.send_inputs(payload.inputs).await.unwrap(), 5);
            session.ping("bot-ping").await.unwrap();
            assert!(session.next_event().await.unwrap().is_none());
        }
    };
    timeout(Duration::from_secs(5), async {
        tokio::join!(server, bot);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn reconnects_with_fresh_state_after_rejection_or_malformed_messages() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = Client::controller(
        format!("ws://{}", listener.local_addr().unwrap()),
        "red",
        "fixture",
    );
    let server = async {
        for attempt in 0..3 {
            let mut peer = accept_async(listener.accept().await.unwrap().0)
                .await
                .unwrap();
            if attempt == 0 {
                command(&mut peer).await;
                reply(
                    &mut peer,
                    "error",
                    0,
                    json!({"code":"cpu_team","message":"test","recoverable":false}),
                )
                .await;
                continue;
            }
            join(&mut peer, Some("red")).await;
            if attempt == 1 {
                peer.send(frame("keyframe")).await.unwrap();
                reply(&mut peer, "score_break", 12, json!({})).await;
            } else {
                peer.send(frame("dynamic")).await.unwrap();
                assert_eq!(command(&mut peer).await["sequence"], 2);
                reply(
                    &mut peer,
                    "error",
                    12,
                    json!({"code":"invalid_phase","message":"test","recoverable":true}),
                )
                .await;
                let Message::Close(_) = peer.next().await.unwrap().unwrap() else {
                    panic!("expected close")
                };
            }
        }
    };
    let bot = async {
        assert!(matches!(client.connect().await, Err(Error::Rejected(e)) if e.code == "cpu_team"));
        let mut session = client.connect().await.unwrap();
        assert!(session.next_event().await.unwrap().is_some());
        assert!(matches!(
            session.next_event().await,
            Err(Error::Protocol(_))
        ));
        assert!(matches!(
            session
                .configure_team(ConfigureTeamPayload::default())
                .await,
            Err(Error::Closed)
        ));
        let mut session = client.connect().await.unwrap();
        let event = session.next_event().await.unwrap().unwrap();
        assert!(matches!(event.message, ServerMessage::Error(e) if e.recoverable));
        session.close().await.unwrap();
    };
    timeout(Duration::from_secs(5), async {
        tokio::join!(server, bot);
    })
    .await
    .unwrap();
}
