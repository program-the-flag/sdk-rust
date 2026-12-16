use super::*;

impl App {
    pub async fn view(&mut self) -> View {
        self.refresh_events().await;
        self.cached_view().await
    }

    pub async fn cached_view(&mut self) -> View {
        let (mut items, mut details) = (Vec::new(), Vec::new());
        if let Err(error) = self.page_items(&mut items, &mut details).await {
            if self.account_expired(error.as_ref()) {
                items.clear();
                details.clear();
                if self.page == Page::Main {
                    self.main_items(&mut items);
                }
            }
            details.push(error.to_string());
        }
        let profile = self.settings.current();
        let account = match (self.signed_in, profile.email.as_str()) {
            (true, "") => "Development account",
            (true, email) => email,
            _ => "Signed out",
        };
        View {
            prompt: self.prompt.take(),
            page: self.page.clone(),
            header: if self.page == Page::Local {
                "Local Practice · Browser-hosted match".into()
            } else {
                format!(
                    "{}  |  {}  |  {}",
                    self.settings.active,
                    self.api.origin(),
                    account
                )
            },
            details,
            items,
            watch_url: if self.event_page_id().is_some()
                || (self.page == Page::Logs && self.followed_event().is_some())
            {
                None
            } else if self.page == Page::Local {
                self.local.as_ref().and_then(|l| l.watch_url())
            } else {
                self.watch_url.as_ref().map(|link| link.url.clone())
            },
        }
    }

    fn main_items(&self, items: &mut Vec<Item>) {
        if !self.signed_in {
            items.push(self.login_item());
        }
        if let Some(Target::QuickMatch(id)) = self.active.as_ref().map(|bot| &bot.target) {
            items.push(Item::new(
                "View CPU match",
                Action::Open(Page::RunningMatch(id.clone())),
            ));
        } else {
            items.push(Item::new(
                "Play against CPU",
                Action::QuickPlay(ControllerType::Cpu),
            ));
        }
        let practice = Item::new("Practice with this bot", Action::Practice);
        if self.manifest().is_ok() {
            items.push(practice);
        }
        items.push(Item::new("My bots", Action::Open(Page::Bots)));
        if self.manifest().is_err() {
            items.push(Item::new("Run my bot in Practice", Action::Practice));
        }
        items.push(Item::new("Local Practice", Action::Local));
        items.push(Item::find_lobby());
        if self.signed_in {
            items.push(Item::new("Logout", Action::Logout).confirm());
        }
    }

    fn opponent_item(&self) -> Item {
        Item::new(
            format!(
                "Opponent · {} (switch to {})",
                cpu_label(self.practice_opponent),
                cpu_label(next_opponent(self.practice_opponent))
            ),
            Action::ToggleOpponent,
        )
    }

    fn selected_bot_label(&self) -> Option<String> {
        let path = self.manifest().ok()?;
        let file = path.file_name()?.to_str()?;
        if self.starter.is_some() {
            let language = match file {
                "controller.mjs" => "Node",
                "Controller.java" => "Java",
                "controller.rs" => "Rust",
                _ => return Some(format!("Your bot  {}", path.display())),
            };
            return Some(format!("Your {language} bot  bot/{file}"));
        }
        Some(format!("Your bot  {}", path.display()))
    }

    async fn page_items(&self, items: &mut Vec<Item>, details: &mut Vec<String>) -> Result<()> {
        let team = || {
            field(
                "Team name (blank for automatic)",
                self.settings.current().team.as_deref().unwrap_or_default(),
            )
        };
        match &self.page {
            Page::Main => {
                if let Some(label) = self.selected_bot_label() {
                    details.push(label);
                }
                self.main_items(items);
            }
            Page::Profiles => {
                for label in self
                    .settings
                    .profiles
                    .keys()
                    .filter(|name| **name != self.settings.active)
                {
                    items.push(Item::new(
                        format!("Switch to profile: {label}"),
                        Action::Switch(label.clone()),
                    ));
                }
                items.push(Item::new("Add server profile", Action::AddProfile).fields([
                    field("Profile name", ""),
                    field("Server URL", "https://programtheflag.dev"),
                ]));

                if !self.signed_in {
                    items.push(self.login_item());
                    items.push(self.auth_item(true));
                }
                items.push(Item::new("Set default team name", Action::Team).fields([team()]));
            }
            Page::Bots => {
                if let Ok(path) = self.manifest() {
                    details.push(format!("Selected bot  {}", path.display()));
                    items.push(Item::new(
                        "Test my bot",
                        Action::TestBot(TestTarget::Standalone),
                    ));
                    items.push(Item::new("Check build only", Action::CheckBot));
                } else {
                    details.push(
                        "From the matching SDK checkout, run ptf bot init --sdk node|java|rust ../my-bot."
                            .into(),
                    );
                }
                items.push(
                    Item::new(
                        "Select a trusted starter controller or bot.toml",
                        Action::SelectBot,
                    )
                    .fields([field(
                        "Path to starter controller or bot.toml",
                        self.manifest()
                            .ok()
                            .and_then(|path| path.canonicalize().ok())
                            .map(|path| path.display().to_string())
                            .unwrap_or_default(),
                    )]),
                );
                self.bot_items(items);
            }
            Page::Test(target, screen) => {
                let restart = *target == TestTarget::Restart;
                let standalone = *target == TestTarget::Standalone;
                if *screen == TestView::Logs {
                    details.push("Validation logs · isolated from your live bot".into());
                    items.push(Item::new(
                        "Back to results",
                        Action::Open(Page::Test(target.clone(), TestView::Results)),
                    ));
                    return Ok(());
                }
                if *screen == TestView::Offer {
                    details.push("Test your bot before launching?".into());
                    details.push(
                        "Check a match, reconnects and tournament progression offline.".into(),
                    );
                    details.push(
                        "Usually 15–30 seconds after the build. Esc cancels the test.".into(),
                    );
                    if matches!(target, TestTarget::Follow(_, true)) {
                        details.push(
                            "Launching will replace the old key and disconnect its controller."
                                .into(),
                        );
                    }
                } else {
                    details.push("Bot validation · PgUp/PgDn to scroll".into());
                }
                let run = if standalone {
                    "Run again"
                } else if restart {
                    "Test and restart"
                } else {
                    "Test and follow tournament"
                };
                items.push(Item::new(run, Action::TestBot(target.clone())));
                if !standalone {
                    items.push(Item::new(
                        if restart {
                            "Restart without testing"
                        } else {
                            "Follow without testing"
                        },
                        Action::SkipTest(target.clone()),
                    ));
                }
                if *screen == TestView::Results {
                    items.push(Item::new(
                        "View test logs",
                        Action::Open(Page::Test(target.clone(), TestView::Logs)),
                    ));
                }
                items.push(Item::new(
                    if standalone { "Back" } else { "Cancel" },
                    Action::Open(target.back()),
                ));
            }
            Page::Local => {
                if let Some(local) = &self.local {
                    let state = local.lobby.borrow();
                    if state.teams.is_empty() {
                        details.push("Waiting for the Local Practice browser tab…".into());
                    } else {
                        details.push(format!("Local match · {}", state.phase));
                        items.push(Item::new("Watch in browser", Action::LocalWatch));
                    }
                    if let Some(error) = &state.error {
                        details.push(error.clone());
                    }
                    for team in &state.teams {
                        let unclaimed = state.phase == "lobby" && !team.cpu && !team.connected;
                        let label = if unclaimed {
                            let slot = format!("Team {}", team.id);
                            details.push(format!("{slot} · UNCLAIMED"));
                            slot
                        } else {
                            let status = if team.cpu {
                                cpu_label(team.controller_type.unwrap_or(ControllerType::Cpu))
                            } else if !team.connected {
                                "Disconnected"
                            } else if team.ready {
                                "Ready"
                            } else {
                                "Connected"
                            };
                            details.push(format!("{} ({}) · {status}", team.name, team.id));
                            team.name.clone()
                        };
                        if team.cpu {
                            continue;
                        }
                        if local.running(&team.id) {
                            items.push(Item::new(
                                format!("Restart {label}"),
                                Action::LocalLaunch(team.id.clone()),
                            ));
                            items.push(Item::new(
                                format!("Stop {label}"),
                                Action::LocalStop(team.id.clone()),
                            ));
                        } else if !team.connected {
                            let path = local
                                .projects
                                .get(&team.id)
                                .map(|p| p.as_path())
                                .or_else(|| self.manifest().ok());
                            items.push(
                                Item::new(
                                    format!("Assign bot to {label}"),
                                    Action::LocalLaunch(team.id.clone()),
                                )
                                .fields([field(
                                    "Starter controller or bot.toml",
                                    path.map(|p| p.display().to_string()).unwrap_or_default(),
                                )]),
                            );
                        }
                    }
                    items.push(
                        Item::new("Stop terminal-managed bots and detach", Action::LocalEnd)
                            .confirm(),
                    );
                } else {
                    details.push("Local session closed.".into());
                    items.push(Item::new("Open Local Practice", Action::Local));
                }
            }
            Page::PracticeFields => {
                items.push(Item::new(
                    "Scripted training course",
                    Action::Open(Page::PracticeSetup(PracticeField::Scripted)),
                ));
                items.push(Item::new(
                    "Choose a released tournament stage",
                    Action::ListEvents(false, 0),
                ));
                let maps = self.api.practice_maps().await?;
                for map in entries(&maps) {
                    let id = string(map, "id")?.to_owned();
                    let name = if id == "obstacle_course" {
                        "Obstacle Course · team field".into()
                    } else {
                        string(map, "name")?.to_owned()
                    };
                    items.push(Item::new(
                        name.clone(),
                        Action::Open(Page::PracticeSetup(PracticeField::Builtin { id, name })),
                    ));
                }
            }
            Page::PracticeSetup(PracticeField::Exercise(item)) => {
                details.push(item.name.clone());
                details.push(item.description.clone());
                details.push(format!(
                    "{} runner · {} · {} side",
                    item.runners,
                    if item.opponent == "none" {
                        "Solo".to_string()
                    } else {
                        format!("vs {}", cpu_label(self.practice_opponent))
                    },
                    item.side
                ));
                if let Some(label) = self.selected_bot_label() {
                    details.push(label);
                }
                items.push(Item::new("Start locally", Action::LocalExercise(item)));
                items.push(Item::new(
                    "Start online",
                    Action::LaunchPractice(PracticeField::Exercise(item)),
                ));
                if item.opponent == "cpu" {
                    items.push(self.opponent_item());
                }
                items.push(
                    Item::new("Change bot", Action::SelectBot)
                        .fields([field("Starter controller or bot.toml", "")]),
                );
                items.push(Item::new("Back", Action::Open(Page::Practice)));
            }
            Page::PracticeSetup(field) => {
                details.push(format!("Online Practice · {}", field.label()));
                items.push(Item::new(
                    "Choose a course, field or tournament stage",
                    Action::Open(Page::PracticeFields),
                ));
                let preset = field.preset();
                let grant = preset.and_then(|(id, _, _)| self.event_grants.get(id));
                let size = if let PracticeField::Tournament {
                    placement_size: Some(size),
                    ..
                } = field
                {
                    *size as usize
                } else {
                    self.api
                        .practice_roster_size(preset, grant.map(|v| v.as_str()))
                        .await? as usize
                };
                details.push(format!("{size} runners per team"));
                if let Some(label) = self.selected_bot_label() {
                    details.push(label);
                }
                items.insert(
                    0,
                    Item::new(
                        if self.manifest().is_ok() {
                            "Start with my bot"
                        } else {
                            "Select my bot and start"
                        },
                        Action::LaunchPractice(field.clone()),
                    ),
                );
                if field.competitive() {
                    items.push(self.opponent_item());
                }
            }
            Page::Practice => {
                items.push(Item::new("Local Practice", Action::Local));
                if self.active.as_ref().is_none_or(|bot| bot.process.is_none()) {
                    items.push(Item::new("Set up Online Practice", Action::Practice));
                }
                for exercise in crate::EXERCISES.iter() {
                    items.push(Item::new(
                        exercise.name.clone(),
                        Action::Open(Page::PracticeSetup(PracticeField::Exercise(exercise))),
                    ));
                }
                for arena in entries(&self.api.owned_arenas().await?)
                    .filter(|arena| arena["kind"] == "practice")
                {
                    let id = string(arena, "arenaId")?.to_owned();
                    details.push(format!("Practice {id}"));
                    let watch = Item::new("Watch in browser", Action::WatchPractice(arena.clone()));
                    let active = self.active.as_ref().filter(
                        |bot| matches!(&bot.target, Target::Practice(current) if current == &id),
                    );
                    if let Some(bot) = active {
                        items.insert(0, watch);
                        details.push(format!("Your bot  {}", bot.manifest.display()));
                        items.push(Item::new("Rebuild and restart my bot", Action::Restart));
                    } else {
                        items.push(watch);
                    }
                    if active.is_none_or(|bot| bot.process.is_none()) {
                        items.push(
                            Item::new(
                                "Reconnect bot to practice",
                                Action::RecoverPractice(arena.clone()),
                            )
                            .confirm(),
                        );
                    }
                    if self.host.as_ref().is_none_or(|host| host.id != id) {
                        items.push(Item::new(
                            "Open practice host console",
                            Action::Attach(arena.clone()),
                        ));
                    }

                    items.push(Item::new("End practice", Action::EndPractice(id)).confirm());
                }
                self.host_items(true, items);
            }
            Page::RunningMatch(id) => {
                details.extend(self.match_details(id));
                items.push(Item::new(
                    "Watch in browser",
                    Action::WatchInBrowser(id.clone()),
                ));
                items.push(Item::new("End CPU match", Action::EndMatch(id.clone())).confirm());
                items.push(Item::new("Back to matches", Action::Open(Page::Matches)));
            }
            Page::Matches | Page::Lobby(_) => {
                if !matches!(self.page, Page::Lobby(_)) {
                    if let Some(Target::QuickMatch(id)) =
                        self.active.as_ref().map(|bot| &bot.target)
                    {
                        items.push(Item::new(
                            "View CPU match",
                            Action::Open(Page::RunningMatch(id.clone())),
                        ));
                    }
                    items.push(Item::find_lobby());
                    items.push(Item::new("Host a match", Action::CreateMatch).fields([
                        field("Local match name", "My match"),
                        field("Visibility (public/private)", "public"),
                        secret("Private password"),
                        field("Opponent (cpu/cpu_advanced/cpu_xtreme/external)", "cpu"),
                        field("Regulation minutes (1–118, 0 for untimed)", "5"),
                        field("Match config JSON path (optional)", ""),
                        field("Units per team (optional)", ""),
                    ]));
                    items.push(Item::new(
                        "Play against CPU - Advanced",
                        Action::QuickPlay(ControllerType::CpuAdvanced),
                    ));
                    items.push(Item::new(
                        "Play against xtreme-CPU",
                        Action::QuickPlay(ControllerType::CpuXtreme),
                    ));
                }
                let selected = match &self.page {
                    Page::Lobby(id) => Some(id.as_str()),
                    _ => None,
                };
                if selected.is_none_or(|id| self.host.as_ref().is_some_and(|host| host.id == id)) {
                    self.host_items(false, items);
                }
                {
                    let arenas = self.api.owned_arenas().await?;
                    for arena in entries(&arenas)
                        .filter(|arena| arena["kind"] == "match" && arena["tournament"] != true)
                    {
                        let id = string(arena, "arenaId")?.to_owned();
                        if selected.is_some_and(|target| target != id) {
                            continue;
                        }
                        let label = self
                            .names
                            .get(&id)
                            .filter(|name| !name.is_empty())
                            .unwrap_or(&id);
                        if self.host.as_ref().is_none_or(|host| host.id != id) {
                            items.push(Item::new(
                                format!("Open host console · {label}"),
                                Action::Attach(arena.clone()),
                            ));
                        }
                        items.push(Item::new(
                            format!("Watch hosted match · {label}"),
                            Action::Watch(id.clone()),
                        ));
                        items.push(
                            Item::new(format!("End hosted match · {label}"), Action::EndMatch(id))
                                .confirm(),
                        );
                    }
                }
                let games = self.api.list_games().await?;
                let mut count = 0;
                for game in entries(&games).filter(|game| game["gameType"] == "match") {
                    let id = string(game, "gameId")?.to_owned();
                    let listing = &game["playerJoining"];
                    let mut opponent =
                        serde_json::from_value::<ControllerType>(listing["cpuOpponent"].clone())
                            .ok()
                            .filter(ControllerType::is_cpu)
                            .map(|cpu| format!(" · {}", cpu_label(cpu)))
                            .unwrap_or_default();
                    if let (Some(size), Some(map)) =
                        (listing["unitsPerTeam"].as_u64(), listing["mapId"].as_str())
                    {
                        let map = match map {
                            "festgasse_xmas" => "Festgasse XL – XMAS",
                            "grass_field_large" => "Grass Field Large",
                            other => other,
                        };
                        opponent.push_str(&format!(" · {size}v{size} · {map}"));
                    }
                    if let Page::Lobby(target) = &self.page {
                        if *target != id {
                            continue;
                        }
                        details.push(format!(
                            "{} match{opponent} · {id} · {}",
                            value(game, "visibility"),
                            value(&game["playerJoining"], "phase")
                        ));
                        if !game["playerJoining"].is_object() {
                            details.push("This match is for spectators only.".into());
                        } else if game["playerJoining"]["phase"] != "lobby" {
                            details.push("This match is closed to new teams.".into());
                        }
                    }
                    let joining = &game["playerJoining"];
                    if let Some(claim) = joining["ownTeam"]["claimId"].as_str() {
                        let name = value(&joining["ownTeam"], "name");
                        let action = |replace| Action::ConnectClaim {
                            id: id.clone(),
                            claim: claim.into(),
                            replace,
                        };
                        if joining["ownTeam"]["connected"] != true {
                            items.push(Item::new(
                                format!("Connect bot · {id} · {name}"),
                                action(false),
                            ));
                        }
                        items.push(
                            Item::new(
                                format!("Recover · replace key and disconnect bot · {id} · {name}"),
                                action(true),
                            )
                            .confirm(),
                        );
                        items.push(Item::new(
                            format!("Watch joined match · {id}"),
                            Action::Watch(id.clone()),
                        ));
                        count += 1;
                    }
                    if joining["phase"] != "lobby" || joining["ownTeam"].is_object() {
                        continue;
                    }
                    if entries(&joining["openTeams"]).len() > 0 {
                        let private = game["joinPath"].is_string();
                        let lock = if private { " · password required" } else { "" };
                        let mut join = Item::new(
                            format!("Join match{opponent} · {id}{lock}"),
                            Action::Join(id.clone()),
                        );
                        join.fields.push(team());
                        if private {
                            join.fields.push(secret("Match password"));
                        }
                        items.push(join);
                        count += 1;
                    }
                }
                if matches!(self.page, Page::Lobby(_)) {
                    items.push(Item::find_lobby());
                }
                if count == 0 {
                    details
                        .push("No teams currently available to join. Press r to refresh.".into());
                }
            }
            Page::Tournaments => {
                let (archived, offset) = self.event_page;
                items.push(Item::new(
                    if archived {
                        "Browse active events"
                    } else {
                        "Browse archived events"
                    },
                    Action::ListEvents(!archived, 0),
                ));
                items.push(
                    Item::new("Host a tournament · Guided setup", Action::CreateEvent).fields([
                        field("Tournament title", "My tournament"),
                        field("Visibility (public/private)", "public"),
                        field(
                            "Four stage names, separated by commas",
                            "Groups, Playoffs, Semifinal, Final",
                        ),
                        field("Stage advancement (auto/manual)", "auto"),
                        secret("Private password"),
                        field("Format (full/single)", "full"),
                        field(
                            "Final (standalone/parallel, standalone at 50)",
                            "standalone",
                        ),
                        field("Placement preset JSON path (optional)", ""),
                    ]),
                );
                items.push(
                    Item::new("Host a tournament · Load request JSON", Action::LoadEvent)
                        .fields([field("Tournament request JSON path", "")]),
                );
                if let Ok(event) = self.api.owned_tournament().await
                    && let Some(id) = event["id"].as_str()
                {
                    items.push(Item::new(
                        format!("Manage hosted tournament · {id}"),
                        Action::Tournament(id.into()),
                    ));
                }
                let events = self.api.list_tournaments(archived, offset, 20).await?;
                if offset > 0 {
                    items.push(Item::new(
                        "Previous page",
                        Action::ListEvents(archived, offset - 20),
                    ));
                }
                if entries(&events).count() == 20 && offset < 10000 {
                    items.push(Item::new(
                        "Next page",
                        Action::ListEvents(archived, offset + 20),
                    ));
                }
                for event in entries(&events) {
                    items.push(Item::new(
                        format!(
                            "{} · {}{}",
                            value(event, "title"),
                            value(event, "visibility"),
                            if event["registrationOpen"] == true {
                                " · registration open"
                            } else {
                                ""
                            }
                        ),
                        Action::Tournament(string(event, "id")?.into()),
                    ));
                }
                if entries(&events).count() == 0 {
                    details.push(
                        if archived {
                            "No archived tournaments"
                        } else {
                            "No active tournaments"
                        }
                        .into(),
                    );
                }
            }
            Page::Tournament(id) | Page::Fixtures(id) | Page::Fixture(id, ..) => {
                self.tournament_menu(id, details, items);
            }
            Page::Logs => {
                if let Some(active) = &self.active
                    && let Target::Match { id, .. } = &active.target
                {
                    details.push(format!("Match {id} · {}", active.connection.team_name));
                }
                self.bot_items(items);
                if let Some(id) = self.followed_event() {
                    self.event_log_items(id, details, items);
                }
            }
        }
        Ok(())
    }

    pub(super) fn practice_stage_items(id: &str, event: &Value, items: &mut Vec<Item>) {
        let released = event["releasedStages"].as_u64().unwrap_or(0) as usize;
        for (stage, entry) in entries(&event["tournament"]["config"]["stages"])
            .take(released)
            .enumerate()
        {
            let name = format!(
                "{} · Stage {} · {}",
                value(event, "title"),
                stage + 1,
                value(entry, "name")
            );
            let mut add = |name: String, placement_size| {
                for side in 0..2 {
                    let field = PracticeField::Tournament {
                        id: id.into(),
                        stage,
                        side,
                        placement_size,
                        name: name.clone(),
                    };
                    items.push(Item::new(
                        format!("Practice {}", field.label()),
                        Action::Open(Page::PracticeSetup(field)),
                    ));
                }
            };
            add(name.clone(), None);
            let tournament = &event["tournament"];
            if entries(&tournament["rounds"][stage])
                .any(|f| f["positions"][0].as_u64().unwrap_or(0) > 1)
            {
                let roster = &tournament["event"]["resolvedPlacement"]["roster"];
                let count = entries(roster)
                    .filter_map(|unit| unit["count"].as_u64())
                    .sum();
                add(format!("{name} · Placement"), Some(count));
            }
        }
    }

    fn bot_items(&self, items: &mut Vec<Item>) {
        if let Some(bot) = &self.active {
            if bot.process.is_some() {
                items.push(Item::new("Stop bot", Action::Stop));
            }
            items.push(Item::new("Rebuild and restart bot", Action::Restart));
            if matches!(bot.target, Target::Match { .. }) {
                items.push(Item::new("Leave reserved team", Action::Leave).confirm());
            }
        }
    }

    fn host_items(&self, practice: bool, items: &mut Vec<Item>) {
        if self
            .host
            .as_ref()
            .is_none_or(|host| host.practice != practice)
        {
            return;
        }
        if practice {
            items.push(
                Item::new("Reset practice", Action::Host(HostCommand::ResetPractice))
                    .fields([field("Unit stats JSON path (blank uses defaults)", "")]),
            );
        } else {
            for (label, command) in [
                ("Start match", HostCommand::Start),
                ("Pause match", HostCommand::Pause),
                ("Resume match", HostCommand::Resume),
                ("Reset match", HostCommand::Reset),
            ] {
                items.push(Item::new(label, Action::Host(command)));
            }
        }
        items.push(Item::new("Detach host console", Action::Detach));
    }
}
