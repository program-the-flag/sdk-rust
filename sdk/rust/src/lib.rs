//! Tokio WebSocket client for hosted teams and private practice arenas.
pub mod player;
mod state;

pub use program_the_flag_protocol as protocol;
pub use tokio_tungstenite::tungstenite::http::HeaderMap;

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

const MAX_MESSAGE_BYTES: usize = 128 * 1024;
const CONTROLLER_CREDENTIAL_HEADER: &str = "x-ptf-controller-credential";
const CONTROLLER_TEAM_HEADER: &str = "x-ptf-team-id";
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("transport error: {0}")]
    Transport(String),
    #[error("WebSocket handshake rejected with HTTP {0}")]
    Handshake(u16),
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("{code}: {message}", code = .0.code, message = .0.message)]
    Rejected(ErrorPayload),
    #[error("invalid command: {0}")]
    InvalidCommand(String),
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

#[derive(Default)]
pub struct ConnectOptions {
    pub headers: HeaderMap,
    pub score_breaks: bool,
}

/// Reusable join credentials. Each successful connect creates an independent session.
pub struct Client {
    url: String,
    join: JoinPayload,
    headers: HeaderMap,
}

impl Client {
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

    pub fn practice(url: impl Into<String>, credential: impl Into<String>) -> Self {
        Self::new(url.into(), SessionRole::Practice, None, credential.into())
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

    pub fn with_client_name(mut self, name: impl Into<String>) -> Self {
        self.join.client_name = Some(name.into());
        self
    }

    pub fn team_id(&self) -> &str {
        self.join.team_id.as_deref().unwrap_or("player")
    }

    pub async fn connect(&self) -> Result<Session, Error> {
        self.connect_with(ConnectOptions::default()).await
    }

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
        uri.path_and_query = Some(
            format!("{path}{separator}stateFrameVersion=2")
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
                HeaderValue::from_static("ptf-score-break-v2, ptf-score-break"),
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
        let mut session = Session {
            socket: Some(socket),
            sequence: 0,
            tick: 0,
            decoder: Decoder::default(),
            last_request: None,
        };
        session.send(ClientMessage::Join(self.join.clone())).await?;
        while let Some(message) = session.read().await? {
            match message {
                Message::Text(text) => {
                    let envelope = parse_envelope(&text)?;
                    match envelope.message {
                        ServerMessage::Welcome(welcome)
                            if !welcome.connection_id.is_empty()
                                && welcome.role == self.join.role
                                && welcome.team_id.as_deref()
                                    == (self.join.role != SessionRole::Host)
                                        .then(|| self.team_id()) =>
                        {
                            session.tick = envelope.tick;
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
    pub tick: u64,
    pub message: ServerMessage,
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub struct Session {
    socket: Option<Socket>,
    sequence: u64,
    tick: u64,
    decoder: Decoder,
    last_request: Option<Instant>,
}

impl Session {
    pub async fn configure_match(&mut self, config: MatchConfig) -> Result<u64, Error> {
        self.send(ClientMessage::ConfigureMatch(ConfigureMatchPayload {
            config,
        }))
        .await
    }
    pub async fn reset_practice(&mut self, stats: PracticeUnitStats) -> Result<u64, Error> {
        self.send(ClientMessage::ResetPractice(ResetPracticePayload { stats }))
            .await
    }
    pub async fn start_match(&mut self) -> Result<u64, Error> {
        self.send(ClientMessage::StartMatch(EmptyPayload {})).await
    }
    pub async fn pause_match(&mut self) -> Result<u64, Error> {
        self.send(ClientMessage::PauseMatch(EmptyPayload {})).await
    }
    pub async fn resume_match(&mut self) -> Result<u64, Error> {
        self.send(ClientMessage::ResumeMatch(EmptyPayload {})).await
    }
    pub async fn reset_match(&mut self) -> Result<u64, Error> {
        self.send(ClientMessage::ResetMatch(EmptyPayload {})).await
    }
    /// Returns None after normal closure. A fatal error terminates this session.
    pub async fn next_event(&mut self) -> Result<Option<Event>, Error> {
        let result = self.receive().await;
        if result.is_err() {
            self.socket.take();
        }
        result
    }

    async fn receive(&mut self) -> Result<Option<Event>, Error> {
        while let Some(message) = self.read().await? {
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
                        ServerMessage::StateSnapshot(_) => self.tick = envelope.tick,
                        _ => {}
                    }
                    return Ok(Some(Event {
                        tick: envelope.tick,
                        message: envelope.message,
                    }));
                }
                Message::Binary(bytes) => match self.decoder.decode(&bytes)? {
                    Decoded::MissingBaseline => {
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
                    Decoded::Snapshot(tick, snapshot) => {
                        self.tick = tick;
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
        let text = serde_json::to_string(&ClientEnvelope {
            protocol_version: PROTOCOL_VERSION,
            sequence,
            tick: self.tick,
            message,
        })
        .map_err(Error::protocol)?;
        self.sequence = sequence;
        if let Err(error) = socket.send(Message::text(text)).await {
            self.socket.take();
            return Err(Error::transport(error));
        }
        Ok(sequence)
    }

    pub async fn send_inputs(&mut self, inputs: Vec<UnitInput>) -> Result<u64, Error> {
        let mut ids = HashSet::new();
        for input in &inputs {
            if input.unit_id.trim().is_empty() || !input.is_valid() || !ids.insert(&input.unit_id) {
                return Err(Error::InvalidCommand(format!(
                    "invalid or duplicate input for '{}'",
                    input.unit_id
                )));
            }
        }
        self.send(ClientMessage::UnitInputs(UnitInputsPayload { inputs }))
            .await
    }

    pub async fn configure_team(&mut self, setup: ConfigureTeamPayload) -> Result<u64, Error> {
        self.send(ClientMessage::ConfigureTeam(setup)).await
    }

    pub async fn set_team_ready(&mut self, ready: bool) -> Result<u64, Error> {
        self.send(ClientMessage::SetTeamReady(SetTeamReadyPayload { ready }))
            .await
    }

    pub async fn ping(&mut self, nonce: impl Into<String>) -> Result<u64, Error> {
        self.send(ClientMessage::Ping(PingPayload {
            nonce: nonce.into(),
        }))
        .await
    }

    pub async fn close(mut self) -> Result<(), Error> {
        if let Some(mut socket) = self.socket.take() {
            socket.close(None).await.map_err(Error::transport)?;
        }
        Ok(())
    }
}

fn parse_envelope(text: &str) -> Result<ServerEnvelope, Error> {
    let envelope: ServerEnvelope = serde_json::from_str(text).map_err(Error::protocol)?;
    if envelope.protocol_version != PROTOCOL_VERSION || envelope.sequence == 0 {
        return Err(Error::protocol("invalid envelope version or sequence"));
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
