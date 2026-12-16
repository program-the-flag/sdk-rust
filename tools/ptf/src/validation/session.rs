use super::{
    field::Field,
    gate::{Gate, Peer},
    protocol::*,
};
use crate::{Result, err};
use futures_util::{SinkExt, StreamExt};
use tokio::time::{Duration, Instant, timeout, timeout_at};
use tokio_tungstenite::tungstenite::Message;

pub struct Session {
    peer: Peer,
    pub field: Field,
    seq: u64,
    client_seq: u64,
    tick: u64,
    version: u64,
    baseline: u64,
    event_id: u64,
    tokens: f64,
    refill: Instant,
}

impl Session {
    pub async fn join(gate: &Gate, field: Field, tick: u64, stage: Option<&str>) -> Result<Self> {
        let peer = gate.admit().await?;
        let mut s = Self {
            peer,
            field,
            tick,
            seq: 0,
            client_seq: 0,
            version: 0,
            baseline: 0,
            event_id: 0,
            tokens: 2.0,
            refill: Instant::now(),
        };
        let request = s.receive().await?;
        let ClientMessage::Join(join) = request.message else {
            return Err(err("Send join first."));
        };
        if request.tick != 0
            || request.sequence != 1
            || join.role != SessionRole::Controller
            || join.team_id.as_deref() != Some(s.field.team())
            || join
                .credential
                .as_deref()
                .is_some_and(|key| key != gate.connection.credential.as_str())
        {
            return Err(err(
                "Join as controller with the assigned team, sequence 1 and tick 0 on every connection.",
            ));
        }
        let seat = &mut s.field.state.teams[s.field.side];
        seat.controller_connection_id = Some(format!("test-{}-{tick}", s.field.side));
        seat.last_processed_sequence = None;
        let welcome = WelcomePayload {
            connection_id: seat.controller_connection_id.clone().unwrap(),
            role: SessionRole::Controller,
            team_id: Some(seat.team_id.clone()),
            phase: s.field.state.phase,
            connection_metrics: s.peer.metrics.then_some(true),
            tournament: stage.map(|name| TournamentFixtureLink {
                title: "Test cup".into(),
                stage_name: Some(name.into()),
                bracket_path: format!(
                    "/tournaments/{}?stage={}&match=1",
                    gate.id,
                    if name == "Final" { 4 } else { 3 }
                ),
            }),
        };
        s.send(ServerMessage::Welcome(welcome)).await?;
        s.config().await?;
        s.frame().await?;
        Ok(s)
    }

    async fn send(&mut self, message: ServerMessage) -> Result<()> {
        self.seq += 1;
        let data = serde_json::to_string(&ServerEnvelope {
            sequence: self.seq,
            tick: self.tick,
            message,
        })?;
        self.peer.socket.send(Message::Text(data.into())).await?;
        Ok(())
    }

    async fn config(&mut self) -> Result<()> {
        self.baseline = 0;
        self.send(ServerMessage::MatchConfig(self.field.config.clone()))
            .await
    }

    async fn frame(&mut self) -> Result<()> {
        self.version += 1;
        if self.version - self.baseline >= 30 {
            self.baseline = 0;
        }
        let bytes = self.field.frame(self.tick, self.version, self.baseline)?;
        if self.baseline == 0 {
            self.baseline = self.version;
        }
        self.peer.socket.send(Message::Binary(bytes.into())).await?;
        Ok(())
    }

    async fn event(&mut self, kind: GameEventKind) -> Result<()> {
        self.event_id += 1;
        self.send(ServerMessage::GameEvent(GameEvent {
            kind,
            event_id: self.event_id,
            rejailed_count: None,
            team_id: (kind == GameEventKind::Scored)
                .then(|| self.field.state.teams[1 - self.field.side].team_id.clone()),
            unit_id: None,
            other_unit_id: None,
            flag_id: None,
            position: None,
            message: format!("{kind:?}"),
        }))
        .await
    }

    async fn ack(&mut self, sequence: u64, input: bool) -> Result<()> {
        self.send(ServerMessage::Ack(AckPayload {
            acknowledged_sequence: sequence,
            applied_tick: input.then_some(self.tick + 1),
        }))
        .await
    }

    async fn receive(&mut self) -> Result<ClientEnvelope> {
        loop {
            let Some(Ok(message)) = self.peer.socket.next().await else {
                return Err(err(
                    "Controller disconnected unexpectedly. Check the bot logs for an exception.",
                ));
            };
            let text = match message {
                Message::Text(t) => t,
                Message::Ping(_) | Message::Pong(_) => continue,
                Message::Close(_) => {
                    return Err(err(
                        "Controller closed the connection before the test finished.",
                    ));
                }
                _ => return Err(err("Send commands as protocol-v2 JSON text.")),
            };
            let command: ClientEnvelope = serde_json::from_str(&text).map_err(|_| {
                err("Malformed controller command. Check the protocol-v2 message type, fields and numeric values.")
            })?;
            if command.sequence <= self.client_seq {
                return Err(err("Increase the command sequence on every message."));
            }
            self.client_seq = command.sequence;
            return Ok(command);
        }
    }

    async fn command(&mut self) -> Result<ClientEnvelope> {
        loop {
            let cmd = self.receive().await?;
            match cmd.message {
                ClientMessage::Ping(p) => {
                    self.send(ServerMessage::Pong(PongPayload { nonce: p.nonce }))
                        .await?
                }
                ClientMessage::ConnectionSamples(_) if self.peer.metrics => {}
                ClientMessage::RequestKeyframe(_) => {
                    self.ack(cmd.sequence, false).await?;
                    self.baseline = 0;
                    self.frame().await?;
                }
                _ => return Ok(cmd),
            }
        }
    }

    pub async fn ready(&mut self) -> Result<()> {
        loop {
            let cmd = self.command().await?;
            match cmd.message {
                ClientMessage::ConfigureTeam(patch) => {
                    self.field.setup(patch)?;
                    // Keep the ACK outstanding long enough to catch bots that
                    // pipeline readiness even when setup could be rejected.
                    if let Ok(early) = timeout(Duration::from_millis(45), self.command()).await {
                        early?;
                        return Err(err(
                            "Wait for the configure_team acknowledgement before signalling ready.",
                        ));
                    }
                    self.ack(cmd.sequence, false).await?;
                    self.config().await?;
                    self.frame().await?;
                }
                ClientMessage::SetTeamReady(p) => {
                    self.ack(cmd.sequence, false).await?;
                    if !p.ready {
                        continue;
                    }
                    let team = self.field.team().to_owned();
                    self.field.config.team_setup.entry(team).or_default().ready = Some(true);
                    self.config().await?;
                    self.frame().await?;
                    return self.quiet(false).await;
                }
                _ => {
                    return Err(err(
                        "Only configure your team and signal ready in the lobby. Wait for running before sending inputs.",
                    ));
                }
            }
        }
    }

    async fn phase_error(&mut self, sequence: u64) -> Result<()> {
        self.send(ServerMessage::Error(ErrorPayload {
            code: "invalid_phase".into(),
            message: "unit inputs require a running match".into(),
            related_sequence: Some(sequence),
            recoverable: true,
            field_path: None,
        }))
        .await
    }

    async fn quiet(&mut self, allow_in_flight: bool) -> Result<()> {
        let start = Instant::now();
        let end = start + Duration::from_millis(300);
        while let Ok(command) = timeout_at(end, self.command()).await {
            let cmd = command?;
            if allow_in_flight
                && cmd.tick < self.tick
                && start.elapsed() < Duration::from_millis(80)
                && matches!(cmd.message, ClientMessage::UnitInputs(_))
            {
                self.phase_error(cmd.sequence).await?;
                continue;
            }
            return Err(err(
                "Unexpected command while waiting. Only send movement during running play.",
            ));
        }
        Ok(())
    }

    pub async fn pause(&mut self) -> Result<()> {
        // Pause between state publications. The paused tick is distinct
        // from the last running frame so a late input can be identified.
        self.tick += 1;
        self.field.state.phase = MatchPhase::Paused;
        self.event(GameEventKind::MatchPaused).await?;
        self.frame().await?;
        self.quiet(true).await?;
        self.event(GameEventKind::MatchResumed).await?;
        self.play().await
    }

    async fn handle_input(&mut self, cmd: ClientEnvelope, countdown: bool) -> Result<bool> {
        let ClientMessage::UnitInputs(batch) = cmd.message else {
            if countdown
                && let ClientMessage::ConfigureTeam(patch) = cmd.message
                && patch.name.is_none()
                && patch.units.iter().all(|u| u.name.is_none())
            {
                self.field.setup(patch)?;
                self.ack(cmd.sequence, false).await?;
                self.config().await?;
                return Ok(false);
            }
            return Err(err(
                "Expected unit_inputs. Configure your team and signal ready in the lobby.",
            ));
        };
        self.field.inputs(&batch)?;
        let now = Instant::now();
        let hz = self.field.config.max_input_rate_hz;
        let gap = now - self.refill;
        self.tokens = (self.tokens + gap.as_secs_f64() * f64::from(hz)).min(2.0);
        self.refill = now;
        if self.tokens < 0.9 {
            return Err(err(format!(
                "Sending inputs too quickly. Respect maxInputRateHz ({hz} Hz). Last interval {:.2} ms, {:.2} of 2 burst tokens available at tick {}. If the starter is unmodified, retry once and report these timings.",
                gap.as_secs_f64() * 1000.0,
                self.tokens,
                self.tick
            )));
        }
        self.tokens -= 1.0;
        self.field.state.teams[self.field.side].last_processed_sequence = Some(cmd.sequence);
        self.ack(cmd.sequence, true).await?;
        Ok(true)
    }

    // Keep reading between frames so that a burst, a crash or a late invalid
    // command cannot be hidden behind one good initial batch.
    pub async fn play(&mut self) -> Result<()> {
        if self.field.state.phase == MatchPhase::Lobby {
            self.event(GameEventKind::MatchStarted).await?;
        }
        self.field.state.phase = MatchPhase::Running;
        let mut active = false;
        for i in 0..45 {
            self.tick += 2;
            self.frame().await?;
            let end = Instant::now() + Duration::from_millis(67);
            while let Ok(command) = timeout_at(end, self.command()).await {
                active |= self.handle_input(command?, false).await?;
            }
            if active && i >= 7 {
                return Ok(());
            }
        }
        Err(err(
            "No valid input batch within 3 seconds. Return explicit zero controls to hold position. An empty strategy result skips sending.",
        ))
    }

    pub async fn score(&mut self) -> Result<()> {
        let side = self.field.side;
        let other = 1 - side;
        let jail = self.field.config.teams[other].jail;
        let id = self.field.team().to_owned();
        let mut before = self.field.state.units.clone();
        for unit in self
            .field
            .state
            .units
            .iter_mut()
            .filter(|u| u.team_id == id)
        {
            unit.jailed = true;
            unit.jail_locked = true;
            unit.position = Vec2 {
                x: jail.x + jail.width / 2.0,
                y: jail.y + jail.height / 2.0,
            };
        }
        self.field.state.scores[other].score += 1;
        self.event(GameEventKind::Scored).await?;
        for seconds in (0..=5).rev() {
            if self.peer.breaks || self.peer.metrics {
                let countdown = (seconds > 0).then(|| ScoreCountdown {
                    team_ids: vec![self.field.state.teams[other].team_id.clone()],
                    seconds_remaining: seconds,
                    resets_field: true,
                });
                self.send(ServerMessage::ScoreBreak(ScoreBreakPayload { countdown }))
                    .await?;
            }
            if seconds == 0 {
                break;
            }
            if seconds == 2 {
                for entry in &self.field.config.team_setup[&id].units {
                    let unit = before.iter_mut().find(|u| u.id == entry.unit_id).unwrap();
                    if let Some(p) = entry.starting_position {
                        unit.position = p;
                    }
                    if let Some(r) = entry.starting_rotation {
                        unit.rotation = r;
                    }
                }
                self.field.state.units = std::mem::take(&mut before);
            }
            self.tick += 30;
            self.frame().await?;
            let end = Instant::now() + Duration::from_millis(100);
            while let Ok(command) = timeout_at(end, self.command()).await {
                self.handle_input(command?, true).await?;
            }
        }
        self.event(GameEventKind::RoundReset).await?;
        self.play().await
    }

    pub async fn reset(&mut self) -> Result<bool> {
        // Race a real command against a host reset. An input may already be
        // in transit when the lobby is published.
        self.tick += 4;
        self.frame().await?;
        let outstanding = timeout(Duration::from_millis(250), self.command()).await;
        let raced = outstanding.is_ok();
        if let Ok(cmd) = outstanding {
            let cmd = cmd?;
            let ClientMessage::UnitInputs(batch) = cmd.message else {
                return Err(err("Expected movement before reset."));
            };
            self.field.inputs(&batch)?;
            self.phase_error(cmd.sequence).await?;
        }
        self.tick = 0;
        self.field.state.phase = MatchPhase::Lobby;
        self.field.state.scores.iter_mut().for_each(|s| s.score = 0);
        self.field.state.teams[self.field.side].last_processed_sequence = None;
        let team = self.field.team().to_owned();
        self.field.config.team_setup.get_mut(&team).unwrap().ready = Some(false);
        self.event(GameEventKind::MatchReset).await?;
        self.config().await?;
        self.frame().await?;
        self.ready().await?;
        self.play().await?;
        Ok(raced)
    }

    pub async fn finish(&mut self) -> Result<()> {
        // Race a final input against the official result. Real fixtures may
        // reject it before the socket closes, even for an advancing team.
        self.tick += 4;
        self.frame().await?;
        if let Ok(command) = timeout(Duration::from_millis(250), self.command()).await {
            let command = command?;
            let ClientMessage::UnitInputs(batch) = command.message else {
                return Err(err("Expected movement before fixture completion."));
            };
            self.field.inputs(&batch)?;
            self.send(ServerMessage::Error(ErrorPayload {
                code: "match_finished".into(),
                message: "tournament result is final".into(),
                related_sequence: Some(command.sequence),
                recoverable: true,
                field_path: None,
            }))
            .await?;
        }
        self.peer.socket.close(None).await?;
        Ok(())
    }

    pub fn disconnect(self) -> (Field, u64) {
        (self.field, self.tick)
    }
}
