//! Account, arena and tournament operations using the same identity as the web app.
use super::{Client, HeaderMap};
use reqwest::{Method, Url, header};
use serde_json::{Value, json};
use std::{sync::Mutex, time::Duration};

#[derive(Debug, thiserror::Error)]
pub enum PlayerError {
    #[error("HTTP {status} ({code}): {message}")]
    Api {
        status: u16,
        code: String,
        message: String,
    },
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Socket(#[from] crate::Error),
}
type Result<T> = std::result::Result<T, PlayerError>;
pub struct PlayerClient {
    origin: Url,
    http: reqwest::Client,
    cookie: Mutex<Option<header::HeaderValue>>,
}

impl PlayerClient {
    pub fn new(server: &str) -> Result<Self> {
        let origin =
            Url::parse(server).map_err(|_| PlayerError::Invalid("Invalid server URL".into()))?;
        let local = matches!(origin.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if !origin.username().is_empty()
            || origin.password().is_some()
            || !(origin.scheme() == "https" || origin.scheme() == "http" && local)
        {
            return Err(PlayerError::Invalid(
                "Use HTTPS or a loopback development server".into(),
            ));
        }
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .build()?;
        Ok(Self {
            origin,
            http,
            cookie: Mutex::new(None),
        })
    }
    fn url(&self, path: &str) -> Result<Url> {
        let url = self
            .origin
            .join(path)
            .map_err(|_| PlayerError::Invalid("Invalid server path".into()))?;
        if url.origin() != self.origin.origin()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(PlayerError::Invalid("Unexpected server origin".into()));
        }
        Ok(url)
    }
    fn ws(&self, path: &str) -> Result<String> {
        let mut url = self.url(path)?;
        url.set_scheme(if url.scheme() == "https" { "wss" } else { "ws" })
            .map_err(|_| PlayerError::Invalid("Invalid socket URL".into()))?;
        Ok(url.into())
    }
    fn headers(&self) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::ORIGIN,
            self.origin
                .origin()
                .ascii_serialization()
                .parse()
                .expect("URL origin"),
        );
        if let Some(cookie) = self.cookie.lock().expect("session lock").clone() {
            headers.insert(header::COOKIE, cookie);
        }
        headers
    }
    async fn request(
        &self,
        method: Method,
        path: String,
        body: Option<Value>,
        extra: &[(&str, &str)],
    ) -> Result<Value> {
        let mut req = self
            .http
            .request(method, self.url(&format!("/api/v2/{path}"))?)
            .headers(self.headers());
        for &(name, value) in extra {
            req = req.header(name, value);
        }
        if let Some(body) = body {
            req = req.json(&body);
        }
        let res = req.send().await?;
        let status = res.status();
        if !status.is_success() {
            let error: Value = res.json().await.unwrap_or(Value::Null);
            return Err(PlayerError::Api {
                status: status.as_u16(),
                code: error["code"].as_str().unwrap_or("http_error").into(),
                message: error["message"].as_str().unwrap_or("Request failed").into(),
            });
        }
        for value in res.headers().get_all(header::SET_COOKIE) {
            if let Some(pair) = value.to_str().ok().and_then(|v| v.split(';').next())
                && let Some(token) = pair.strip_prefix("__Host-ptf-session=")
            {
                if token.is_empty() {
                    *self.cookie.lock().expect("session lock") = None;
                } else if token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
                    let mut cookie = header::HeaderValue::from_str(pair).expect("hex session");
                    cookie.set_sensitive(true);
                    *self.cookie.lock().expect("session lock") = Some(cookie);
                }
            }
        }
        let bytes = res.bytes().await?;
        if bytes.is_empty() {
            Ok(Value::Null)
        } else {
            serde_json::from_slice(&bytes).map_err(|e| PlayerError::Invalid(e.to_string()))
        }
    }
    pub fn host(&self, arena: &Value) -> Result<Client> {
        Ok(Client::host(
            self.ws(field(arena, "hostWebsocketPath")?)?,
            self.headers(),
        ))
    }
    pub fn controller(&self, grant: &Value) -> Result<Client> {
        Ok(Client::controller(
            self.ws(field(grant, "controllerWebsocketPath")?)?,
            field(grant, "teamId")?,
            field(grant, "credential")?,
        ))
    }
    pub fn match_controller(&self, arena: &Value, grant: &Value) -> Result<Client> {
        Ok(Client::controller(
            self.ws(field(arena, "controllerWebsocketPath")?)?,
            field(grant, "teamId")?,
            field(grant, "credential")?,
        ))
    }
    pub fn practice_controller(&self, arena: &Value, grant: Option<&Value>) -> Result<Client> {
        let credential = match grant {
            Some(grant) => field(grant, "credential")?,
            None => field(arena, "controllerCredential")?,
        };
        Ok(Client::practice(
            self.ws(field(arena, "controllerWebsocketPath")?)?,
            credential,
        ))
    }
    pub async fn joinable_matches(&self) -> Result<Vec<Value>> {
        let games = self.list_games().await?;
        Ok(games
            .as_array()
            .ok_or_else(|| PlayerError::Invalid("Expected game list".into()))?
            .iter()
            .filter(|g| {
                g["gameType"] == "match"
                    && g["playerJoining"]["phase"] == "lobby"
                    && g["playerJoining"]["openTeams"]
                        .as_array()
                        .is_some_and(|slots| !slots.is_empty())
            })
            .cloned()
            .collect())
    }
    pub async fn watch_link(&self, id: &str) -> Result<Url> {
        let link = self
            .request(
                Method::POST,
                format!("matches/{}/watch-link", seg(id)?),
                None,
                &[],
            )
            .await?;
        self.url(field(&link, "path")?)
    }
    pub async fn account(&self) -> Result<Value> {
        self.request(Method::GET, "account".into(), None, &[]).await
    }
    pub async fn signup(&self, email: &str, password: &str, code: &str) -> Result<Value> {
        self.request(
            Method::POST,
            "account/signup".into(),
            Some(json!({"email": email, "password": password, "code": code})),
            &[],
        )
        .await
    }
    pub async fn login(&self, email: &str, password: &str) -> Result<Value> {
        self.request(
            Method::POST,
            "account/login".into(),
            Some(json!({"email": email, "password": password})),
            &[],
        )
        .await
    }
    pub async fn logout(&self) -> Result<Value> {
        self.request(Method::POST, "account/logout".into(), None, &[])
            .await
    }
    pub async fn list_games(&self) -> Result<Value> {
        self.request(Method::GET, "games".into(), None, &[]).await
    }
    pub async fn owned_arenas(&self) -> Result<Value> {
        self.request(Method::GET, "arenas".into(), None, &[]).await
    }
    pub async fn match_defaults(&self) -> Result<Value> {
        self.request(Method::GET, "matches/default-config".into(), None, &[])
            .await
    }
    pub async fn create_match(&self, setup: &Value) -> Result<Value> {
        self.request(Method::POST, "matches".into(), Some(setup.clone()), &[])
            .await
    }
    pub async fn end_match(&self, id: &str) -> Result<Value> {
        self.request(Method::DELETE, format!("matches/{}", seg(id)?), None, &[])
            .await
    }
    pub async fn join_match(
        &self,
        id: &str,
        team_id: &str,
        name: &str,
        password: Option<&str>,
    ) -> Result<Value> {
        self.request(
            Method::POST,
            format!("matches/{}/player-team", seg(id)?),
            Some(json!({"teamId": team_id, "name": name, "password": password})),
            &[],
        )
        .await
    }
    pub async fn resume_team(&self, id: &str, claim_id: &str) -> Result<Value> {
        self.request(
            Method::PUT,
            format!("matches/{}/player-team", seg(id)?),
            Some(json!({"claimId": claim_id})),
            &[],
        )
        .await
    }
    pub async fn leave_team(&self, id: &str, claim_id: &str) -> Result<Value> {
        self.request(
            Method::DELETE,
            format!("matches/{}/player-team", seg(id)?),
            Some(json!({"claimId": claim_id})),
            &[],
        )
        .await
    }
    pub async fn rotate_credential(
        &self,
        id: &str,
        team_id: &str,
        version: Option<&str>,
    ) -> Result<Value> {
        let formatted;
        let headers = match version {
            Some("*") => vec![("if-none-match", "*")],
            Some(v) => {
                formatted = format!("\"{v}\"");
                vec![("if-match", formatted.as_str())]
            }
            None => vec![],
        };
        self.request(
            Method::PUT,
            format!(
                "matches/{}/controller-credentials/{}",
                seg(id)?,
                seg(team_id)?
            ),
            None,
            &headers,
        )
        .await
    }
    pub async fn release_credential(
        &self,
        id: &str,
        team_id: &str,
        version: &str,
    ) -> Result<Value> {
        let quoted = format!("\"{version}\"");
        self.request(
            Method::DELETE,
            format!(
                "matches/{}/controller-credentials/{}",
                seg(id)?,
                seg(team_id)?
            ),
            None,
            &[("if-match", &quoted)],
        )
        .await
    }
    pub async fn create_practice(&self, setup: &Value) -> Result<Value> {
        self.request(
            Method::POST,
            "practice-arenas".into(),
            Some(setup.clone()),
            &[],
        )
        .await
    }
    pub async fn end_practice(&self, id: &str) -> Result<Value> {
        self.request(
            Method::DELETE,
            format!("practice-arenas/{}", seg(id)?),
            None,
            &[],
        )
        .await
    }
    pub async fn rotate_practice_credential(&self, id: &str) -> Result<Value> {
        self.request(
            Method::PUT,
            format!("practice-arenas/{}/controller-credential", seg(id)?),
            None,
            &[],
        )
        .await
    }
    pub async fn list_tournaments(
        &self,
        archived: bool,
        offset: usize,
        limit: usize,
    ) -> Result<Value> {
        self.request(
            Method::GET,
            format!(
                "tournaments?archived={}&offset={}&limit={}",
                archived, offset, limit
            ),
            None,
            &[],
        )
        .await
    }
    pub async fn owned_tournament(&self) -> Result<Value> {
        self.request(Method::GET, "tournament".into(), None, &[])
            .await
    }
    pub async fn create_tournament(&self, setup: &Value) -> Result<Value> {
        self.request(Method::POST, "tournament".into(), Some(setup.clone()), &[])
            .await
    }
    pub async fn tournament(&self, id: &str, grant: Option<&str>) -> Result<Value> {
        let headers: Vec<_> = grant
            .map(|v| ("x-ptf-tournament-grant", v))
            .into_iter()
            .collect();
        self.request(
            Method::GET,
            format!("tournaments/{}", seg(id)?),
            None,
            &headers,
        )
        .await
    }
    pub async fn delete_tournament(&self, id: &str) -> Result<Value> {
        self.request(
            Method::DELETE,
            format!("tournaments/{}", seg(id)?),
            None,
            &[],
        )
        .await
    }
    pub async fn unlock_tournament(&self, id: &str, password: &str) -> Result<Value> {
        self.request(
            Method::POST,
            format!("tournaments/{}/unlock", seg(id)?),
            Some(json!({"password": password})),
            &[],
        )
        .await
    }
    pub async fn enter_event(&self, id: &str, name: &str) -> Result<Value> {
        self.enter_event_with_grant(id, name, None).await
    }
    pub async fn advance_stage(&self, id: &str, stage: usize) -> Result<Value> {
        self.request(
            Method::POST,
            format!("tournaments/{}/stages/{stage}/advance", seg(id)?),
            None,
            &[],
        )
        .await
    }
    pub async fn tournament_credential(&self, id: &str, replace: bool) -> Result<Value> {
        self.request(
            Method::POST,
            format!("tournaments/{}/credential", seg(id)?),
            Some(json!({"replace":replace})),
            &[],
        )
        .await
    }
    pub async fn enter_event_with_grant(
        &self,
        id: &str,
        name: &str,
        grant: Option<&str>,
    ) -> Result<Value> {
        let headers: Vec<_> = grant
            .map(|v| ("x-ptf-tournament-grant", v))
            .into_iter()
            .collect();
        self.request(
            Method::POST,
            format!("tournaments/{}/entry", seg(id)?),
            Some(json!({"name": name})),
            &headers,
        )
        .await
    }
    pub async fn lock_registration(&self, id: &str) -> Result<Value> {
        self.request(
            Method::POST,
            format!("tournaments/{}/registration/lock", seg(id)?),
            None,
            &[],
        )
        .await
    }
    pub async fn prepare_wave(&self, id: &str, stage: usize, fixture: usize) -> Result<Value> {
        self.request(
            Method::POST,
            format!("tournaments/{}/wave/prepare", seg(id)?),
            Some(json!({"stage": stage, "fixture": fixture})),
            &[],
        )
        .await
    }
    pub async fn start_wave(&self, id: &str, stage: usize, fixture: usize) -> Result<Value> {
        self.request(
            Method::POST,
            format!("tournaments/{}/wave/start", seg(id)?),
            Some(json!({"stage": stage, "fixture": fixture})),
            &[],
        )
        .await
    }
    pub async fn retry_event_fixture(
        &self,
        id: &str,
        stage: usize,
        fixture: usize,
    ) -> Result<Value> {
        self.request(
            Method::POST,
            format!("tournaments/{}/event/{}/{}/retry", seg(id)?, stage, fixture),
            None,
            &[],
        )
        .await
    }
    pub async fn participation(&self, id: &str) -> Result<Value> {
        self.request(
            Method::GET,
            format!("tournaments/{}/participation", seg(id)?),
            None,
            &[],
        )
        .await
    }
    /// Dispatches every snapshot/config to the controller for its current fixture.
    /// Drop the future to stop and close the controller.
    pub async fn run_tournament<F, P, S>(
        &self,
        id: &str,
        replace: bool,
        mut setup: S,
        mut play: F,
        mut progress: P,
    ) -> Result<Value>
    where
        F: AsyncFnMut(
            &mut crate::Session,
            crate::Event,
            &Value,
        ) -> std::result::Result<(), crate::Error>,
        P: FnMut(&Value),
        S: FnMut(&crate::protocol::StateSnapshot, &str) -> crate::protocol::ConfigureTeamPayload,
    {
        let mut previous = Value::Null;
        let mut tournament_grant = None;
        let mut connected: Option<(String, Client)> = None;
        let mut session: Option<crate::Session> = None;
        let mut lobby = LobbySetup::default();
        // Keep receiving game frames while the next HTTP poll is in flight.
        let poll = |delay| async move {
            tokio::time::sleep(delay).await;
            self.participation(id).await
        };
        let mut pending = Box::pin(poll(Duration::ZERO));
        loop {
            tokio::select! {
                result = &mut pending => {
                    pending = Box::pin(poll(Duration::from_secs(1)));
                    let state = match result {
                        Err(PlayerError::Api { status: 503, .. }) => continue,
                        other => other?,
                    };
                    if previous != state {
                        progress(&state);
                        previous = state;
                    }
                    if matches!(previous["status"].as_str(), Some("eliminated" | "complete")) {
                        return Ok(previous);
                    }
                    let next = previous["matchId"].as_str();
                    if next != connected.as_ref().map(|(id, _)| id.as_str()) {
                        session = None;
                        connected = None;
                        if let Some(next) = next {
                            let grant = if let Some(saved) = &tournament_grant {
                                Ok(Value::clone(saved))
                            } else {
                                self.tournament_credential(id, replace).await.inspect(|value| {
                                    tournament_grant = Some(value.clone());
                                })
                            };
                            match grant {
                                Ok(grant) => connected = Some((next.into(), self.controller(&grant)?)),
                                Err(PlayerError::Api { status: 404, .. }) => continue,
                                Err(error) => return Err(error),
                            }
                        }
                    }
                    if session.is_none() && let Some((match_id, client)) = &connected {
                        match client.connect().await {
                            Ok(socket) => {session = Some(socket); lobby = LobbySetup::default();}
                            Err(error) => {
                                if self.participation(id).await?["matchId"] == *match_id {
                                    return Err(error.into());
                                }
                            }
                        }
                    }
                }
                event = async { session.as_mut().expect("connected").next_event().await }, if session.is_some() => {
                    let socket = session.as_mut().expect("connected");
                    match event {
                        Ok(Some(event)) => {
                            let team = field(&previous, "teamId")?;
                            lobby.apply(socket, &event, &mut |snapshot| setup(snapshot, team)).await?;
                            play(socket, event, &previous).await?;
                        }
                        Ok(None) | Err(crate::Error::Transport(_)) => session = None,
                        Err(error) => return Err(error.into()),
                    }
                }
            }
        }
    }
}

/// Applies setup to the first lobby snapshot and signals readiness after its matching ACK.
#[derive(Default)]
pub struct LobbySetup {
    sequence: Option<u64>,
}
impl LobbySetup {
    pub async fn apply(
        &mut self,
        session: &mut crate::Session,
        event: &crate::Event,
        build: &mut impl FnMut(&crate::protocol::StateSnapshot) -> crate::protocol::ConfigureTeamPayload,
    ) -> std::result::Result<(), crate::Error> {
        use crate::protocol::{MatchPhase, ServerMessage};
        match &event.message {
            ServerMessage::StateSnapshot(state) if state.phase != MatchPhase::Lobby => {
                self.sequence = None
            }
            ServerMessage::StateSnapshot(state) if self.sequence.is_none() => {
                self.sequence = Some(session.configure_team(build(state)).await?);
            }
            ServerMessage::Ack(ack) if self.sequence == Some(ack.acknowledged_sequence) => {
                session.set_team_ready(true).await?;
            }
            ServerMessage::Error(error)
                if self.sequence.is_some() && self.sequence == error.related_sequence =>
            {
                return Err(crate::Error::Rejected(error.clone()));
            }
            _ => {}
        }
        Ok(())
    }
}
fn field<'a>(object: &'a Value, key: &str) -> Result<&'a str> {
    object[key]
        .as_str()
        .ok_or_else(|| PlayerError::Invalid(format!("Missing field {key}")))
}
fn seg(value: &str) -> Result<String> {
    if matches!(value, "" | "." | "..") {
        return Err(PlayerError::Invalid("Invalid identifier".into()));
    }
    Ok(
        percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC)
            .to_string(),
    )
}
