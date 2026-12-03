use super::*;

impl App {
    pub async fn view(&mut self) -> View {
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
            header: format!(
                "{}  |  {}  |  {}",
                self.settings.active,
                self.api.origin(),
                account
            ),
            details,
            items,
            watch_url: self.watch_url.clone(),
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
            items.push(Item::new("Play against CPU", Action::QuickPlay));
        }
        let practice = Item::new("Practice with this bot", Action::Practice);
        if self.manifest().is_ok() {
            items.push(practice);
        }
        items.push(Item::new("Run demo bot", Action::Demo));
        items.push(Item::new("My bots", Action::Open(Page::Bots)));
        if self.manifest().is_err() {
            items.push(Item::new("Run my bot in Practice", Action::Practice));
        }
        items.push(Item::find_lobby());
        if self.signed_in {
            items.push(Item::new("Logout", Action::Logout).confirm());
        }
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
        let team = || field("Team name", self.settings.current().team.clone());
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
                        "Build and validate selected bot",
                        Action::CheckBot,
                    ));
                } else {
                    details.push(
                        "Create a controller with ptf bot init --sdk node|java|rust <directory>."
                            .into(),
                    );
                }
                items.push(
                    Item::new("Select a trusted local bot manifest", Action::SelectBot)
                        .fields([field("Path to bot.toml", "")]),
                );
                self.bot_items(items);
            }
            Page::Practice => {
                if self.active.as_ref().is_none_or(|bot| bot.process.is_none()) {
                    items.push(Item::new("Practice with this bot", Action::Practice));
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
                        if self.is_demo_arena(&id) {
                            details.push("Demo bot".into());
                            if let Some(label) = self.selected_bot_label() {
                                details.push(label);
                                if self.starter.is_some() {
                                    let turn = if self
                                        .starter
                                        .as_ref()
                                        .and_then(|path| path.extension())
                                        .is_some_and(|ext| ext == "java")
                                    {
                                        "0.75f"
                                    } else {
                                        "0.75"
                                    };
                                    details.push(format!("Change the turn input from zero to {turn}, then choose Run my bot."));
                                }
                            }
                            items.push(Item::new("Run my bot", Action::Handover(arena.clone())));
                        } else {
                            details.push(format!(
                                "Your bot  {}",
                                bot.manifest.as_ref().expect("selected bot").display()
                            ));
                            items.push(Item::new("Rebuild and restart my bot", Action::Restart));
                        }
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
                        field("Opponent (cpu/external)", "cpu"),
                        field("Time limit in minutes (optional)", ""),
                        field("Match config JSON path (optional)", ""),
                        field("Units per team (optional)", ""),
                    ]));
                    self.host_items(false, items);
                    let arenas = self.api.owned_arenas().await?;
                    for arena in entries(&arenas)
                        .filter(|arena| arena["kind"] == "match" && arena["tournament"] != true)
                    {
                        let id = string(arena, "arenaId")?.to_owned();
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
                    if let Page::Lobby(target) = &self.page {
                        if *target != id {
                            continue;
                        }
                        details.push(format!(
                            "{} match · {id} · {}",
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
                        items.push(
                            Item::new(
                                format!("Recover {} · {id}", value(&joining["ownTeam"], "name")),
                                Action::RecoverClaim(id.clone(), claim.into()),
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
                    for team_info in entries(&joining["openTeams"]) {
                        let team_id = string(team_info, "teamId")?.into();
                        let private = game["joinPath"].is_string();
                        let lock = if private { " · password required" } else { "" };
                        let mut join = Item::new(
                            format!("Join {} · {id}{lock}", value(team_info, "name")),
                            Action::Join(id.clone(), team_id),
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
                items.push(Item::new("Host a tournament", Action::CreateEvent).fields([
                    field("Tournament title", "My tournament"),
                    field("Visibility (public/private)", "public"),
                    field(
                        "Four stage names, separated by commas",
                        "Groups, Playoffs, Semifinal, Final",
                    ),
                    field("Stage advancement (auto/manual)", "auto"),
                    field("Tournament request JSON path (optional)", ""),
                    secret("Private password"),
                ]));
                if let Ok(event) = self.api.owned_tournament().await
                    && let Some(id) = event["id"].as_str().or(event["tournament"]["id"].as_str())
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
            Page::Tournament(id) => {
                items.push(Item::new(
                    "Back to tournaments",
                    Action::ListEvents(self.event_page.0, self.event_page.1),
                ));
                let grant = self.event_grants.get(id).map(|grant| grant.as_str());
                let event = match self.api.tournament(id, grant).await {
                    Ok(event) => event,
                    Err(PlayerError::Api {
                        status: 401 | 403,
                        ref code,
                        ..
                    }) if code != "authentication_required" => {
                        items.push(
                            Item::new("Unlock private tournament", Action::Unlock(id.clone()))
                                .fields([secret("Tournament password")]),
                        );
                        return Ok(());
                    }
                    Err(error) => return Err(error.into()),
                };
                details.push(format!("{}  ·  {id}", value(&event, "title")));
                let tournament = &event["tournament"];
                if let Some(champion) = tournament["champion"].as_str() {
                    details.push(format!("Champion  {champion}"));
                }
                if event["myTeam"].is_object() {
                    details.push(format!("Your team  {}", value(&event["myTeam"], "name")));
                    if let Ok(participation) = self.api.participation(id).await {
                        let status = value(&participation, "status");
                        details.push(format!("Participation  {status}"));
                        for result in entries(&participation["results"]).rev().take(4) {
                            let sides = entries(&result["teams"])
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(" vs ");
                            let winner = result["winner"].as_str().unwrap_or("undecided");
                            details.push(format!("{sides}  ·  {winner}  {}", result["scores"]));
                        }
                        if let Some(match_id) = participation["matchId"].as_str() {
                            items.push(Item::new(
                                format!("Watch your fixture · {match_id}"),
                                Action::EventWatch(id.clone()),
                            ));
                        }
                        if !matches!(status, "eliminated" | "complete") {
                            items.push(Item::new(
                                "Follow tournament with selected bot",
                                Action::Follow(id.clone(), false),
                            ));
                            items.push(
                                Item::new(
                                    "Replace lost credential and launch",
                                    Action::Follow(id.clone(), true),
                                )
                                .confirm(),
                            );
                        }
                    }
                    items.push(Item::new(
                        "Check participation",
                        Action::EventStatus(id.clone()),
                    ));
                } else if tournament["event"]["registrationOpen"] == true {
                    items.push(
                        Item::new("Register your team", Action::Register(id.clone()))
                            .fields([team()]),
                    );
                }
                if event["isOwner"] == true && tournament["archivedAtUnixSeconds"].is_null() {
                    self.event_items(id, &event, items);
                }
            }
            Page::Logs => self.bot_items(items),
        }
        Ok(())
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
            if let Target::Tournament(id) = &bot.target {
                items.push(Item::new(
                    "Watch current tournament fixture",
                    Action::EventWatch(id.clone()),
                ));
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

    fn event_items(&self, id: &str, event: &Value, items: &mut Vec<Item>) {
        let tournament = &event["tournament"];
        let mut push = |label: &str, command: EventCommand, confirm: bool| {
            let mut item = Item::new(label, Action::ManageEvent(id.into(), command));
            item.confirm = confirm;
            items.push(item);
        };
        if tournament["event"]["registrationOpen"] == true {
            push("Lock registration", EventCommand::Lock, true);
        }
        if let Some(stage) = event["activeWave"]["stage"].as_u64().map(|n| n as usize)
            && let Some(fixture) = entries(&event["activeWave"]["fixtures"])
                .find_map(Value::as_u64)
                .map(|n| n as usize)
        {
            push(
                "Prepare current wave",
                EventCommand::Prepare(stage, fixture),
                false,
            );
            push(
                "Start current wave",
                EventCommand::Start(stage, fixture),
                false,
            );
            for index in entries(&event["activeWave"]["fixtures"]).filter_map(Value::as_u64) {
                push(
                    &format!("Retry fixture {}", index + 1),
                    EventCommand::Retry(stage, index as usize),
                    true,
                );
            }
        }
        if let Some(stage) = tournament["event"]["pendingStage"]
            .as_u64()
            .map(|n| n as usize)
        {
            push(
                &format!("Advance to stage {}", stage + 1),
                EventCommand::Advance(stage),
                true,
            );
        }
        push("End and archive tournament", EventCommand::End, true);
        for fixture in entries(&event["liveFixtures"]) {
            if let (Some(stage), Some(index)) =
                (fixture["stage"].as_u64(), fixture["index"].as_u64())
                && let Some(id) =
                    tournament["rounds"][stage as usize][index as usize]["matchId"].as_str()
            {
                items.push(Item::new(
                    format!("Watch fixture {}-{}", stage + 1, index + 1),
                    Action::Watch(id.into()),
                ));
            }
        }
    }
}
