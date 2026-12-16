use super::*;

#[derive(Default)]
pub(super) struct Snapshot {
    detail: Value,
    participation: Value,
    error: Option<String>,
    locked: bool,
}

impl App {
    pub(super) fn event_page_id(&self) -> Option<&str> {
        match &self.page {
            Page::Tournament(id) | Page::Fixtures(id) | Page::Fixture(id, ..) => Some(id),
            _ => None,
        }
    }

    pub(super) fn followed_event(&self) -> Option<&str> {
        match &self.active.as_ref()?.target {
            Target::Tournament(id) => Some(id),
            _ => None,
        }
    }

    pub fn shows_event(&self) -> bool {
        self.event_page_id().is_some()
            || (self.page == Page::Logs && self.followed_event().is_some())
    }

    fn tracked_bot_event(&self) -> Option<&str> {
        self.followed_event().filter(|_| {
            self.page == Page::Logs
                || self
                    .active
                    .as_ref()
                    .is_some_and(|bot| bot.process.is_some())
        })
    }

    pub fn tracks_event(&self) -> bool {
        self.signed_in && (self.event_page_id().is_some() || self.tracked_bot_event().is_some())
    }

    async fn fetch_event(&self, id: &str) -> std::result::Result<Snapshot, PlayerError> {
        let grant = self.event_grants.get(id).map(|g| g.as_str());
        let detail = match self.api.tournament(id, grant).await {
            Err(PlayerError::Api {
                status: 401 | 403,
                code,
                ..
            }) if code != "authentication_required" => {
                return Ok(Snapshot {
                    locked: true,
                    ..Default::default()
                });
            }
            response => response?,
        };
        let participation = if detail["myTeam"].is_object() {
            self.api.participation(id).await?
        } else {
            Value::Null
        };
        Ok(Snapshot {
            detail,
            participation,
            ..Default::default()
        })
    }

    pub async fn refresh_events(&mut self) {
        if !self.tracks_event() {
            self.events.clear();
            return;
        }
        let mut ids: Vec<_> = [self.event_page_id(), self.tracked_bot_event()]
            .into_iter()
            .flatten()
            .map(str::to_owned)
            .collect();
        ids.dedup();
        self.events.retain(|id, _| ids.contains(id));
        for id in ids {
            match self.fetch_event(&id).await {
                Ok(snapshot) => {
                    self.events.insert(id, snapshot);
                }
                Err(error) => {
                    if self.account_expired(&error) {
                        return;
                    }
                    let snapshot = self.events.entry(id).or_default();
                    if matches!(
                        error,
                        PlayerError::Api {
                            status: 401 | 403 | 404,
                            ..
                        }
                    ) {
                        *snapshot = Snapshot::default();
                    }
                    snapshot.error = Some(error.to_string());
                }
            }
        }
    }

    pub(super) fn tournament_menu(
        &self,
        id: &str,
        details: &mut Vec<String>,
        items: &mut Vec<Item>,
    ) {
        let back = match self.page {
            Page::Fixtures(_) => Item::new("Back to tournament", Action::Tournament(id.into())),
            Page::Fixture(..) => Item::new("All fixtures", Action::Open(Page::Fixtures(id.into()))),
            _ => Item::new(
                "Back to tournaments",
                Action::ListEvents(self.event_page.0, self.event_page.1),
            ),
        };
        items.push(back);
        let Some(snapshot) = self.events.get(id) else {
            return;
        };
        if snapshot.locked {
            items.push(
                Item::new("Unlock private tournament", Action::Unlock(id.into()))
                    .fields([secret("Tournament password")]),
            );
            return;
        }
        if let Some(error) = &snapshot.error {
            let status = if snapshot.detail.is_null() {
                "Tournament unavailable"
            } else {
                "Refresh failed · stale data"
            };
            details.push(format!("{status} · {error}"));
        }
        let event = &snapshot.detail;
        if event.is_null() {
            return;
        }
        let tournament = &event["tournament"];
        match &self.page {
            Page::Fixtures(_) => {
                details.push(format!("{} · All fixtures", value(event, "title")));
                for (stage, round) in entries(&tournament["rounds"]).enumerate().rev() {
                    for (index, _) in entries(round).enumerate() {
                        items.push(fixture_item(id, event, stage, index));
                    }
                }
                if items.len() == 1 {
                    details.push("Fixtures appear when registration closes.".into());
                }
            }
            Page::Fixture(_, stage, index) => {
                let (stage, index) = (*stage, *index);
                let fixture = &tournament["rounds"][stage][index];
                details.push(format!(
                    "{} · Fixture {}",
                    fixture_name(event, stage, index),
                    index + 1
                ));
                let live = live_fixture(event, stage, index);
                for team in entries(&fixture["teams"]).filter_map(Value::as_str) {
                    let name = team_name(event, team);
                    let score = score(fixture, live, team);
                    details.push(match score {
                        Some(n) => format!("{n}  {name}"),
                        None => name.into(),
                    });
                }
                if let Some(live) = live
                    && event["isOwner"] == true
                {
                    details.push(readiness(fixture, live));
                }
                details.extend(outcome(event, fixture, live));
                fixture_actions(id, event, stage, index, items);
            }
            _ => {
                if event["isOwner"] == true {
                    details.push(format!(
                        "{} · Registered teams  {}",
                        value(event, "title"),
                        entries(&tournament["config"]["teams"]).len()
                    ));
                    for live in entries(&event["liveFixtures"]).filter(|l| l["phase"] == "lobby") {
                        if let (Some(stage), Some(index)) =
                            (live["stage"].as_u64(), live["index"].as_u64())
                        {
                            let (stage, index) = (stage as usize, index as usize);
                            let fixture = &tournament["rounds"][stage][index];
                            items.push(Item::new(
                                format!("Fixture {} · {}", index + 1, readiness(fixture, live)),
                                Action::Open(Page::Fixture(id.into(), stage, index)),
                            ));
                        }
                    }
                } else {
                    details.push(value(event, "title").into());
                }
                if let Some(champion) = tournament["champion"].as_str() {
                    details.push(format!("Champion  {}", team_name(event, champion)));
                }
                let team = event["myTeam"]["id"].as_str();
                if let Some(team) = team {
                    details.push(format!("Your team  {}", team_name(event, team)));
                    participant_details(event, &snapshot.participation, team, details);
                    if let Some((stage, index)) =
                        current_fixture(snapshot).or_else(|| awaiting_fixture(event, team))
                    {
                        let item = fixture_item(id, event, stage, index);
                        items.push(Item::new(
                            format!("Your fixture · {}", item.label),
                            item.action,
                        ));
                        fixture_actions(id, event, stage, index, items);
                    } else if let Some((stage, index, _)) = latest_result(event, team) {
                        let item = fixture_item(id, event, stage, index);
                        items.push(Item::new(
                            format!("Your last fixture · {}", item.label),
                            item.action,
                        ));
                        fixture_actions(id, event, stage, index, items);
                    }
                    let bot_running = self
                        .active
                        .as_ref()
                        .is_some_and(|bot| bot.process.is_some());
                    if self.followed_event() == Some(id) || bot_running {
                        items.push(Item::new("View bot logs", Action::Open(Page::Logs)));
                    }
                    if !bot_running
                        && snapshot.error.is_none()
                        && matches!(
                            snapshot.participation["status"].as_str(),
                            Some("waiting" | "playable")
                        )
                    {
                        items.push(Item::new(
                            "Follow tournament with selected bot",
                            Action::Follow(id.into(), false),
                        ));
                        items.push(
                            Item::new(
                                "Replace lost credential and launch",
                                Action::Follow(id.into(), true),
                            )
                            .confirm(),
                        );
                    }
                } else if snapshot.error.is_none()
                    && tournament["event"]["registrationOpen"] == true
                {
                    items.push(
                        Item::new("Register your team", Action::Register(id.into())).fields([
                            field(
                                "Team name (required)",
                                self.settings.current().team.as_deref().unwrap_or_default(),
                            ),
                        ]),
                    );
                }
                items.push(Item::new(
                    "Browse all fixtures and results",
                    Action::Open(Page::Fixtures(id.into())),
                ));
                if snapshot.error.is_none() {
                    organizer_items(id, event, items);
                    Self::practice_stage_items(id, event, items);
                }
            }
        }
    }

    pub(super) fn event_log_items(
        &self,
        id: &str,
        details: &mut Vec<String>,
        items: &mut Vec<Item>,
    ) {
        items.push(Item::new("View tournament", Action::Tournament(id.into())));
        if let Some(snapshot) = self.events.get(id) {
            if snapshot.error.is_some() {
                details.push("Tournament refresh failed · stale data".into());
            }
            if let Some(team) = snapshot.detail["myTeam"]["id"].as_str() {
                participant_details(&snapshot.detail, &snapshot.participation, team, details);
                let fixture = current_fixture(snapshot).or_else(|| {
                    latest_result(&snapshot.detail, team).map(|(stage, index, _)| (stage, index))
                });
                if let Some((stage, index)) = fixture {
                    fixture_actions(id, &snapshot.detail, stage, index, items);
                }
            }
        }
    }

    pub(super) async fn fixture_watch_url(
        &self,
        id: &str,
        stage: usize,
        index: usize,
        expected: &str,
    ) -> Result<url::Url> {
        let event = self
            .api
            .tournament(id, self.event_grants.get(id).map(|g| g.as_str()))
            .await?;
        let fixture = &event["tournament"]["rounds"][stage][index];
        let live = live_fixture(&event, stage, index);
        if live.is_none() || fixture["matchId"].as_str() != Some(expected) {
            return Err(err(
                "This fixture is no longer live. Browse fixtures for its result or replay.",
            ));
        }
        let own = event["myTeam"]["id"]
            .as_str()
            .is_some_and(|id| entries(&fixture["teams"]).any(|team| team == id));
        let url = if own || event["isOwner"] == true {
            if own && self.api.participation(id).await?["matchId"].as_str() != Some(expected) {
                return Err(err("Your fixture changed. Select the current fixture."));
            }
            self.api.watch_link(expected).await?
        } else {
            let path = live
                .and_then(|l| l["watchPath"].as_str())
                .ok_or_else(|| err("Live spectator path unavailable"))?;
            let origin = url::Url::parse(&self.api.origin())?;
            let target = origin.join(path)?;
            if target.origin() != origin.origin() || !path.starts_with("/watch/") {
                return Err(err("Invalid spectator path"));
            }
            target
        };
        Ok(url)
    }
}

fn current_fixture(snapshot: &Snapshot) -> Option<(usize, usize)> {
    let current = snapshot.participation["matchId"].as_str()?;
    let event = &snapshot.detail;
    for live in entries(&event["liveFixtures"]) {
        let stage = live["stage"].as_u64()? as usize;
        let index = live["index"].as_u64()? as usize;
        if event["tournament"]["rounds"][stage][index]["matchId"].as_str() == Some(current) {
            return Some((stage, index));
        }
    }
    None
}

fn awaiting_fixture(event: &Value, team: &str) -> Option<(usize, usize)> {
    let wave = &event["activeWave"];
    let stage = wave["stage"].as_u64()? as usize;
    let round = &event["tournament"]["rounds"][stage];
    entries(&wave["fixtures"])
        .filter_map(Value::as_u64)
        .map(|n| n as usize)
        .find(|index| {
            live_fixture(event, stage, *index).is_none()
                && entries(&round[*index]["teams"]).any(|id| id == team)
        })
        .map(|index| (stage, index))
}

fn stage_name(event: &Value, stage: usize) -> &str {
    event["tournament"]["config"]["stages"][stage]["name"]
        .as_str()
        .unwrap_or("Stage")
}

fn team_name<'a>(event: &'a Value, id: &str) -> &'a str {
    entries(&event["tournament"]["config"]["teams"])
        .find(|t| t["id"] == id)
        .and_then(|t| t["name"].as_str())
        .unwrap_or("Unknown team")
}

fn readiness(fixture: &Value, live: &Value) -> String {
    let total = entries(&fixture["teams"]).len();
    let ready = live["readyTeams"]
        .as_u64()
        .map(|n| format!("{n}/{total}"))
        .unwrap_or_else(|| "unavailable".into());
    format!(
        "Ready {ready} · connected {}/{total}",
        live["players"].as_u64().unwrap_or_default()
    )
}

fn live_fixture(event: &Value, stage: usize, index: usize) -> Option<&Value> {
    entries(&event["liveFixtures"]).find(|live| live["stage"] == stage && live["index"] == index)
}

fn score(fixture: &Value, live: Option<&Value>, team: &str) -> Option<u64> {
    let scores = fixture["scores"]
        .as_array()
        .or_else(|| live?["scores"].as_array())?;
    scores.iter().find(|row| row["teamId"] == team)?["score"].as_u64()
}

fn outcome(event: &Value, fixture: &Value, live: Option<&Value>) -> Vec<String> {
    if let Some(winner) = fixture["winner"].as_str() {
        let name = team_name(event, winner);
        if fixture["scores"].is_null() {
            return vec![format!("Bye · {name} advances")];
        }
        let mut lines = vec![format!("Winner  {name}")];
        if entries(&fixture["teams"]).filter_map(Value::as_str).any(|team| {
            matches!((score(fixture,None,winner),score(fixture,None,team)),(Some(a),Some(b)) if a>b)
        }) {
            lines[0].push_str(" · on score");
        }
        if let Some(decision) = fixture["decision"].as_str() {
            if decision == "sudden_death" {
                lines.push("Sudden death victory".into());
            } else if matches!(decision, "pickups" | "random") {
                let reason = if decision == "random" {
                    "Random draw"
                } else {
                    "Won on pickups"
                };
                let counts = entries(&fixture["scores"])
                    .map(|s| {
                        format!(
                            "{} {}",
                            team_name(event, value(s, "teamId")),
                            s["flagPickups"]
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" · ");
                lines.push(format!("{reason} · Pickups · {counts}"));
            }
        } else if fixture["group"].is_null() && entries(&fixture["teams"]).count() == 2 {
            let other = entries(&fixture["teams"])
                .filter_map(Value::as_str)
                .find(|id| *id != winner);
            if let Some(other) = other
                && let Some(n) = score(fixture, None, winner)
                && score(fixture, None, other) == Some(n)
            {
                let seed = |id: &str| {
                    entries(&event["tournament"]["event"]["playoffSeeds"])
                        .position(|t| t == id)
                        .map(|i| i + 1)
                };
                if let (Some(a), Some(b)) = (seed(winner), seed(other))
                    && a < b
                {
                    lines.push(format!(
                        "Tied after overtime · playoff seed {a} over seed {b}"
                    ));
                }
            }
        }
        lines
    } else if fixture["scores"].is_array() {
        vec!["Draw".into()]
    } else if let Some(live) = live {
        vec![format!(
            "{}{}",
            value(live, "phase"),
            if live["clock"]["overtime"] == true {
                " · overtime"
            } else {
                ""
            }
        )]
    } else if !event["tournament"]["archivedAtUnixSeconds"].is_null() {
        vec!["Unplayed".into()]
    } else if fixture["matchId"].is_string() {
        vec!["Interrupted".into()]
    } else {
        vec!["Scheduled".into()]
    }
}

fn fixture_name(event: &Value, stage: usize, index: usize) -> String {
    let places = &event["tournament"]["rounds"][stage][index]["positions"];
    if let (Some(first), Some(last)) = (places[0].as_u64(), places[1].as_u64())
        && first > 1
    {
        return format!("{} · Places {first}–{last}", stage_name(event, stage));
    }
    stage_name(event, stage).into()
}

fn fixture_item(id: &str, event: &Value, stage: usize, index: usize) -> Item {
    let fixture = &event["tournament"]["rounds"][stage][index];
    let live = live_fixture(event, stage, index);
    let sides: Vec<_> = entries(&fixture["teams"])
        .filter_map(Value::as_str)
        .map(|team| {
            let name = team_name(event, team);
            match score(fixture, live, team) {
                Some(n) => format!("{name} {n}"),
                None => name.into(),
            }
        })
        .collect();
    Item::new(
        format!(
            "{} · {}",
            if fixture["positions"][0].as_u64().unwrap_or(0) > 1 {
                format!(
                    "{} · Fixture {}",
                    fixture_name(event, stage, index),
                    index + 1
                )
            } else {
                format!("{} {}", stage_name(event, stage), index + 1)
            },
            sides.join(" vs ")
        ),
        Action::Open(Page::Fixture(id.into(), stage, index)),
    )
}

fn fixture_actions(id: &str, event: &Value, stage: usize, index: usize, items: &mut Vec<Item>) {
    let fixture = &event["tournament"]["rounds"][stage][index];
    if live_fixture(event, stage, index).is_some()
        && let Some(match_id) = fixture["matchId"].as_str()
    {
        items.push(Item::new(
            "Watch live in browser [o]",
            Action::EventWatch(id.into(), stage, index, match_id.into()),
        ));
    }
    if fixture["hasReplay"] == true {
        items.push(Item::new(
            "Watch replay in browser",
            Action::EventReplay(id.into(), stage, index),
        ));
    }
}

fn latest_result<'a>(event: &'a Value, team: &str) -> Option<(usize, usize, &'a Value)> {
    let rounds = &event["tournament"]["rounds"];
    entries(rounds)
        .enumerate()
        .rev()
        .find_map(|(stage, round)| {
            entries(round)
                .enumerate()
                .rev()
                .find(|(_, f)| {
                    entries(&f["teams"]).any(|t| t == team)
                        && (f["scores"].is_array() || f["winner"].is_string())
                })
                .map(|(index, f)| (stage, index, f))
        })
}

fn participant_details(event: &Value, state: &Value, team: &str, details: &mut Vec<String>) {
    let status = state["status"].as_str().unwrap_or("unavailable");
    let places = &event["tournament"]["event"]["positions"][team];
    if let (Some(first), Some(last)) = (places[0].as_u64(), places[1].as_u64()) {
        let rank = if first == last {
            format!("Place {first}")
        } else {
            format!("Places {first}–{last}")
        };
        details.push(format!("Participation  {status} · {rank}"));
        if let Some((stage, index, fixture)) = latest_result(event, team) {
            details.push(fixture_item("", event, stage, index).label);
            details.extend(outcome(event, fixture, None));
        }
        return;
    }
    let Some((stage, index, fixture)) = latest_result(event, team) else {
        details.push(format!("Participation  {status}"));
        return;
    };
    let eliminated = if fixture["group"].is_null() {
        fixture["winner"]
            .as_str()
            .is_some_and(|winner| winner != team)
    } else {
        event["tournament"]["event"]["playoffSeeds"]
            .as_array()
            .is_some_and(|seeds| !seeds.is_empty() && !seeds.iter().any(|id| id == team))
    };
    if eliminated {
        details.push(format!(
            "Participation  {status} · Eliminated in {}",
            stage_name(event, stage)
        ));
    } else {
        details.push(format!("Participation  {status}"));
    }
    details.push(fixture_item("", event, stage, index).label);
    details.extend(outcome(event, fixture, None));
}

pub(super) fn replay_url(origin: &str, id: &str, stage: usize, index: usize) -> Result<String> {
    let mut url = url::Url::parse(origin)?;
    url.path_segments_mut()
        .map_err(|_| err("Invalid server URL"))?
        .clear()
        .push("tournaments")
        .push(id);
    url.query_pairs_mut()
        .append_pair("stage", &(stage + 1).to_string())
        .append_pair("match", &(index + 1).to_string())
        .append_pair("replay", "1");
    Ok(url.into())
}

pub(super) fn organizer_items(id: &str, event: &Value, items: &mut Vec<Item>) {
    let tournament = &event["tournament"];
    if event["isOwner"] != true || !tournament["archivedAtUnixSeconds"].is_null() {
        return;
    }
    let mut push = |label: String, command, confirm| {
        let mut item = Item::new(label, Action::ManageEvent(id.into(), command));
        item.confirm = confirm;
        items.push(item);
    };
    if tournament["event"]["registrationOpen"] == true {
        push("Lock registration".into(), EventCommand::Lock, true);
    }
    if let Some(stage) = event["activeWave"]["stage"].as_u64().map(|n| n as usize) {
        let indices: Vec<_> = entries(&event["activeWave"]["fixtures"])
            .filter_map(Value::as_u64)
            .map(|n| n as usize)
            .collect();
        if let Some(first) = indices.first().copied() {
            let wave = if stage == 3 && tournament["event"]["format"] == "fullPlacement" {
                match (indices.contains(&0), indices.len()) {
                    (false, _) => "placement finals",
                    (true, 1) => "grand final",
                    _ => "finals",
                }
            } else {
                "current wave"
            };
            if indices
                .iter()
                .any(|i| live_fixture(event, stage, *i).is_none())
            {
                push(
                    format!("Prepare {wave}"),
                    EventCommand::Prepare(stage, first),
                    false,
                );
            } else if indices
                .iter()
                .any(|i| live_fixture(event, stage, *i).is_some_and(|l| l["phase"] == "lobby"))
            {
                push(
                    format!("Start {wave}"),
                    EventCommand::Start(stage, first),
                    false,
                );
            }
            for index in indices {
                if let Some(match_id) = tournament["rounds"][stage][index]["matchId"].as_str() {
                    push(
                        format!("Retry {}", fixture_item(id, event, stage, index).label),
                        EventCommand::Retry(stage, index, match_id.into()),
                        true,
                    );
                }
            }
        }
    }
    if let Some(stage) = tournament["event"]["pendingStage"].as_u64() {
        push(
            format!("Advance to {}", stage_name(event, stage as usize)),
            EventCommand::Advance(stage as usize),
            true,
        );
    }
    push("End and archive tournament".into(), EventCommand::End, true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readiness_counts_setups_separately_and_handles_older_servers() {
        let fixture = json!({"teams":["one","two"]});
        assert_eq!(
            readiness(&fixture, &json!({"players":2,"readyTeams":1})),
            "Ready 1/2 · connected 2/2"
        );
        assert_eq!(
            readiness(&fixture, &json!({"players":2})),
            "Ready unavailable · connected 2/2"
        );
    }

    fn championship() -> Value {
        json!({
            "title":"Office cup", "myTeam":{"id":"a","name":"Drift Terns"},
            "tournament":{
                "config":{"teams":[{"id":"a","name":"Drift Terns"},{"id":"b","name":"Java Kestrels"},
                    {"id":"c","name":"Laneway Lynx"}], "stages":[{}, {}, {"name":"Semifinal"}, {"name":"Final"}]},
                "rounds":[[],[],[{},{"teams":["a","b"],"scores":[{"teamId":"b","score":0},{"teamId":"a","score":0}],
                    "winner":"b","hasReplay":true}], [{"teams":["c","b"],"scores":[{"teamId":"b","score":13},{"teamId":"c","score":4}],
                    "winner":"b","hasReplay":true}]],
                "event":{"playoffSeeds":["t1","t2","t3","t4","t5","b","a"]},
                "champion":"b","archivedAtUnixSeconds":42
            }
        })
    }

    #[tokio::test]
    async fn archive_keeps_elimination_round_champion_and_other_teams_replay() {
        let mut app = App::with_settings(Journal::default(), None, Settings::default()).unwrap();
        app.events.insert(
            "cup".into(),
            Snapshot {
                detail: championship(),
                participation: json!({"status":"complete"}),
                ..Default::default()
            },
        );
        app.page = Page::Tournament("cup".into());
        let view = app.cached_view().await;
        assert!(
            view.details
                .iter()
                .any(|line| line == "Champion  Java Kestrels")
        );
        assert!(
            view.details
                .iter()
                .any(|line| line.contains("Eliminated in Semifinal"))
        );
        assert!(
            view.details
                .iter()
                .any(|line| line == "Tied after overtime · playoff seed 6 over seed 7")
        );
        assert!(view.details.len() <= 7);
        let mut log_items = Vec::new();
        app.event_log_items("cup", &mut Vec::new(), &mut log_items);
        assert!(
            log_items
                .iter()
                .any(|item| matches!(item.action, Action::EventReplay(_, 2, 1)))
        );
        assert!(
            view.items
                .iter()
                .any(|item| matches!(item.action, Action::EventReplay(_, 2, 1)))
        );
        assert!(
            !view
                .items
                .iter()
                .any(|item| matches!(item.action, Action::Follow(..) | Action::EventWatch(..)))
        );
        app.page = Page::Fixtures("cup".into());
        let list = app.cached_view().await;
        assert!(
            list.items
                .iter()
                .any(|item| item.label == "Final 1 · Laneway Lynx 4 vs Java Kestrels 13")
        );
        app.page = Page::Fixture("cup".into(), 3, 0);
        let fixture = app.cached_view().await;
        assert!(
            fixture
                .details
                .iter()
                .any(|line| line == "Winner  Java Kestrels · on score")
        );
        assert!(
            fixture
                .items
                .iter()
                .any(|item| matches!(item.action, Action::EventReplay(_, 3, 0)))
        );
        assert_eq!(
            replay_url("https://example.org", "cup", 2, 1).unwrap(),
            "https://example.org/tournaments/cup?stage=3&match=2&replay=1"
        );
    }

    #[tokio::test]
    async fn repeated_watches_mint_new_links_and_recheck_ended_fixtures() {
        use tokio::{
            io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let mut settings = Settings::default();
        settings.current_mut().server = server.clone();
        let mut app = App::with_settings(Journal::default(), None, settings).unwrap();
        app.signed_in = true;
        app.page = Page::Tournament("cup".into());
        let mut live = championship();
        live["myTeam"] = json!({"id":"b"});
        live["tournament"]["rounds"][3][0] = json!({"teams":["b","c"],"matchId":"final"});
        live["liveFixtures"] = json!([{"stage":3,"index":0,"phase":"running"}]);
        let detail = "GET /api/v2/tournaments/cup";
        let participation = "GET /api/v2/tournaments/cup/participation";
        let mint = "POST /api/v2/matches/final/watch-link";
        let playing = json!({"status":"playable","matchId":"final"});
        let responses = vec![
            (detail, live.clone()),
            (participation, playing.clone()),
            (detail, live.clone()),
            (participation, playing.clone()),
            (mint, json!({"path":"/watch/test#first"})),
            (detail, live.clone()),
            (participation, playing),
            (mint, json!({"path":"/watch/test#second"})),
            (detail, live),
            (participation, json!({"status":"waiting"})),
            (detail, championship()),
            (detail, championship()),
            (participation, json!({"status":"complete"})),
        ];
        let http = tokio::spawn(async move {
            for (route, body) in responses {
                let (mut client, _) = listener.accept().await.unwrap();
                let mut line = String::new();
                let mut reader = BufReader::new(&mut client);
                reader.read_line(&mut line).await.unwrap();
                assert_eq!(line.trim_end(), format!("{route} HTTP/1.1"));
                loop {
                    line.clear();
                    reader.read_line(&mut line).await.unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                }
                let body = body.to_string();
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                client.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let initial = app.view().await;
        assert!(
            initial
                .items
                .iter()
                .any(|i| matches!(i.action, Action::EventWatch(..)))
        );
        for token in ["first", "second"] {
            let fresh = app.fixture_watch_url("cup", 3, 0, "final").await.unwrap();
            assert_eq!(fresh.fragment(), Some(token));
            assert!(app.watch_url.is_none());
        }
        assert!(app.fixture_watch_url("cup", 3, 0, "final").await.is_err());
        assert!(app.fixture_watch_url("cup", 3, 0, "final").await.is_err());
        let archived = app.view().await;
        assert!(
            !archived
                .items
                .iter()
                .any(|i| matches!(i.action, Action::EventWatch(..)))
        );
        http.await.unwrap();
        let stale = app.view().await;
        assert!(stale.details.iter().any(|line| line.contains("stale data")));
        assert!(
            stale
                .details
                .iter()
                .any(|line| line.contains("Java Kestrels"))
        );
    }

    #[test]
    fn stale_match_ids_cannot_select_a_successor_fixture() {
        let mut detail = championship();
        detail["tournament"]["rounds"][3][0] = json!({"teams":["b","c"],"matchId":"new"});
        detail["tournament"]["archivedAtUnixSeconds"] = Value::Null;
        detail["isOwner"] = json!(true);
        detail["activeWave"] = json!({"stage":3,"fixtures":[0]});
        detail["liveFixtures"] = json!([{"stage":3,"index":0,"phase":"lobby"}]);
        let mut snapshot = Snapshot {
            detail,
            participation: json!({"matchId":"old"}),
            ..Default::default()
        };
        assert_eq!(current_fixture(&snapshot), None);
        snapshot.participation["matchId"] = json!("new");
        assert_eq!(current_fixture(&snapshot), Some((3, 0)));
        let mut items = Vec::new();
        organizer_items("cup", &snapshot.detail, &mut items);
        assert!(
            items
                .iter()
                .any(|i| matches!(i.action, Action::ManageEvent(_, EventCommand::Start(3, 0))))
        );
        assert!(
            !items
                .iter()
                .any(|i| matches!(i.action, Action::ManageEvent(_, EventCommand::Prepare(..))))
        );
        assert!(items.iter().any(
            |i| matches!(&i.action,Action::ManageEvent(_,EventCommand::Retry(3,0,id)) if id=="new")
        ));
        snapshot.detail["liveFixtures"][0]["phase"] = json!("running");
        items.clear();
        organizer_items("cup", &snapshot.detail, &mut items);
        assert!(
            !items
                .iter()
                .any(|i| matches!(i.action, Action::ManageEvent(_, EventCommand::Start(..))))
        );
    }

    #[test]
    fn group_draws_and_byes_do_not_get_a_playoff_tiebreak() {
        let event = championship();
        let mut fixture = event["tournament"]["rounds"][2][1].clone();
        fixture["group"] = json!(0);
        fixture["winner"] = Value::Null;
        assert_eq!(outcome(&event, &fixture, None), ["Draw"]);
        assert_eq!(
            outcome(&event, &json!({"winner":"b","teams":["b"]}), None),
            ["Bye · Java Kestrels advances"]
        );
    }
}
