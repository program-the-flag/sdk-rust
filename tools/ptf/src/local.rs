//! Browser-hosted matches. The terminal owns local processes and relays their normal controller sockets.
use crate::{
    Result,
    bot::{Bot, Connection, Journal, Process},
    err,
};
use clap::Args;
use futures_util::{SinkExt, StreamExt};
use program_the_flag_sdk::local_practice::Listener;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    net::TcpListener,
    sync::{mpsc, watch},
    task::JoinHandle,
    time::timeout,
};
use tokio_tungstenite::{
    accept_hdr_async_with_config,
    tungstenite::{
        Message,
        handshake::server::{Request, Response},
        protocol::WebSocketConfig,
    },
};
use url::Url;
use zeroize::Zeroizing;

#[derive(Args, Default)]
pub struct Options {
    /// Start the browser's default match against the CPU with your selected controller.
    #[arg(long = "default", conflicts_with_all = ["attach", "config", "bot", "preset", "advanced", "xtreme"])]
    pub default_match: bool,
    /// Browser lobby invitation supplied by the Local Practice page.
    #[arg(long)]
    pub attach: Option<String>,
    /// Open a curated exercise with your selected controller.
    #[arg(long, conflicts_with_all = ["attach","config","bot"])]
    pub preset: Option<String>,
    /// Use CPU - Advanced for a competitive preset.
    #[arg(long, requires = "preset")]
    pub advanced: bool,
    /// Use xtreme-CPU for a competitive preset.
    #[arg(long, requires = "preset", conflicts_with = "advanced")]
    pub xtreme: bool,
    /// Preload a hosted match configuration JSON file in the browser.
    #[arg(long)]
    pub config: Option<PathBuf>,
    /// Assign a trusted bot project to a team. Repeat for additional teams.
    #[arg(long, value_name = "TEAM=PATH")]
    pub bot: Vec<String>,
    /// Origin serving the Local Practice page.
    #[arg(long)]
    pub origin: Option<String>,
}

#[derive(Clone, Deserialize, PartialEq)]
pub struct Team {
    pub id: String,
    pub name: String,
    pub cpu: bool,
    #[serde(rename = "controllerType")]
    pub controller_type: Option<program_the_flag_sdk::protocol::ControllerType>,
    pub connected: bool,
    pub ready: bool,
    #[serde(rename = "connectionNumber")]
    connection_number: Option<u64>,
    managed: Option<bool>,
    invite: Option<String>,
}

impl Team {
    fn confirms_launch(&self, phase: &str, previous: Option<u64>) -> bool {
        // Older browsers only report connected/ready. Stop already observed a disconnect.
        self.connected
            && self.managed != Some(false)
            && (previous.is_none() || self.connection_number > previous)
            && (self.ready || matches!(phase, "running" | "paused"))
    }
}

#[derive(Default, Clone, Deserialize, PartialEq)]
pub struct Lobby {
    pub teams: Vec<Team>,
    pub phase: String,
    pub watch: String,
    #[serde(rename = "playerTeam")]
    pub player_team: Option<String>,
    pub error: Option<String>,
}

struct ManagedBot {
    process: Process,
    relay: JoinHandle<()>,
    journal: Journal,
    cursor: usize,
}

impl Drop for ManagedBot {
    fn drop(&mut self) {
        self.relay.abort();
    }
}

pub struct LocalMatch {
    origin: String,
    pub lobby_url: String,
    pub lobby: watch::Receiver<Lobby>,
    control: JoinHandle<Result<()>>,
    commands: mpsc::Sender<Value>,
    bots: BTreeMap<String, ManagedBot>,
    pub projects: BTreeMap<String, PathBuf>,
}

impl Drop for LocalMatch {
    fn drop(&mut self) {
        self.control.abort();
    }
}

impl LocalMatch {
    pub async fn new(options: &Options, default_origin: &str) -> Result<Self> {
        let attach = options.attach.as_deref().map(Url::parse).transpose()?;
        let origin = Url::parse(options.origin.as_deref().unwrap_or(default_origin))?;
        let origin = origin.origin().ascii_serialization();
        let listener = if let Some(url) = &attach {
            if url.origin().ascii_serialization() != origin || url.path() != "/practice/local/" {
                return Err(err(
                    "Local invitation must belong to the selected server origin",
                ));
            }
            let code = url
                .fragment()
                .and_then(|f| f.strip_prefix("manager="))
                .ok_or_else(|| err("Invalid local invitation"))?;
            Listener::invited(&origin, code).await?
        } else {
            Listener::for_origin(&origin).await?
        };
        let query = if let Some(id) = &options.preset {
            let item = crate::exercise(id, options.advanced || options.xtreme)?;
            let opponent = if options.xtreme {
                "&opponent=cpu_xtreme"
            } else if options.advanced {
                "&opponent=cpu_advanced"
            } else {
                ""
            };
            format!("?preset={}{opponent}", item.id)
        } else {
            String::new()
        };
        let lobby_url = format!(
            "{origin}/practice/local/{query}#manager={}",
            listener.code()
        );
        let config: Option<Value> = options
            .config
            .as_ref()
            .map(|p| -> Result<_> { Ok(serde_json::from_slice(&std::fs::read(p)?)?) })
            .transpose()?;
        let (tx, mut rx) = mpsc::channel::<Value>(24);
        let (state, lobby) = watch::channel(Lobby::default());
        let default_match = options.default_match;
        let control = tokio::spawn(async move {
            let mut socket = listener.accept_browser().await?;
            socket
                .send(Message::text(
                    json!({"type":"setup","config":config,"defaultMatch":default_match})
                        .to_string(),
                ))
                .await?;
            loop {
                tokio::select! {
                    data = socket.next() => match data.transpose()? {
                        Some(Message::Text(text)) => {
                            let next: Lobby = serde_json::from_str(&text)?;
                            if next.teams.len() > 8 { return Err(err("Invalid local roster")); }
                            state.send_if_modified(|old| { if *old == next {false} else {*old = next; true} });
                        }
                        Some(Message::Close(_)) | None => break,
                        _ => {}
                    },
                    cmd = rx.recv() => {
                        let Some(cmd) = cmd else {break};
                        socket.send(Message::text(cmd.to_string())).await?;
                    }
                }
            }
            Ok(())
        });
        Ok(Self {
            origin,
            lobby_url,
            lobby,
            control,
            commands: tx,
            bots: BTreeMap::new(),
            projects: BTreeMap::new(),
        })
    }

    pub fn ended(&self) -> bool {
        self.control.is_finished()
    }

    pub fn watch_url(&self) -> Option<String> {
        let state = self.lobby.borrow();
        let id = &state.watch;
        (!id.is_empty() && id.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-'))
            .then(|| format!("{}/practice/local/#watch={id}", self.origin))
    }

    pub async fn wait_lobby(&mut self) -> Result<()> {
        self.lobby.wait_for(|s| !s.teams.is_empty()).await?;
        if let Some(error) = &self.lobby.borrow().error {
            return Err(err(error.clone()));
        }
        Ok(())
    }

    pub async fn launch_player(
        &mut self,
        path: &Path,
        cancel: &mut watch::Receiver<bool>,
        journal: &Journal,
    ) -> Result<()> {
        tokio::select! {
            result = timeout(Duration::from_secs(120),self.wait_lobby()) => result??,
            _ = cancel.changed() => return Err(err("Cancelled")),
        }
        let team = self
            .lobby
            .borrow()
            .player_team
            .clone()
            .ok_or_else(|| err("The browser did not select a player team. Check that the site supports this launch mode."))?;
        self.launch(&team, path, cancel, journal).await
    }

    pub fn running(&self, team: &str) -> bool {
        self.bots.contains_key(team)
    }

    pub fn poll(&mut self, journal: &Journal) -> Result<bool> {
        let mut exited = Vec::new();
        for (id, bot) in &mut self.bots {
            for line in bot.journal.since(&mut bot.cursor) {
                journal.log(format!("[{id}] {line}"));
            }
            if let Some(status) = bot.process.exited()? {
                journal.log(format!(
                    "[{id}] {} exited ({status})",
                    self.projects[id].display()
                ));
                exited.push(id.clone());
            }
        }
        let updated = self.lobby.has_changed().unwrap_or(false);
        let changed = !exited.is_empty() || updated;
        for id in exited {
            self.bots.remove(&id);
        }
        if updated {
            self.lobby.borrow_and_update();
        }
        Ok(changed)
    }

    pub async fn stop(&mut self, team: &str) -> Result<()> {
        if let Some(mut bot) = self.bots.remove(team) {
            bot.relay.abort();
            if !bot.relay.is_finished() {
                let _ = (&mut bot.relay).await;
            }
            bot.process.stop_and_wait().await?;
            timeout(
                Duration::from_secs(8),
                self.lobby
                    .wait_for(|s| !s.teams.iter().any(|t| t.id == team && t.connected)),
            )
            .await
            .map_err(|_| err("Check the browser for a disconnected team before retrying"))??;
        }
        Ok(())
    }

    pub async fn launch(
        &mut self,
        team: &str,
        path: &Path,
        cancel: &mut watch::Receiver<bool>,
        logs: &Journal,
    ) -> Result<()> {
        // A failed rebuild must never leave the old controller playing or marked Ready.
        self.stop(team).await?;
        let bot = Bot::load(path)?;
        self.projects.insert(team.into(), path.into());
        let journal = Journal::default();
        if let Err(error) = bot.prepare(&journal, cancel).await {
            let lines = journal.lines();
            for line in &lines {
                logs.log(format!("[{team}] {line}"));
            }
            return Err(err(format!(
                "{team}: {error}\n{}",
                lines
                    .iter()
                    .rev()
                    .take(6)
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n")
            )));
        }
        let slot = self
            .lobby
            .borrow()
            .teams
            .iter()
            .find(|t| t.id == team)
            .cloned()
            .ok_or_else(|| err(format!("Unknown local team {team}")))?;
        let invite = slot
            .invite
            .filter(|_| !slot.cpu && !slot.connected)
            .ok_or_else(|| err(format!("Team {team} is already occupied")))?;
        let browser = match Listener::invited(&self.origin, &invite).await {
            Ok(listener) => listener,
            Err(_) => {
                self.commands
                    .send(json!({"type":"renew","team":team,"invite":invite}))
                    .await?;
                return Err(err(
                    "Cannot open the local port. If it is in use, choose New command in the browser, then assign the bot again.",
                ));
            }
        };
        let controller = TcpListener::bind(("127.0.0.1", 0)).await?;
        let mut bytes = [0; 24];
        getrandom::fill(&mut bytes).map_err(|e| err(e.to_string()))?;
        let credential: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let connection = Connection {
            url: format!("ws://{}/controller", controller.local_addr()?),
            credential: Zeroizing::new(credential),
            team_id: team.into(),
            team_name: slot.name,
            role: "controller",
        };
        let process = bot.start(&connection, &journal)?;
        self.commands
            .send(json!({"type":"connect","team":team,"invite":invite}))
            .await?;
        let relay_log = journal.clone();
        let relay = tokio::spawn(async move {
            if let Err(error) = relay(browser, controller, connection).await {
                relay_log.log(format!("Local connection ended: {error}"));
            }
        });
        self.bots.insert(
            team.into(),
            ManagedBot {
                journal,
                process,
                relay,
                cursor: 0,
            },
        );
        let result = tokio::select! {
            result = self.wait_for_controller(team, slot.connection_number) => result,
            _ = cancel.wait_for(|cancelled| *cancelled) => Err(err("Launch cancelled")),
            _ = tokio::time::sleep(Duration::from_secs(30)) =>
                Err(err("Timed out waiting for the bot. Allow local-network access in the browser and assign the bot again.")),
        };
        if result.is_err() {
            self.poll(logs)?;
            self.stop(team).await?;
            let _ = self
                .commands
                .send(json!({"type":"renew","team":team,"invite":invite}))
                .await;
        }
        result
    }

    async fn wait_for_controller(&mut self, team: &str, previous: Option<u64>) -> Result<()> {
        let bot = self.bots.get_mut(team).expect("just launched");
        loop {
            {
                let lobby = self.lobby.borrow_and_update();
                let slot = lobby
                    .teams
                    .iter()
                    .find(|t| t.id == team && !t.cpu)
                    .ok_or_else(|| err("The browser no longer has this external team"))?;
                if slot.confirms_launch(&lobby.phase, previous) {
                    return Ok(());
                }
            }
            tokio::select! {
                result = self.lobby.changed() => result?,
                status = bot.process.wait() => return Err(err(format!("Bot exited before connecting ({}). Check Logs.", status?))),
                _ = &mut bot.relay => return Err(err("Bot disconnected before startup completed. Check Logs.")),
            }
        }
    }
}

#[derive(serde::Deserialize)]
struct MessageType<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
}

#[allow(clippy::result_large_err)]
async fn relay(browser: Listener, listener: TcpListener, connection: Connection) -> Result<()> {
    let bot_handshake = async {
        loop {
            let (stream, _) = listener.accept().await?;
            let config = WebSocketConfig::default()
                .max_message_size(Some(65536))
                .max_frame_size(Some(65536));
            let mut score_breaks = false;
            let mut cooldowns = false;
            let handshake = accept_hdr_async_with_config(
                stream,
                |req: &Request, mut response: Response| {
                    let key = req
                        .headers()
                        .get("x-ptf-controller-credential")
                        .and_then(|v| v.to_str().ok());
                    let team = req
                        .headers()
                        .get("x-ptf-team-id")
                        .and_then(|v| v.to_str().ok())
                        .map(|v| percent_encoding::percent_decode_str(v).decode_utf8_lossy());
                    if req.uri().path() == "/controller"
                        && key == Some(connection.credential.as_str())
                        && team.as_deref() == Some(connection.team_id.as_str())
                    {
                        cooldowns = req
                            .uri()
                            .query()
                            .is_some_and(|query| query.split('&').any(|p| p == "stateFrame=4"));
                        if let Some(protocols) = req
                            .headers()
                            .get("sec-websocket-protocol")
                            .and_then(|v| v.to_str().ok())
                            && protocols
                                .split(',')
                                .any(|v| v.trim() == "ptf-score-break-v2")
                        {
                            score_breaks = true;
                            response.headers_mut().insert(
                                "sec-websocket-protocol",
                                "ptf-score-break-v2".parse().expect("static protocol name"),
                            );
                        }
                        Ok(response)
                    } else {
                        Err(tokio_tungstenite::tungstenite::http::Response::builder()
                            .status(403)
                            .body(None)
                            .unwrap())
                    }
                },
                Some(config),
            );
            if let Ok(Ok(socket)) = timeout(Duration::from_secs(5), handshake).await {
                return Ok::<_, Box<dyn std::error::Error + Send + Sync>>((
                    socket,
                    score_breaks,
                    cooldowns,
                ));
            }
        }
    };
    let (mut browser, (mut bot, score_breaks, cooldowns)) = tokio::try_join!(
        async {
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(browser.accept_browser().await?)
        },
        bot_handshake
    )?;
    if cooldowns {
        browser.send(Message::Text("stateFrame=4".into())).await?;
    }
    loop {
        tokio::select! {
            msg = browser.next() => match msg.transpose()? {
                Some(Message::Text(text)) => {
                    if score_breaks || serde_json::from_str::<MessageType>(&text)?.kind != "score_break" {
                        bot.send(Message::Text(text)).await?;
                    }
                }
                Some(m @ Message::Binary(_)) => bot.send(m).await?,
                Some(Message::Close(_))|None => break, _ => {}
            },
            msg = bot.next() => match msg.transpose()? {
                Some(m @ Message::Text(_)) => browser.send(m).await?,
                Some(Message::Close(_) | Message::Binary(_))|None => break, _ => {}
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_tungstenite::{connect_async, tungstenite::client::IntoClientRequest};

    #[test]
    fn restart_requires_a_new_managed_connection_and_lobby_readiness() {
        let mut team: Team = serde_json::from_value(json!({
            "id": "red", "name": "Red", "cpu": false, "connected": true, "ready": true
        }))
        .unwrap();
        assert!(team.confirms_launch("lobby", None));
        team.managed = Some(true);
        team.connection_number = Some(2);
        assert!(!team.confirms_launch("lobby", Some(2)));
        team.connection_number = Some(3);
        team.ready = false;
        assert!(!team.confirms_launch("lobby", Some(2)));
        assert!(team.confirms_launch("running", Some(2)));
        assert!(team.confirms_launch("paused", Some(2)));
        team.ready = true;
        assert!(team.confirms_launch("lobby", Some(2)));
        team.managed = Some(false);
        assert!(!team.confirms_launch("lobby", Some(2)));
        team.connected = false;
        assert!(!team.confirms_launch("running", Some(2)));
    }

    #[tokio::test]
    async fn relay_sends_score_breaks_only_to_subscribers() {
        let origin = "http://localhost:3000";
        for subscribe in [false, true] {
            let incoming = Listener::for_origin(origin).await.unwrap();
            let (port, secret) = incoming.code().split_once('.').unwrap();
            let mut page_request = format!("ws://127.0.0.1:{port}/practice/{secret}")
                .into_client_request()
                .unwrap();
            page_request
                .headers_mut()
                .insert("origin", origin.parse().unwrap());

            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let state_query = if subscribe { "?stateFrame=4" } else { "" };
            let url = format!(
                "ws://{}/controller{state_query}",
                listener.local_addr().unwrap()
            );
            let mut bot_request = url.as_str().into_client_request().unwrap();
            let headers = bot_request.headers_mut();
            headers.insert("x-ptf-team-id", "red".parse().unwrap());
            headers.insert("x-ptf-controller-credential", "fixture".parse().unwrap());
            if subscribe {
                headers.insert(
                    "sec-websocket-protocol",
                    "ptf-score-break-v2".parse().unwrap(),
                );
            }
            let connection = Connection {
                url,
                credential: Zeroizing::new("fixture".into()),
                team_id: "red".into(),
                role: "controller",
                team_name: "Red".into(),
            };
            let task = tokio::spawn(relay(incoming, listener, connection));
            let (mut page, _) = connect_async(page_request).await.unwrap();
            let (mut bot, response) = connect_async(bot_request).await.unwrap();
            assert_eq!(
                response.headers().contains_key("sec-websocket-protocol"),
                subscribe
            );
            if subscribe {
                assert_eq!(
                    page.next().await.unwrap().unwrap(),
                    Message::text("stateFrame=4")
                );
            }
            let frames = [
                Message::text(r#"{"type":"score_break","payload":{"countdown":null}}"#),
                Message::binary(vec![1, 2, 3]),
                Message::text(r#"{"type":"ack","payload":{"acknowledgedSequence":3}}"#),
            ];
            for frame in &frames {
                page.send(frame.clone()).await.unwrap();
            }
            for frame in &frames[usize::from(!subscribe)..] {
                assert_eq!(
                    &timeout(Duration::from_secs(2), bot.next())
                        .await
                        .unwrap()
                        .unwrap()
                        .unwrap(),
                    frame
                );
            }
            page.close(None).await.unwrap();
            task.await.unwrap().unwrap();
        }
    }
}
