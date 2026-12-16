//! Tokio WebSocket client for hosted teams and private practice arenas.
//!
//! Use [`player::PlayerClient`] to sign in, reserve teams, host games and enter tournaments.
//! Its HTTP methods accept JSON with camelCase keys and return errors through [`player::PlayerError`].
//! Connect a [`Client`] to get a [`Session`]. Read [`Session::next_event`] for the server tick and a
//! [`protocol::ServerMessage`]. During running play, send one batch of [`protocol::UnitInput`] values
//! for your team and correlate the returned sequence with the server acknowledgment or rejection.
//!
//! # Hosting with a signed-in account
//!
//! ```no_run
//! # use program_the_flag_sdk::player::{PlayerClient, PlayerError};
//! # async fn example(api: &PlayerClient) -> Result<(), PlayerError> {
//! let arena = api.create_match(&serde_json::json!({
//!     "access": { "visibility": "public" },
//!     "config": api.match_defaults().await?
//! })).await?;
//! let host = api.host(&arena)?.connect().await?;
//! // Run the match here, then release the hosting slot.
//! host.close().await?;
//! api.end_match(arena["matchId"].as_str().expect("created match ID")).await?;
//! # Ok(()) }
//! ```
mod connection_metrics;
pub mod local_practice;
pub mod player;
pub mod runner;
mod state;

/// Configuration, typed messages, snapshots, movement inputs and wire limits.
pub use program_the_flag_protocol as protocol;
/// HTTP headers for a WebSocket handshake configured through [`ConnectOptions`].
pub use tokio_tungstenite::tungstenite::http::HeaderMap;

use connection_metrics::ConnectionMetrics;
use futures_util::{SinkExt, StreamExt};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use protocol::*;
use state::{Decoded, Decoder};
use std::{collections::HashSet, fmt::Display, time::Duration};
use tokio::{
    net::TcpStream,
    time::{Instant, timeout},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async_with_config,
    tungstenite::{
        Message,
        client::IntoClientRequest,
        http::{HeaderValue, header::SEC_WEBSOCKET_PROTOCOL},
        protocol::{WebSocketConfig, frame::coding::CloseCode},
    },
};

const MAX_MESSAGE_BYTES: usize = 512 * 1024;
const CONTROLLER_CREDENTIAL_HEADER: &str = "x-ptf-controller-credential";
const CONTROLLER_TEAM_HEADER: &str = "x-ptf-team-id";
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// Failure to establish or operate a game socket.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Socket I/O failed or the connection timed out.
    #[error("transport error: {0}")]
    Transport(String),
    /// The WebSocket upgrade was rejected with the supplied HTTP status.
    #[error("WebSocket handshake rejected with HTTP {0}")]
    Handshake(u16),
    /// A received frame or message violated the game protocol.
    #[error("protocol error: {0}")]
    Protocol(String),
    /// The server rejected the join or a command. Inspect the structured payload.
    #[error("{code}: {message}", code = .0.code, message = .0.message)]
    Rejected(ErrorPayload),
    /// The local command failed validation before transmission.
    #[error("invalid command: {0}")]
    InvalidCommand(String),
    /// The session is closed and cannot send commands.
    #[error("connection is closed")]
    Closed,
}

impl Error {
    fn transport(error: impl Display) -> Self {
        Self::Transport(error.to_string())
    }
    fn protocol(error: impl Display) -> Self {
        Self::Protocol(error.to_string())
    }
}

/// Options applied to one WebSocket handshake.
#[derive(Default)]
pub struct ConnectOptions {
    /// Additional HTTP headers for the WebSocket handshake.
    pub headers: HeaderMap,
    /// Request countdown notifications for this connection.
    pub score_breaks: bool,
}

/// Reusable join credentials. Each successful connect creates an independent session.
pub struct Client {
    url: String,
    join: JoinPayload,
    headers: HeaderMap,
}

impl Client {
    /// Prepare a team connection using its WebSocket URL, team ID and issued controller key.
    pub fn controller(
        url: impl Into<String>,
        team_id: impl Into<String>,
        credential: impl Into<String>,
    ) -> Self {
        Self::new(
            url.into(),
            SessionRole::Controller,
            Some(team_id.into()),
            credential.into(),
        )
    }

    /// Prepare the player connection to a private practice arena using its URL and controller key.
    pub fn practice(url: impl Into<String>, credential: impl Into<String>) -> Self {
        Self::new(url.into(), SessionRole::Practice, None, credential.into())
    }

    /// Prepare a Practice controller for [`local_practice::Listener::accept`].
    pub fn local_practice() -> Self {
        Self::practice("", "")
    }

    fn new(url: String, role: SessionRole, team_id: Option<String>, credential: String) -> Self {
        Self {
            url,
            headers: HeaderMap::new(),
            join: JoinPayload {
                role,
                team_id,
                client_name: Some("rust-controller".into()),
                credential: Some(credential),
            },
        }
    }

    fn host(url: String, headers: HeaderMap) -> Self {
        Self {
            url,
            headers,
            join: JoinPayload {
                role: SessionRole::Host,
                team_id: None,
                client_name: Some("rust-host".into()),
                credential: None,
            },
        }
    }

    /// Set the diagnostic client name sent at join time and return the updated client.
    pub fn with_client_name(mut self, name: impl Into<String>) -> Self {
        self.join.client_name = Some(name.into());
        self
    }

    /// Return the configured team ID, or "player" for a client with no explicit team ID.
    pub fn team_id(&self) -> &str {
        self.join.team_id.as_deref().unwrap_or("player")
    }

    /// Open a new session using default options and wait up to five seconds for the server welcome.
    pub async fn connect(&self) -> Result<Session, Error> {
        self.connect_with(ConnectOptions::default()).await
    }

    /// Open a new session with extra handshake headers and optional score-break updates. Returns an
    /// error on timeout, failed handshake or rejected join.
    pub async fn connect_with(&self, options: ConnectOptions) -> Result<Session, Error> {
        timeout(HANDSHAKE_TIMEOUT, self.handshake(options))
            .await
            .map_err(|_| Error::transport("timed out waiting for welcome"))?
    }

    async fn handshake(&self, options: ConnectOptions) -> Result<Session, Error> {
        let mut request = self
            .url
            .as_str()
            .into_client_request()
            .map_err(Error::transport)?;
        let mut uri = request.uri().clone().into_parts();
        let path = uri
            .path_and_query
            .as_ref()
            .map_or("/", |path| path.as_str());
        let separator = if path.contains('?') { '&' } else { '?' };
        let metrics_query = match self.join.role {
            SessionRole::Controller => "&connectionMetrics=1&matchResult=1",
            SessionRole::Host => "&matchResult=1",
            _ => "",
        };
        uri.path_and_query = Some(
            format!(
                "{path}{separator}asymmetricMaps=1&diagonalJails=1&stateFrame=3{metrics_query}"
            )
            .parse()
            .map_err(Error::transport)?,
        );
        *request.uri_mut() =
            tokio_tungstenite::tungstenite::http::Uri::from_parts(uri).map_err(Error::transport)?;
        let headers = request.headers_mut();
        headers.extend(options.headers);
        headers.extend(self.headers.clone());
        if let Some(value) = &self.join.credential {
            let mut credential = HeaderValue::from_str(value).map_err(|_| {
                Error::InvalidCommand("invalid controller credential header".into())
            })?;
            credential.set_sensitive(true);
            headers.insert(CONTROLLER_CREDENTIAL_HEADER, credential);
        }
        if let Some(team_id) = &self.join.team_id {
            let encoded = utf8_percent_encode(team_id, NON_ALPHANUMERIC).to_string();
            headers.insert(
                CONTROLLER_TEAM_HEADER,
                HeaderValue::from_str(&encoded).map_err(Error::transport)?,
            );
        } else {
            headers.remove(CONTROLLER_TEAM_HEADER);
        }
        if options.score_breaks {
            request.headers_mut().insert(
                SEC_WEBSOCKET_PROTOCOL,
                HeaderValue::from_static("ptf-score-break-v2"),
            );
        }
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE_BYTES))
            .max_frame_size(Some(MAX_MESSAGE_BYTES));
        let (socket, _) = connect_async_with_config(request, Some(config), true)
            .await
            .map_err(|error| match error {
                tokio_tungstenite::tungstenite::Error::Http(response) => {
                    Error::Handshake(response.status().as_u16())
                }
                other => Error::transport(other),
            })?;
        self.join_socket(socket, self.join.clone(), options.score_breaks)
            .await
    }

    async fn join_socket(
        &self,
        socket: Socket,
        join: JoinPayload,
        score_breaks: bool,
    ) -> Result<Session, Error> {
        let mut session = Session {
            socket: Some(socket),
            team_id: self.team_id().to_owned(),
            // Local Practice invitations also join as controllers, without a credential.
            owned_units: (join.role == SessionRole::Controller && join.credential.is_some())
                .then(HashSet::new),
            sequence: 0,
            tick: 0,
            decoder: Decoder::default(),
            last_request: None,
            metrics: None,
            score_breaks,
        };
        session.send(ClientMessage::Join(join)).await?;
        while let Some(message) = session.read().await? {
            match message {
                Message::Text(text) => {
                    let envelope = parse_envelope(&text)?;
                    match envelope.message {
                        ServerMessage::Welcome(welcome)
                            if !welcome.connection_id.is_empty()
                                && welcome.role == self.join.role
                                && match self.join.role {
                                    SessionRole::Practice => {
                                        welcome.team_id.as_ref().is_some_and(|id| !id.is_empty())
                                    }
                                    _ => welcome.team_id == self.join.team_id,
                                } =>
                        {
                            session.team_id = welcome.team_id.unwrap_or_default();
                            // The browser's welcome survives the terminal relay.
                            session.decoder.local_practice = welcome.role
                                == SessionRole::Controller
                                && welcome.connection_id
                                    == format!("local-bot:{}", session.team_id);
                            session.tick = envelope.tick;
                            if welcome.connection_metrics == Some(true)
                                && self.join.role == SessionRole::Controller
                            {
                                session.metrics = Some(ConnectionMetrics::new());
                            }
                            return Ok(session);
                        }
                        ServerMessage::Error(error) => return Err(Error::Rejected(error)),
                        _ => return Err(Error::protocol("expected matching welcome")),
                    }
                }
                Message::Binary(_) => return Err(Error::protocol("state before welcome")),
                _ => continue,
            }
        }
        Err(Error::transport("connection closed before welcome"))
    }
}

/// JSON messages and reconstructed binary snapshots share an authoritative server tick.
#[derive(Debug)]
pub struct Event {
    /// Authoritative simulation tick on server messages or latest observed tick on client commands.
    pub tick: u64,
    /// Decoded server message at this tick.
    pub message: ServerMessage,
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// One welcomed WebSocket. Command methods return the sent sequence number. Read events to
/// receive acknowledgments, pong replies or server rejections.
pub struct Session {
    team_id: String,
    owned_units: Option<HashSet<UnitId>>,
    socket: Option<Socket>,
    sequence: u64,
    tick: u64,
    decoder: Decoder,
    last_request: Option<Instant>,
    metrics: Option<ConnectionMetrics>,
    score_breaks: bool,
}

impl Session {
    /// Team assigned in the server welcome.
    pub fn team_id(&self) -> &str {
        &self.team_id
    }
    /// As host, apply a complete match configuration in the lobby. Fetch the defaults before editing
    /// field, teams, roster or timing.
    /// Returns the sent sequence. Read the subsequent acknowledgment or rejection with [`Self::next_event`].
    pub async fn configure_match(&mut self, config: MatchConfig) -> Result<u64, Error> {
        self.send(ClientMessage::ConfigureMatch(ConfigureMatchPayload {
            config,
        }))
        .await
    }
    /// As practice host, reset the arena with the supplied radius, movement stats and
    /// flagSpeedMultiplier. Released-stage presets have fixed stats.
    /// Returns the sent sequence. Read the subsequent acknowledgment or rejection with [`Self::next_event`].
    pub async fn reset_practice(&mut self, stats: PracticeUnitStats) -> Result<u64, Error> {
        self.send(ClientMessage::ResetPractice(ResetPracticePayload { stats }))
            .await
    }
    /// As host, start a standard match from its lobby. Check team readiness first if desired.
    /// Returns the sent sequence. Read the subsequent acknowledgment or rejection with [`Self::next_event`].
    pub async fn start_match(&mut self) -> Result<u64, Error> {
        self.send(ClientMessage::StartMatch(EmptyPayload {})).await
    }
    /// As host, pause a running standard match and retain the current field state.
    /// Returns the sent sequence. Read the subsequent acknowledgment or rejection with [`Self::next_event`].
    pub async fn pause_match(&mut self) -> Result<u64, Error> {
        self.send(ClientMessage::PauseMatch(EmptyPayload {})).await
    }
    /// As host, continue a paused standard match.
    /// Returns the sent sequence. Read the subsequent acknowledgment or rejection with [`Self::next_event`].
    pub async fn resume_match(&mut self) -> Result<u64, Error> {
        self.send(ClientMessage::ResumeMatch(EmptyPayload {})).await
    }
    /// As host, reset a standard match to its lobby, clearing scores and team readiness.
    /// Returns the sent sequence. Read the subsequent acknowledgment or rejection with [`Self::next_event`].
    pub async fn reset_match(&mut self) -> Result<u64, Error> {
        self.send(ClientMessage::ResetMatch(EmptyPayload {})).await
    }
    /// Read the next decoded message with its simulation tick. A recoverable server rejection
    /// arrives as [`ServerMessage::Error`]. A fatal rejection ends the session with
    /// [`Error::Rejected`]. A normal close returns `Ok(None)`.
    pub async fn next_event(&mut self) -> Result<Option<Event>, Error> {
        let result = self.receive().await;
        if result.is_err() {
            self.socket.take();
        }
        result
    }

    fn update_roster(&mut self, snapshot: Option<&StateSnapshot>) {
        let Some(owned) = &mut self.owned_units else {
            return;
        };
        owned.clear();
        if let Some(state) = snapshot {
            owned.extend(
                state
                    .units
                    .iter()
                    .filter(|unit| unit.team_id == self.team_id)
                    .map(|unit| unit.id.clone()),
            );
        }
    }

    async fn receive(&mut self) -> Result<Option<Event>, Error> {
        while let Some(message) = self.read().await? {
            let received_at = self.metrics.as_ref().map(|_| Instant::now());
            match message {
                Message::Text(text) => {
                    let envelope = parse_envelope(&text)?;
                    match &envelope.message {
                        ServerMessage::Welcome(_) => {
                            return Err(Error::protocol("duplicate welcome"));
                        }
                        ServerMessage::Error(error) if !error.recoverable => {
                            return Err(Error::Rejected(error.clone()));
                        }
                        // Do not race a terminal result with a final metrics write.
                        ServerMessage::MatchResult(_) => self.metrics = None,
                        ServerMessage::Error(error) if error.code == "match_finished" => {
                            self.metrics = None
                        }
                        ServerMessage::MatchConfig(_) => self.update_roster(None),
                        ServerMessage::StateSnapshot(snapshot) => {
                            self.tick = envelope.tick;
                            self.update_roster(Some(snapshot));
                        }
                        _ => {}
                    }
                    if let Some((metrics, now)) = self.metrics.as_mut().zip(received_at) {
                        match &envelope.message {
                            ServerMessage::StateSnapshot(snapshot) => {
                                metrics.snapshot(snapshot.phase == MatchPhase::Running, now)
                            }
                            ServerMessage::MatchConfig(_) => metrics.reset_snapshot(),
                            ServerMessage::ScoreBreak(payload) => {
                                metrics.countdown(payload.countdown.is_some());
                                if !self.score_breaks {
                                    continue;
                                }
                            }
                            ServerMessage::Ack(payload) => metrics.ack(
                                payload.acknowledged_sequence,
                                now,
                                payload.applied_tick.is_some(),
                            ),
                            ServerMessage::Error(payload) => {
                                if let Some(sequence) = payload.related_sequence {
                                    metrics.ack(sequence, now, false);
                                }
                            }
                            _ => {}
                        }
                        self.report_metrics(now).await?;
                    }
                    return Ok(Some(Event {
                        tick: envelope.tick,
                        message: envelope.message,
                    }));
                }
                Message::Binary(bytes) => match self.decoder.decode(&bytes)? {
                    Decoded::MissingBaseline => {
                        self.update_roster(None);
                        if self
                            .last_request
                            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
                        {
                            self.send(ClientMessage::RequestKeyframe(EmptyPayload {}))
                                .await?;
                            self.last_request = Some(Instant::now());
                        }
                    }
                    Decoded::Stale => {}
                    Decoded::Snapshot(tick, snapshot, keyframe) => {
                        self.tick = tick;
                        if keyframe {
                            self.update_roster(Some(&snapshot));
                        }
                        if let Some((metrics, now)) = self.metrics.as_mut().zip(received_at) {
                            metrics.snapshot(snapshot.phase == MatchPhase::Running, now);
                            self.report_metrics(now).await?;
                        }
                        return Ok(Some(Event {
                            tick,
                            message: ServerMessage::StateSnapshot(snapshot),
                        }));
                    }
                },
                _ => {}
            }
        }
        Ok(None)
    }

    async fn report_metrics(&mut self, now: Instant) -> Result<(), Error> {
        if let Some(report) = self
            .metrics
            .as_mut()
            .and_then(|metrics| metrics.take_report(now))
        {
            self.send(ClientMessage::ConnectionSamples(report)).await?;
        }
        Ok(())
    }

    async fn read(&mut self) -> Result<Option<Message>, Error> {
        let Some(socket) = &mut self.socket else {
            return Ok(None);
        };
        match socket.next().await {
            Some(Ok(Message::Close(frame))) => {
                // Tungstenite queues a close reply on receipt.
                socket.flush().await.map_err(Error::transport)?;
                self.socket.take();
                if let Some(frame) = frame
                    && frame.code != CloseCode::Normal
                    && frame.code != CloseCode::Status
                {
                    return Err(Error::transport(format!(
                        "WebSocket closed ({}): {}",
                        frame.code, frame.reason
                    )));
                }
                Ok(None)
            }
            Some(Ok(message)) => Ok(Some(message)),
            Some(Err(error)) => Err(Error::transport(error)),
            None => Err(Error::transport("WebSocket ended without a close frame")),
        }
    }

    /// Returns the sequence number used by ACKs and server rejections.
    async fn send(&mut self, message: ClientMessage) -> Result<u64, Error> {
        let socket = self.socket.as_mut().ok_or(Error::Closed)?;
        let sequence = self.sequence + 1;
        if sequence > MAX_WIRE_INTEGER {
            return Err(Error::protocol("sequence limit reached"));
        }
        let is_input = matches!(message, ClientMessage::UnitInputs(_));
        let text = serde_json::to_string(&ClientEnvelope {
            sequence,
            tick: self.tick,
            message,
        })
        .map_err(Error::protocol)?;
        self.sequence = sequence;
        if is_input && let Some(metrics) = &mut self.metrics {
            metrics.sent(sequence, Instant::now());
        }
        if let Err(error) = socket.send(Message::text(text)).await {
            self.socket.take();
            return Err(Error::transport(error));
        }
        Ok(sequence)
    }

    /// Send a batch for your team during running play, once per unit ID. Each axis must be finite and
    /// within [-1, 1]. Refresh active controls within 250 ms of simulation time and respect
    /// maxInputRateHz.
    /// Returns the sequence used by the input acknowledgment. Its `applied_tick` is the earliest
    /// eligible tick. A newer batch from the same team can supersede these inputs before then.
    /// Invalid axes and blank or duplicate IDs return [`Error::InvalidCommand`] before transmission.
    ///
    /// Hosted controllers automatically omit all-zero rows when every ID belongs to the current
    /// roster. An all-neutral batch still sends an empty list to release previous controls.
    /// Practice and unverified batches retain every row.
    pub async fn send_inputs(&mut self, mut inputs: Vec<UnitInput>) -> Result<u64, Error> {
        let mut ids = HashSet::new();
        for input in &inputs {
            if input.unit_id.trim().is_empty() || !input.is_valid() || !ids.insert(&input.unit_id) {
                return Err(Error::InvalidCommand(format!(
                    "invalid or duplicate input for '{}'",
                    input.unit_id
                )));
            }
        }
        if let Some(owned) = &self.owned_units
            && ids.len() <= owned.len()
            && ids.iter().all(|id| owned.contains(*id))
        {
            inputs.retain(|i| i.forward != 0.0 || i.lateral != 0.0 || i.turn != 0.0);
        }
        self.send(ClientMessage::UnitInputs(UnitInputsPayload { inputs }))
            .await
    }

    /// Set your team's lobby display name and unit names, starting positions and headings. Omitted fields keep
    /// their current values. During a round-ending countdown only formation changes are
    /// allowed.
    /// Returns the sent sequence. Read the subsequent acknowledgment or rejection with [`Self::next_event`].
    pub async fn configure_team(&mut self, setup: ConfigureTeamPayload) -> Result<u64, Error> {
        self.send(ClientMessage::ConfigureTeam(setup)).await
    }

    /// Set or clear your team's lobby readiness. In practice, setting true starts play,
    /// including after a reset.
    /// Returns the sent sequence. Read the subsequent acknowledgment or rejection with [`Self::next_event`].
    pub async fn set_team_ready(&mut self, ready: bool) -> Result<u64, Error> {
        self.send(ClientMessage::SetTeamReady(SetTeamReadyPayload { ready }))
            .await
    }

    /// Send a ping and return its connection-local sequence. Read [`Self::next_event`] for
    /// [`ServerMessage::Pong`] with the same nonce to measure round-trip time.
    pub async fn ping(&mut self, nonce: impl Into<String>) -> Result<u64, Error> {
        self.send(ClientMessage::Ping(PingPayload {
            nonce: nonce.into(),
        }))
        .await
    }

    /// Consume the session and send a normal WebSocket close. Reconnect with the reusable client to
    /// start a new session.
    pub async fn close(mut self) -> Result<(), Error> {
        if let Some(mut socket) = self.socket.take() {
            socket.close(None).await.map_err(Error::transport)?;
        }
        Ok(())
    }
}

fn parse_envelope(text: &str) -> Result<ServerEnvelope, Error> {
    let envelope: ServerEnvelope = serde_json::from_str(text).map_err(Error::protocol)?;
    if envelope.sequence == 0 {
        return Err(Error::protocol("invalid envelope sequence"));
    }
    match &envelope.message {
        ServerMessage::MatchConfig(config)
            if config.seed > MAX_WIRE_INTEGER
                || config.tick_rate_hz == 0
                || config.update_rate_hz == 0
                || config.max_input_rate_hz == 0 =>
        {
            Err(Error::protocol("invalid match configuration"))
        }
        ServerMessage::Ack(ack)
            if ack.acknowledged_sequence > MAX_WIRE_INTEGER
                || ack.applied_tick.is_some_and(|tick| tick > MAX_WIRE_INTEGER) =>
        {
            Err(Error::protocol("invalid acknowledgment"))
        }
        ServerMessage::ScoreBreak(ScoreBreakPayload {
            countdown: Some(countdown),
        }) if !(1..=5).contains(&countdown.seconds_remaining)
            || !(1..=MAX_TEAMS).contains(&countdown.team_ids.len())
            || countdown.team_ids.iter().any(String::is_empty) =>
        {
            Err(Error::protocol("invalid score countdown"))
        }
        ServerMessage::GameEvent(event) if !(1..=MAX_WIRE_INTEGER).contains(&event.event_id) => {
            Err(Error::protocol("invalid event ID"))
        }
        _ => Ok(envelope),
    }
}

#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod test_support;
