//! Account, arena and tournament operations using the same identity as the web app.
use super::{Client, HeaderMap};
use reqwest::{Method, Url, header};
use serde_json::{Value, json};
use std::{sync::Mutex, time::Duration};

/// Failure to perform an account, arena or tournament operation.
#[derive(Debug, thiserror::Error)]
pub enum PlayerError {
    /// The game service rejected the request with an HTTP status and game error code.
    #[error("HTTP {status} ({code}): {message}")]
    Api {
        /// HTTP status returned by the game service.
        status: u16,
        /// Machine-readable server error code.
        code: String,
        /// Human-readable description for display or diagnostics.
        message: String,
    },
    /// The HTTP request or response failed at the transport layer.
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    /// The server URL, supplied identifier or response data was invalid.
    #[error("{0}")]
    Invalid(String),
    /// An underlying controller connection failed.
    #[error(transparent)]
    Socket(#[from] crate::Error),
}
type Result<T> = std::result::Result<T, PlayerError>;
/// Account client for discovery, hosting, team reservations and tournament entry. One instance
/// retains one session in memory.
pub struct PlayerClient {
    origin: Url,
    http: reqwest::Client,
    cookie: Mutex<Option<header::HeaderValue>>,
    capacity_retry: Option<Box<dyn Fn(Duration) + Send + Sync>>,
}

impl PlayerClient {
    /// Create an account client for an HTTPS game origin or HTTP loopback development server. Returns
    /// an error for an invalid or insecure origin.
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
            capacity_retry: None,
        })
    }
    /// Report the wait before a match or Practice creation retries after a capacity rejection.
    pub fn on_capacity_retry(&mut self, listener: impl Fn(Duration) + Send + Sync + 'static) {
        self.capacity_retry = Some(Box::new(listener));
    }
    /// Canonical origin used for credentials and for resolving API-provided paths.
    pub fn origin(&self) -> String {
        self.origin.origin().ascii_serialization()
    }

    /// The opaque account session. Treat this value like a password.
    pub fn export_session(&self) -> Option<String> {
        self.cookie
            .lock()
            .expect("session lock")
            .as_ref()
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("__Host-ptf-session="))
            .map(str::to_owned)
    }

    /// Import a session from storage scoped to this origin. Check its identity with
    /// `account` before using it. Passing None clears the local session.
    pub fn import_session(&self, token: Option<&str>) -> Result<()> {
        let cookie = token
            .map(|token| {
                if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(PlayerError::Invalid("Invalid account session".into()));
                }
                let mut cookie =
                    header::HeaderValue::from_str(&format!("__Host-ptf-session={token}"))
                        .expect("validated session");
                cookie.set_sensitive(true);
                Ok(cookie)
            })
            .transpose()?;
        *self.cookie.lock().expect("session lock") = cookie;
        Ok(())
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
    /// Resolve a server-provided controller path without crossing origins.
    pub fn websocket_url(&self, path: &str) -> Result<String> {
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
        let creating =
            method == Method::POST && matches!(path.as_str(), "matches" | "practice-arenas");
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
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        let res = loop {
            let res = req
                .try_clone()
                .expect("JSON request is reusable")
                .send()
                .await?;
            let status = res.status();
            if status.is_success() {
                break res;
            }
            let seconds = res
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
                .unwrap_or(5);
            let error: Value = res.json().await.unwrap_or(Value::Null);
            if creating
                && status.as_u16() == 503
                && error["code"] == "cpu_capacity"
                && (1..=30).contains(&seconds)
                && tokio::time::Instant::now() + Duration::from_secs(seconds) <= deadline
            {
                let wait = Duration::from_secs(seconds);
                if let Some(listener) = &self.capacity_retry {
                    listener(wait);
                }
                tokio::time::sleep(wait).await;
                if tokio::time::Instant::now() < deadline {
                    continue;
                }
            }
            return Err(PlayerError::Api {
                status: status.as_u16(),
                code: error["code"].as_str().unwrap_or("http_error").into(),
                message: error["message"].as_str().unwrap_or("Request failed").into(),
            });
        };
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
    /// Create a host socket from an owned arena's hostWebsocketPath and the current account session.
    /// Connect it before sending host commands.
    pub fn host(&self, arena: &Value) -> Result<Client> {
        Ok(Client::host(
            self.websocket_url(field(arena, "hostWebsocketPath")?)?,
            self.headers(),
        ))
    }
    /// Create a team socket from a reservation or tournament grant containing
    /// controllerWebsocketPath, teamId and credential.
    pub fn controller(&self, grant: &Value) -> Result<Client> {
        Ok(Client::controller(
            self.websocket_url(field(grant, "controllerWebsocketPath")?)?,
            field(grant, "teamId")?,
            field(grant, "credential")?,
        ))
    }
    /// Create the player socket from a new practice arena's controllerWebsocketPath and
    /// controllerCredential, or supply a rotated grant with credential when resuming.
    pub fn practice_controller(&self, arena: &Value, grant: Option<&Value>) -> Result<Client> {
        let credential = match grant {
            Some(grant) => field(grant, "credential")?,
            None => field(arena, "controllerCredential")?,
        };
        Ok(Client::practice(
            self.websocket_url(field(arena, "controllerWebsocketPath")?)?,
            credential,
        ))
    }
    /// List lobbies where this account can reserve a team. Pass the gameId to `join_match`.
    /// The server assigns an open team. Use `list_games` to find existing reservations.
    pub async fn joinable_matches(&self) -> Result<Vec<Value>> {
        let games = self.list_games().await?;
        Ok(games
            .as_array()
            .ok_or_else(|| PlayerError::Invalid("Expected game list".into()))?
            .iter()
            .filter(|g| {
                g["gameType"] == "match"
                    && g["playerJoining"]["phase"] == "lobby"
                    && g["playerJoining"]["ownTeam"].is_null()
                    && g["playerJoining"]["openTeams"]
                        .as_array()
                        .is_some_and(|slots| !slots.is_empty())
            })
            .cloned()
            .collect())
    }
    /// Mint a single-use spectator URL for a match you own, reserved, or play in a live fixture.
    /// Share the entire URL including its fragment. An unused link expires after five minutes.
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
    /// Read account status, including enabled, signedIn and eventOrganizer. Call before prompting for
    /// credentials.
    pub async fn account(&self) -> Result<Value> {
        self.request(Method::GET, "account".into(), None, &[]).await
    }
    /// Register with email, password and beta code, and retain the new session in this client.
    /// Success has an empty response body.
    pub async fn signup(&self, email: &str, password: &str, code: &str) -> Result<Value> {
        self.request(
            Method::POST,
            "account/signup".into(),
            Some(json!({"email": email, "password": password, "code": code})),
            &[],
        )
        .await
    }
    /// Sign in with email and password and retain the session in memory for subsequent account and
    /// host requests. Success has an empty response body.
    pub async fn login(&self, email: &str, password: &str) -> Result<Value> {
        self.request(
            Method::POST,
            "account/login".into(),
            Some(json!({"email": email, "password": password})),
            &[],
        )
        .await
    }
    /// End the account session and clear its cookie. Success has an empty response body.
    pub async fn logout(&self) -> Result<Value> {
        self.request(Method::POST, "account/logout".into(), None, &[])
            .await
    }
    /// List visible games with gameId, gameType, visibility, player and spectator counts, and
    /// available joining or viewing paths.
    pub async fn list_games(&self) -> Result<Value> {
        self.request(Method::GET, "games".into(), None, &[]).await
    }
    /// List arenas owned by this account with arenaId, kind, socket paths and team credential
    /// versions. Use these to resume hosting or reopen a team.
    pub async fn owned_arenas(&self) -> Result<Value> {
        self.request(Method::GET, "arenas".into(), None, &[]).await
    }
    /// Fetch the complete default match configuration, including field, teams, roster and rates. Use
    /// it as the starting configuration for a new match.
    pub async fn match_defaults(&self) -> Result<Value> {
        self.request(Method::GET, "matches/default-config".into(), None, &[])
            .await
    }
    /// Host a match with explicit access and optional configuration. To reserve a team for this account,
    /// include `"claimTeam": {}` or `"claimTeam": {"name": "Owls"}`. The returned `playerTeam`
    /// grant contains the assigned teamId.
    pub async fn create_match(&self, setup: &Value) -> Result<Value> {
        self.request(Method::POST, "matches".into(), Some(setup.clone()), &[])
            .await
    }
    /// Close the match identified by matchId and release the owner's hosting slot. Success has an
    /// empty response body.
    pub async fn end_match(&self, id: &str) -> Result<Value> {
        self.request(Method::DELETE, format!("matches/{}", seg(id)?), None, &[])
            .await
    }
    /// Reserve the first open external team in a match lobby using an optional display name and the private match password if
    /// required. Returns teamId, name, claimId, controllerWebsocketPath and credential.
    pub async fn join_match(
        &self,
        id: &str,
        name: Option<&str>,
        password: Option<&str>,
    ) -> Result<Value> {
        self.request(
            Method::POST,
            format!("matches/{}/player-team", seg(id)?),
            Some(json!({"name": name, "password": password})),
            &[],
        )
        .await
    }
    /// Get a terminal key for your disconnected team using its current claimId.
    /// This replaces any previous terminal key and preserves the original controller key.
    pub async fn connect_team(&self, id: &str, claim_id: &str) -> Result<Value> {
        self.request(
            Method::POST,
            format!("matches/{}/player-team/connect", seg(id)?),
            Some(json!({"claimId": claim_id})),
            &[],
        )
        .await
    }
    /// Recover your reservation using the match ID and current claimId. Save the returned replacement
    /// claimId and credential for subsequent calls.
    pub async fn resume_team(&self, id: &str, claim_id: &str) -> Result<Value> {
        self.request(
            Method::PUT,
            format!("matches/{}/player-team", seg(id)?),
            Some(json!({"claimId": claim_id})),
            &[],
        )
        .await
    }
    /// Release your lobby reservation using the match ID and current claimId. Success has an empty
    /// response body.
    pub async fn leave_team(&self, id: &str, claim_id: &str) -> Result<Value> {
        self.request(
            Method::DELETE,
            format!("matches/{}/player-team", seg(id)?),
            Some(json!({"claimId": claim_id})),
            &[],
        )
        .await
    }
    /// As owner of a lobby, reopen a team slot using its current
    /// `credentialVersion`. A stale version fails the precondition. Success has an empty body.
    pub async fn reopen_team(&self, id: &str, team_id: &str, version: &str) -> Result<Value> {
        let quoted = format!("\"{version}\"");
        self.request(
            Method::DELETE,
            format!("matches/{}/teams/{}/reservation", seg(id)?, seg(team_id)?),
            None,
            &[("if-match", &quoted)],
        )
        .await
    }
    /// Discover curated exercises. Pass the selected id as presetId to create_practice.
    pub async fn practice_presets(&self) -> Result<Value> {
        self.request(Method::GET, "practice-arenas/presets".into(), None, &[])
            .await
    }

    /// List built-in Online Practice fields by id and display name.
    pub async fn practice_maps(&self) -> Result<Value> {
        self.request(Method::GET, "practice-arenas/maps".into(), None, &[])
            .await
    }

    /// Preview runners per team for the default roster or a released tournament stage and side.
    pub async fn practice_roster_size(
        &self,
        preset: Option<(&str, usize, usize)>,
        grant: Option<&str>,
    ) -> Result<u64> {
        let mut path = String::from("practice-arenas/roster-size");
        if let Some((id, stage, side)) = preset {
            path.push_str(&format!(
                "?tournamentId={}&stage={stage}&side={side}",
                seg(id)?
            ));
        }
        let headers: Vec<_> = grant
            .map(|v| ("x-ptf-tournament-grant", v))
            .into_iter()
            .collect();
        self.request(Method::GET, path, None, &headers)
            .await?
            .as_u64()
            .ok_or_else(|| PlayerError::Invalid("Invalid Practice roster size".into()))
    }

    /// Create a practice lobby. Supply an empty object for the scripted course or exactly one
    /// of `presetId` for an exercise, `mapId` for a built-in field or `preset` for a released
    /// tournament stage. The controller must signal readiness to start. Returns arenaId,
    /// hostWebsocketPath, controllerWebsocketPath and controllerCredential.
    /// For 1v1, a built-in field or a released stage, set `opponent` to `cpu_advanced`
    /// or `cpu_xtreme` for a stronger opponent. The default is `cpu`.
    pub async fn create_practice(&self, setup: &Value) -> Result<Value> {
        self.create_practice_with_grant(setup, None).await
    }

    /// Create a practice lobby using a private tournament's unlock grant when required.
    pub async fn create_practice_with_grant(
        &self,
        setup: &Value,
        grant: Option<&str>,
    ) -> Result<Value> {
        let headers: Vec<_> = grant
            .map(|v| ("x-ptf-tournament-grant", v))
            .into_iter()
            .collect();
        self.request(
            Method::POST,
            "practice-arenas".into(),
            Some(setup.clone()),
            &headers,
        )
        .await
    }
    /// Read authoritative counters for the current hosted Practice run.
    pub async fn practice_summary(&self, id: &str) -> Result<Value> {
        self.request(
            Method::GET,
            format!("practice-arenas/{}/summary", seg(id)?),
            None,
            &[],
        )
        .await
    }

    /// Close the practice arena identified by arenaId and release the owner's slot. Success has an
    /// empty response body.
    pub async fn end_practice(&self, id: &str) -> Result<Value> {
        self.request(
            Method::DELETE,
            format!("practice-arenas/{}", seg(id)?),
            None,
            &[],
        )
        .await
    }
    /// Replace the owned practice arena's controller key. Pass the returned credential and the owned
    /// arena to the practice controller factory.
    pub async fn rotate_practice_credential(&self, id: &str) -> Result<Value> {
        self.request(
            Method::PUT,
            format!("practice-arenas/{}/controller-credential", seg(id)?),
            None,
            &[],
        )
        .await
    }
    /// List tournament summaries (id, title, visibility and registration state). Select the active or
    /// archived list and paginate with offset and limit.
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
    /// Read the active tournament hosted by this account, or JSON null when there is none.
    pub async fn owned_tournament(&self) -> Result<Value> {
        self.request(Method::GET, "tournament".into(), None, &[])
            .await
    }
    /// As organizer, create an event with a title, four entries in `event.stages`, optional
    /// `event.manualAdvancement`, `event.format`, `event.standaloneGrandFinal`, `event.placementPreset` and access settings. Returns the tournament, including id, config and rounds.
    /// Stage settings accept only `seed`, `tickRateHz`, `updateRateHz`, `maxInputRateHz`,
    /// `jailLockSeconds`, `jailbreakCooldownSeconds` and `roster`. Use the stage's `map` for geometry.
    pub async fn create_tournament(&self, setup: &Value) -> Result<Value> {
        self.request(Method::POST, "tournament".into(), Some(setup.clone()), &[])
            .await
    }
    /// Read bracket detail including tournament, myTeam, standings, activeWave, releasedStages and
    /// liveFixtures. Supply an unlock grant when private access requires it.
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
    /// As organizer, end and archive the tournament by ID. Success has an empty response body.
    pub async fn delete_tournament(&self, id: &str) -> Result<Value> {
        self.request(
            Method::DELETE,
            format!("tournaments/{}", seg(id)?),
            None,
            &[],
        )
        .await
    }
    /// Exchange a private tournament password for a spectator/entry grant and its expiresInSeconds
    /// lifetime.
    pub async fn unlock_tournament(&self, id: &str, password: &str) -> Result<Value> {
        self.request(
            Method::POST,
            format!("tournaments/{}/unlock", seg(id)?),
            Some(json!({"password": password})),
            &[],
        )
        .await
    }
    /// Register the signed-in account's team under the supplied display name while registration is
    /// open. Returns updated bracket detail.
    pub async fn enter_event(&self, id: &str, name: &str) -> Result<Value> {
        self.enter_event_with_grant(id, name, None).await
    }
    /// As organizer, release the pending zero-based stage in a manually advanced event. Returns
    /// updated bracket detail.
    pub async fn advance_stage(&self, id: &str, stage: usize) -> Result<Value> {
        self.request(
            Method::POST,
            format!("tournaments/{}/stages/{stage}/advance", seg(id)?),
            None,
            &[],
        )
        .await
    }
    /// Issue a reusable controller grant for your entrant with teamId, credential and
    /// controllerWebsocketPath. Request replacement only to revoke a previously issued key.
    pub async fn tournament_credential(&self, id: &str, replace: bool) -> Result<Value> {
        self.request(
            Method::POST,
            format!("tournaments/{}/credential", seg(id)?),
            Some(json!({"replace":replace})),
            &[],
        )
        .await
    }
    /// Register a team with an optional private tournament unlock grant. Returns updated bracket
    /// detail, including myTeam.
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
    /// As organizer, close registration and draw the event groups. Returns updated bracket detail.
    pub async fn lock_registration(&self, id: &str) -> Result<Value> {
        self.request(
            Method::POST,
            format!("tournaments/{}/registration/lock", seg(id)?),
            None,
            &[],
        )
        .await
    }
    /// As organizer, provision the next wave's fixture arenas using its zero-based stage and a
    /// fixture index from activeWave. Returns updated bracket detail.
    pub async fn prepare_wave(&self, id: &str, stage: usize, fixture: usize) -> Result<Value> {
        self.request(
            Method::POST,
            format!("tournaments/{}/wave/prepare", seg(id)?),
            Some(json!({"stage": stage, "fixture": fixture})),
            &[],
        )
        .await
    }
    /// As organizer, start the prepared wave using its zero-based stage and fixture index. Returns
    /// updated bracket detail.
    pub async fn start_wave(&self, id: &str, stage: usize, fixture: usize) -> Result<Value> {
        self.request(
            Method::POST,
            format!("tournaments/{}/wave/start", seg(id)?),
            Some(json!({"stage": stage, "fixture": fixture})),
            &[],
        )
        .await
    }
    /// As organizer, request a retry for the specified zero-based stage and fixture index. Returns
    /// updated bracket detail.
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
    /// Read your entrant's teamId, status, current matchId (when assigned), results and champion. Use
    /// it to follow the same team across fixtures.
    pub async fn participation(&self, id: &str) -> Result<Value> {
        self.request(
            Method::GET,
            format!("tournaments/{}/participation", seg(id)?),
            None,
            &[],
        )
        .await
    }
    /// Follow the entrant across fixtures and return the final participation JSON. setup builds the
    /// roster setup, play receives session events and participation, and progress receives changes.
    /// Set replace to revoke an existing key. Drop the future to stop and close the controller.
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

#[derive(Default, PartialEq)]
enum ResetOrder {
    #[default]
    Unpaired,
    EventFirst,
    SnapshotFirst,
}

/// Applies setup to the first lobby snapshot and signals readiness after its matching ACK.
#[derive(Default)]
pub struct LobbySetup {
    expecting_config_frame: bool,
    reported_ready: bool,
    reset_order: ResetOrder,
    sequence: Option<u64>,
    ready_sequence: Option<u64>,
    ready: bool,
}
impl LobbySetup {
    /// True after the server acknowledges readiness for this lobby.
    pub fn is_ready(&self) -> bool {
        self.ready
    }

    /// Feed each event from the same session into this helper. It sends setup for the first lobby
    /// roster, readies the team on its matching ACK and returns a matching rejection as an error.
    pub async fn apply(
        &mut self,
        session: &mut crate::Session,
        event: &crate::Event,
        build: &mut impl FnMut(&crate::protocol::StateSnapshot) -> crate::protocol::ConfigureTeamPayload,
    ) -> std::result::Result<(), crate::Error> {
        use crate::protocol::{MatchPhase, ServerMessage};
        match &event.message {
            ServerMessage::MatchConfig(config) => {
                let ready = config
                    .team_setup
                    .get(&session.team_id)
                    .is_some_and(|team| team.ready == Some(true));
                if self.reported_ready && !ready {
                    self.sequence = None;
                    self.ready_sequence = None;
                    self.ready = false;
                }
                self.reported_ready = ready;
                self.expecting_config_frame = true;
            }
            ServerMessage::GameEvent(event)
                if event.kind == crate::protocol::GameEventKind::MatchReset =>
            {
                // Keep a setup sent by the new lobby frame if the hosted reset event arrived late.
                if self.expecting_config_frame || self.reset_order != ResetOrder::SnapshotFirst {
                    *self = Self {
                        reset_order: ResetOrder::EventFirst,
                        ..Default::default()
                    };
                } else {
                    self.reset_order = ResetOrder::Unpaired;
                }
            }
            ServerMessage::StateSnapshot(state) => {
                self.expecting_config_frame = false;
                if state.phase != MatchPhase::Lobby {
                    *self = Self::default();
                } else if self.sequence.is_none() {
                    self.sequence = Some(session.configure_team(build(state)).await?);
                    self.reset_order = if self.reset_order == ResetOrder::EventFirst {
                        ResetOrder::Unpaired
                    } else {
                        ResetOrder::SnapshotFirst
                    };
                }
            }
            ServerMessage::Ack(ack) if self.sequence == Some(ack.acknowledged_sequence) => {
                self.ready_sequence = Some(session.set_team_ready(true).await?);
            }
            ServerMessage::Ack(ack) if self.ready_sequence == Some(ack.acknowledged_sequence) => {
                self.ready = true;
            }
            ServerMessage::Error(error)
                if error.related_sequence.is_some()
                    && (self.sequence == error.related_sequence
                        || self.ready_sequence == error.related_sequence) =>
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

#[cfg(test)]
mod session_tests {
    use super::*;

    #[test]
    fn invalid_session_cannot_replace_a_valid_import() {
        let player = PlayerClient::new("https://example.test/").unwrap();
        let token = "a".repeat(64);
        player.import_session(Some(&token)).unwrap();
        assert!(player.import_session(Some("token\r\n")).is_err());
        assert_eq!(player.export_session(), Some(token));
        assert!(player.websocket_url("https://different.test/ws").is_err());
        player.import_session(None).unwrap();
        assert!(player.export_session().is_none());
    }
}
