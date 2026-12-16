use super::*;
use program_the_flag_sdk::protocol::MatchConfig;

pub(super) struct MatchReadout {
    player_id: String,
    player_name: String,
    cpu: Option<(String, String)>,
    advanced: bool,
    ready: bool,
    period: Option<String>,
    tick_rate: u16,
    tick: u64,
    score: Option<(u32, u32)>,
    input: Option<u64>,
}

impl MatchReadout {
    pub(super) fn new(connection: &Connection) -> Self {
        Self {
            player_id: connection.team_id.clone(),
            player_name: connection.team_name.clone(),
            cpu: None,
            advanced: false,
            ready: false,
            period: None,
            tick_rate: 0,
            tick: 0,
            score: None,
            input: None,
        }
    }

    pub(super) fn receive(&mut self, tick: u64, message: &ServerMessage) {
        match message {
            ServerMessage::MatchConfig(config) => {
                self.tick_rate = config.tick_rate_hz;
                let setup = config.team_setup.get(&self.player_id);
                self.ready = setup.and_then(|team| team.ready) == Some(true);
                if let Some(name) = setup.and_then(|team| team.name.as_ref()) {
                    self.player_name.clone_from(name);
                }
                self.advanced = config
                    .teams
                    .iter()
                    .any(|t| t.controller_type == ControllerType::CpuAdvanced);
                self.cpu = config
                    .teams
                    .iter()
                    .find(|t| t.controller_type.is_cpu())
                    .map(|t| (t.id.clone(), t.name.clone()));
            }
            ServerMessage::StateSnapshot(state) => {
                self.tick = tick;
                self.period = state.clock.map(clock_label);
                self.input = state
                    .teams
                    .iter()
                    .find(|t| t.team_id == self.player_id)
                    .and_then(|t| t.last_processed_sequence);
                let score = |id: &str| {
                    state
                        .scores
                        .iter()
                        .find(|s| s.team_id == id)
                        .map(|s| s.score)
                };
                self.score = self
                    .cpu
                    .as_ref()
                    .and_then(|(id, _)| score(&self.player_id).zip(score(id)));
            }
            _ => {}
        }
    }

    fn details(&self, phase: Option<MatchPhase>) -> Vec<String> {
        let clock = self
            .tick
            .checked_div(u64::from(self.tick_rate))
            .map(|seconds| format!("{:02}:{:02}", seconds / 60, seconds % 60))
            .unwrap_or_else(|| "—".into());
        let clock = self.period.as_ref().unwrap_or(&clock);
        let score = self
            .score
            .map(|(own, cpu)| format!("{own} – {cpu}"))
            .unwrap_or_else(|| "—".into());
        vec![
            format!(
                "CPU match · {}",
                phase
                    .map(|p| format!("{p:?}"))
                    .unwrap_or_else(|| "Connecting".into())
            ),
            format!("Your team  {}", self.player_name),
            format!(
                "Opponent   {} ({})",
                self.cpu.as_ref().map_or("Opponent", |(_, name)| name),
                if self.advanced {
                    "CPU - Advanced"
                } else {
                    "CPU"
                }
            ),
            format!("Score      {score}   ·   Game time  {clock}"),
            format!(
                "Last acknowledged input  {}",
                self.input
                    .map(|n| format!("#{n}"))
                    .unwrap_or_else(|| "Awaiting first input".into())
            ),
        ]
    }
}

impl App {
    pub(super) async fn quick_play(
        &mut self,
        controller: ControllerType,
        cancel: &mut watch::Receiver<bool>,
    ) -> Result<()> {
        if self.host.is_some() {
            return Err(err(
                "Detach from the current host console before starting a CPU match",
            ));
        }
        let (bot, manifest) = self.prepared(cancel).await?;
        let mut config: MatchConfig = serde_json::from_value(self.api.match_defaults().await?)?;
        let [player, cpu] = config.teams.as_mut_slice() else {
            return Err(err("Quick play requires a two-team default match"));
        };
        player.controller_type = ControllerType::External;
        cpu.controller_type = controller;
        let arena = self
            .api
            .create_match(&json!({
                "config": config,
                "access": { "visibility": "public" },
                "claimTeam": { "name": self.settings.current().team },
            }))
            .await?;
        let id = string(&arena, "matchId")?.to_owned();
        let result = self
            .start_quick_match(&arena, &id, bot, manifest, cancel)
            .await;
        if let Err(error) = result {
            if self
                .active
                .as_ref()
                .is_some_and(|b| matches!(&b.target, Target::QuickMatch(current) if current == &id))
            {
                self.stop().await;
                self.active = None;
            }
            self.host = None;
            return Err(after_cleanup(error, self.api.end_match(&id).await));
        }
        self.page = Page::RunningMatch(id);
        Ok(())
    }

    async fn start_quick_match(
        &mut self,
        arena: &Value,
        id: &str,
        bot: Bot,
        manifest: std::path::PathBuf,
        cancel: &mut watch::Receiver<bool>,
    ) -> Result<()> {
        let grant = &arena["playerTeam"];
        let connection =
            self.connection(grant, grant, "controller", string(grant, "name")?.into())?;
        self.launch(
            bot,
            manifest,
            connection,
            Target::QuickMatch(id.into()),
            false,
        )?;
        self.attach(arena, id.into(), false).await?;

        // Use the server's readiness signal even for bots without structured runner logs.
        let host = self.host.as_mut().expect("attached host");
        let ready = async {
            while let Some(event) = host.session.next_event().await? {
                host.receive(event.tick, event.message);
                if host.readout.as_ref().is_some_and(|r| r.ready) {
                    return Ok(());
                }
            }
            Err(err("Host disconnected before the bot was ready"))
        };
        tokio::select! {
            result = tokio::time::timeout(Duration::from_secs(20), ready) =>
                result.map_err(|_| err("Bot did not become ready. See Logs."))??,
            _ = cancel.wait_for(|requested| *requested) => return Err(err("CPU match launch cancelled")),
        }
        self.host_command(HostCommand::Start, "").await.map(|_| ())
    }

    pub(super) fn match_details(&self, id: &str) -> Vec<String> {
        if let Some(host) = self.host.as_ref().filter(|host| host.id == id)
            && let Some(readout) = &host.readout
        {
            return readout.details(host.phase);
        }
        vec!["Match updates disconnected. Open its host console from Matches.".into()]
    }

    pub fn running_match(&self) -> Option<(&str, Vec<String>)> {
        match &self.page {
            Page::RunningMatch(id) => Some((id, self.match_details(id))),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use program_the_flag_sdk::protocol::{StateSnapshot, TeamScore, TeamState};

    #[cfg(unix)]
    #[tokio::test]
    async fn completion_clears_the_matching_bot_in_either_socket_order() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::{accept_async, tungstenite::Message};

        for bot_first in [true, false] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let mut settings = Settings::default();
            settings.current_mut().server = format!("http://{}", listener.local_addr().unwrap());
            let mut app = App::with_settings(Journal::default(), None, settings).unwrap();
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("bot.toml");
            let command = if bot_first {
                r#"echo 'PTF_STATUS {"version":1,"event":"complete"}'"#
            } else {
                "exec sleep 30"
            };
            fs::write(
                &path,
                format!(
                    r#"version = 1
name = "fixture"
launch = ["sh", "-c", {command:?}]
runner_status = true
"#
                ),
            )
            .unwrap();
            app.launch(
                Bot::load(&path).unwrap(),
                path,
                Connection {
                    url: "ws://localhost".into(),
                    credential: Zeroizing::new("test-secret".into()),
                    role: "controller",
                    team_id: "red".into(),
                    team_name: "Red".into(),
                },
                Target::QuickMatch("game".into()),
                false,
            )
            .unwrap();
            let server = async {
                let mut peer = accept_async(listener.accept().await.unwrap().0)
                    .await
                    .unwrap();
                peer.next().await.unwrap().unwrap();
                peer.send(Message::text(json!({
                    "type":"welcome","sequence":1,"tick":1,
                    "payload":{"connectionId":"test","role":"host","teamId":null,"phase":"running"}
                }).to_string())).await.unwrap();
                peer
            };
            let arena = json!({"hostWebsocketPath":"/ws/v2/matches/game/host"});
            let (mut peer, attached) =
                tokio::join!(server, app.attach(&arena, "game".into(), false));
            attached.unwrap();
            app.page = Page::RunningMatch("game".into());
            app.watch_url = Some(WatchLink {
                arena_id: "game".into(),
                url: "test".into(),
            });
            app.clear_match("different").await;
            assert!(app.active.is_some() && app.watch_url.is_some() && app.host.is_some());
            if bot_first {
                tokio::time::timeout(Duration::from_secs(3), async {
                    while app.active.as_ref().unwrap().process.is_some() {
                        assert!(app.tick().await.unwrap().is_none());
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                })
                .await
                .unwrap();
            }
            peer.send(Message::text(
                json!({
                    "type":"match_result","sequence":2,"tick":20,
                    "payload":{"decision":"draw","winner":null,"tournament":null,"teams":[
                        {"id":"red","name":"Red","color":"#ff0000","score":0,"flagPickups":2},
                        {"id":"blue","name":"Blue","color":"#0000ff","score":0,"flagPickups":1}
                    ]}
                })
                .to_string(),
            ))
            .await
            .unwrap();
            let (id, summary) = app.poll_host().await.unwrap();
            app.finish_match(&id, &summary).await;
            assert_eq!(app.page, Page::Matches);
            assert!(app.host.is_none() && app.active.is_none() && app.watch_url.is_none());
            assert!(summary.starts_with("Draw · Score tied"));
            assert_eq!(app.journal.lines(), vec![summary]);
            app.page = Page::Main;
            let items = app.cached_view().await.items;
            assert!(
                items
                    .iter()
                    .any(|item| matches!(item.action, Action::QuickPlay(_)))
            );
            assert!(
                !items
                    .iter()
                    .any(|item| matches!(item.action, Action::Open(Page::RunningMatch(_))))
            );
        }
    }

    #[test]
    fn score_and_input_follow_team_ids_and_clock_uses_simulation_ticks() {
        let mut readout = MatchReadout::new(&Connection {
            url: String::new(),
            credential: Zeroizing::default(),
            team_id: "away".into(),
            team_name: "Foxes".into(),
            role: "controller",
        });
        readout.cpu = Some(("home".into(), "Otters".into()));
        readout.tick_rate = 30;
        let mut snapshot = StateSnapshot {
            clock: None,
            phase: MatchPhase::Running,
            scores: vec![
                TeamScore {
                    flag_pickups: 0,
                    team_id: "home".into(),
                    score: 2,
                },
                TeamScore {
                    flag_pickups: 0,
                    team_id: "away".into(),
                    score: 5,
                },
            ],
            teams: vec![
                TeamState {
                    team_id: "home".into(),
                    controller_connected: true,
                    controller_connection_id: None,
                    last_processed_sequence: Some(999),
                },
                TeamState {
                    team_id: "away".into(),
                    controller_connected: true,
                    controller_connection_id: None,
                    last_processed_sequence: None,
                },
            ],
            units: vec![],
            flags: vec![],
        };
        readout.receive(1950, &ServerMessage::StateSnapshot(snapshot.clone()));
        assert!(
            readout
                .details(Some(MatchPhase::Running))
                .last()
                .unwrap()
                .ends_with("Awaiting first input")
        );
        snapshot.teams[1].last_processed_sequence = Some(184);
        snapshot.phase = MatchPhase::Paused;
        readout.receive(1950, &ServerMessage::StateSnapshot(snapshot));
        assert_eq!(
            readout.details(Some(MatchPhase::Paused)),
            [
                "CPU match · Paused",
                "Your team  Foxes",
                "Opponent   Otters (CPU)",
                "Score      5 – 2   ·   Game time  01:05",
                "Last acknowledged input  #184"
            ]
        );
    }
}
