use program_the_flag_sdk::{
    Client,
    local_practice::Listener,
    protocol::{GameEventKind, MatchPhase, ServerMessage, UnitInput, UnitState},
};
use std::{
    env,
    error::Error,
    f32::consts::PI,
    process::Command,
    time::{Duration, Instant},
};

fn controls(unit: &UnitState) -> UnitInput {
    let (forward, turn) = if unit.carrying_flag_id.is_none() {
        // Accelerate toward the flag on the east side of the lane.
        (1.0, 0.0)
    } else if unit.velocity.x > 0.1 {
        // Brake after pickup, easing off the reverse thrust near zero speed.
        (-(unit.velocity.x / 3.0).min(1.0), 0.0)
    } else {
        // Turn to face home. Wrap the angle and damp the remaining spin.
        let difference = PI - unit.rotation;
        let angle = difference.sin().atan2(difference.cos());
        let turn = (2.0 * angle - unit.angular_velocity).clamp(-1.0, 1.0);
        let facing_home = angle.abs() < 0.05 && unit.angular_velocity.abs() < 0.1;
        (if facing_home { 1.0 } else { 0.0 }, turn)
    };
    UnitInput {
        unit_id: unit.id.clone(),
        forward,
        lateral: 0.0,
        turn,
    }
}

// Keep the one-use code in the fragment so it stays out of HTTP requests.
fn open_demo(origin: &str, code: &str) {
    let page = format!("{origin}/documentation.html#demo");
    let mut opener =
        if let Some(browser) = env::var_os("PTF_DEMO_BROWSER").filter(|s| !s.is_empty()) {
            Command::new(browser)
        } else if cfg!(windows) {
            let mut command = Command::new("rundll32.exe");
            command.arg("url.dll,FileProtocolHandler");
            command
        } else if cfg!(target_os = "macos") {
            Command::new("open")
        } else {
            Command::new("xdg-open")
        };
    match opener.arg(format!("{page}?rust={code}")).spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(_) => eprintln!("Open {page} and choose Connect manually."),
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    // Listen on loopback and let the browser initiate pairing.
    let origin =
        env::var("PTF_LOCAL_ORIGIN").unwrap_or_else(|_| "https://programtheflag.dev".into());
    let listener = Listener::for_origin(&origin).await?;
    println!("Pairing code: {}", listener.code());
    open_demo(&origin, listener.code());
    let client = Client::local_practice();
    let mut session = listener.accept(&client).await?;
    let mut ready = false;
    let mut next_input = Instant::now();
    while let Some(event) = session.next_event().await? {
        match event.message {
            ServerMessage::StateSnapshot(state) if state.phase == MatchPhase::Lobby && !ready => {
                session.set_team_ready(true).await?;
                ready = true;
            }
            ServerMessage::StateSnapshot(state) if state.phase == MatchPhase::Running => {
                // Refresh the single runner's command up to ten times per second.
                let now = Instant::now();
                if now >= next_input
                    && let Some(unit) = state.units.iter().find(|u| u.team_id == session.team_id())
                {
                    session.send_inputs(vec![controls(unit)]).await?;
                    next_input = now + Duration::from_millis(100);
                }
            }
            ServerMessage::GameEvent(event) => {
                println!("{}", event.message);
                if event.kind == GameEventKind::Scored && event.flag_id.is_some() {
                    session.close().await?;
                    break;
                }
            }
            ServerMessage::Error(error) => return Err(error.message.into()),
            _ => {}
        }
    }
    Ok(())
}
