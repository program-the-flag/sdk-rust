mod menu;
mod quick_play;
mod tournament;

use quick_play::MatchReadout;

use crate::{
    Result,
    bot::{Bot, Connection, Journal, Process},
    err,
    profile::{self, Profile, Settings},
};
use program_the_flag_sdk::{
    Session,
    player::{PlayerClient, PlayerError},
    protocol::{ControllerType, MatchPhase, PracticeUnitStats, ServerMessage},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::Path,
    time::{Duration, Instant},
};
use tokio::sync::watch;
use zeroize::Zeroizing;

fn next_opponent(level: ControllerType) -> ControllerType {
    match level {
        ControllerType::Cpu => ControllerType::CpuAdvanced,
        ControllerType::CpuAdvanced => ControllerType::CpuXtreme,
        _ => ControllerType::Cpu,
    }
}

fn cpu_label(level: ControllerType) -> &'static str {
    match level {
        ControllerType::CpuAdvanced => "CPU - Advanced",
        ControllerType::CpuXtreme => "xtreme-CPU",
        ControllerType::Cpu => "CPU",
        ControllerType::External => "External",
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PracticeField {
    Scripted,
    Exercise(&'static crate::Exercise),
    Builtin {
        id: String,
        name: String,
    },
    Tournament {
        id: String,
        stage: usize,
        side: usize,
        placement_size: Option<u64>,
        name: String,
    },
}

impl PracticeField {
    fn label(&self) -> String {
        match self {
            Self::Exercise(item) => item.name.clone(),
            Self::Scripted => "Scripted training course".into(),
            Self::Builtin { name, .. } => name.clone(),
            Self::Tournament { name, side, .. } => format!("{name} · side {}", side + 1),
        }
    }

    fn preset(&self) -> Option<(&str, usize, usize)> {
        match self {
            Self::Tournament {
                id, stage, side, ..
            } => Some((id, *stage, *side)),
            _ => None,
        }
    }

    fn competitive(&self) -> bool {
        match self {
            Self::Scripted => false,
            Self::Exercise(item) => item.opponent == "cpu",
            Self::Builtin { .. } | Self::Tournament { .. } => true,
        }
    }

    fn setup(&self) -> Value {
        match self {
            Self::Exercise(item) => json!({"presetId":item.id}),
            Self::Scripted => json!({}),
            Self::Builtin { id, .. } => json!({ "mapId": id }),
            Self::Tournament {
                id, stage, side, ..
            } => {
                let mut preset = json!({"tournamentId":id,"stage":stage,"side":side});
                if matches!(
                    self,
                    Self::Tournament {
                        placement_size: Some(_),
                        ..
                    }
                ) {
                    preset["placement"] = json!(true);
                }
                json!({"preset":preset})
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TestTarget {
    Standalone,
    Follow(String, bool),
    Restart,
}

impl TestTarget {
    pub fn back(&self) -> Page {
        match self {
            Self::Follow(id, _) => Page::Tournament(id.clone()),
            Self::Restart => Page::Logs,
            Self::Standalone => Page::Bots,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TestView {
    Offer,
    Results,
    Logs,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Test(TestTarget, TestView),
    Main,
    Profiles,
    Bots,
    Practice,
    PracticeSetup(PracticeField),
    PracticeFields,
    Local,
    Matches,
    Lobby(String),
    RunningMatch(String),
    Tournaments,
    Logs,
    Tournament(String),
    Fixtures(String),
    Fixture(String, usize, usize),
}

impl Page {
    pub const TABS: [Self; 7] = [
        Self::Main,
        Self::Bots,
        Self::Practice,
        Self::Matches,
        Self::Tournaments,
        Self::Profiles,
        Self::Logs,
    ];
    fn needs_login(&self) -> bool {
        matches!(
            self,
            Self::Practice
                | Self::PracticeSetup(_)
                | Self::PracticeFields
                | Self::Matches
                | Self::RunningMatch(_)
                | Self::Lobby(_)
                | Self::Tournaments
                | Self::Fixtures(_)
                | Self::Fixture(..)
                | Self::Tournament(_)
        )
    }
    pub fn tab(&self) -> usize {
        let parent = match self {
            Self::Test(target, _) => return target.back().tab(),
            Self::Lobby(_) | Self::RunningMatch(_) => &Self::Matches,
            Self::Local | Self::PracticeSetup(_) | Self::PracticeFields => &Self::Practice,
            Self::Tournament(_) | Self::Fixtures(_) | Self::Fixture(..) => &Self::Tournaments,
            page => page,
        };
        Self::TABS
            .iter()
            .position(|page| page == parent)
            .expect("top-level tab")
    }
}

pub const TAB_LABELS: [&str; 7] = [
    "Main menu",
    "Bots",
    "Practice",
    "Matches",
    "Tournaments",
    "Profiles",
    "Logs",
];

#[derive(Clone, PartialEq)]
pub enum Action {
    Open(Page),
    LaunchPractice(PracticeField),
    Local,
    LocalExercise(&'static crate::Exercise),
    LocalLaunch(String),
    LocalStop(String),
    LocalWatch,
    LocalEnd,
    FindLobby,
    AddProfile,
    Switch(String),
    Login(bool),
    Logout,
    Team,
    SelectBot,
    CheckBot,
    TestBot(TestTarget),
    SkipTest(TestTarget),
    Practice,
    RecoverPractice(Value),
    Stop,
    Restart,
    Leave,
    EndPractice(String),
    Join(String),
    ConnectClaim {
        id: String,
        claim: String,
        replace: bool,
    },
    CreateMatch,
    QuickPlay(ControllerType),
    ToggleOpponent,
    WatchInBrowser(String),
    Attach(Value),
    Host(HostCommand),
    EndMatch(String),
    Detach,
    Watch(String),
    WatchPractice(Value),
    Tournament(String),
    ListEvents(bool, usize),
    Unlock(String),
    Register(String),
    Follow(String, bool),
    EventWatch(String, usize, usize, String),
    EventReplay(String, usize, usize),
    CreateEvent,
    LoadEvent,
    ConfirmEvent,
    ManageEvent(String, EventCommand),
    Quit,
}

impl Action {
    fn needs_login(&self) -> bool {
        match self {
            Self::Open(page) => page.needs_login(),
            Self::Local
            | Self::LocalLaunch(_)
            | Self::LocalStop(_)
            | Self::LocalWatch
            | Self::LocalEnd
            | Self::AddProfile
            | Self::Switch(_)
            | Self::Login(_)
            | Self::Team
            | Self::SelectBot
            | Self::CheckBot
            | Self::TestBot(TestTarget::Standalone | TestTarget::Restart)
            | Self::SkipTest(TestTarget::Restart)
            | Self::Stop
            | Self::Detach
            | Self::Restart
            | Self::Quit => false,
            _ => true,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum HostCommand {
    Start,
    Pause,
    Resume,
    Reset,
    ResetPractice,
}

#[derive(Clone, PartialEq)]
pub enum EventCommand {
    Lock,
    Prepare(usize, usize),
    Start(usize, usize),
    Retry(usize, usize, String),
    Advance(usize),
    End,
}

#[derive(Clone)]
pub struct Field {
    pub label: &'static str,
    pub default: String,
    pub secret: bool,
}

pub fn field(label: &'static str, default: impl Into<String>) -> Field {
    Field {
        label,
        default: default.into(),
        secret: false,
    }
}

pub fn secret(label: &'static str) -> Field {
    Field {
        label,
        default: String::new(),
        secret: true,
    }
}

#[derive(Clone)]
pub struct Item {
    pub label: String,
    pub action: Action,
    pub fields: Vec<Field>,
    pub confirm: bool,
}

impl Item {
    fn retry_team_name(&mut self, error: &PlayerError, name: &str) -> Option<&'static str> {
        let PlayerError::Api { code, .. } = error else {
            return None;
        };
        let notice = match (&self.action, code.as_str()) {
            (Action::Join(_), "team_name_taken") => {
                "Name taken in this match. Choose another or press Ctrl+U for automatic."
            }
            (Action::Register(_), "team_name_taken") => {
                "Name taken in this tournament. Choose another name."
            }
            (Action::Register(_), "invalid_team_name") => {
                "Enter a tournament team name of 1–128 bytes."
            }
            _ => return None,
        };
        // Keep the original form, including the lobby ID, without retaining its password.
        self.fields.first_mut()?.default = name.into();
        Some(notice)
    }

    pub fn auth(signup: bool, email: &str) -> Self {
        let mut item = Self::new(
            if signup {
                "Create a beta account"
            } else {
                "Login"
            },
            Action::Login(signup),
        )
        .fields([field("Email", email), secret("Password")]);
        if signup {
            item.fields.push(secret("Beta key"));
        }
        item
    }
    fn find_lobby() -> Self {
        Self::new("Join by link or lobby ID", Action::FindLobby)
            .fields([field("Games match link or lobby ID", "")])
    }

    pub fn open(page: Page) -> Self {
        Self::new(TAB_LABELS[page.tab()], Action::Open(page))
    }
    fn new(label: impl Into<String>, action: Action) -> Self {
        Self {
            label: label.into(),
            action,
            fields: Vec::new(),
            confirm: false,
        }
    }
    fn fields(mut self, fields: impl Into<Vec<Field>>) -> Self {
        self.fields = fields.into();
        self
    }
    fn confirm(mut self) -> Self {
        self.confirm = true;
        self
    }
}

#[derive(Clone)]
pub struct View {
    pub prompt: Option<Item>,
    pub page: Page,
    pub header: String,
    pub details: Vec<String>,
    pub items: Vec<Item>,
    pub watch_url: Option<String>,
}

pub struct App {
    starter: Option<std::path::PathBuf>,
    settings: Settings,
    api: PlayerClient,
    signed_in: bool,
    practice_opponent: ControllerType,
    pending: Option<Item>,
    after_selection: Option<Item>,
    imported_event: Option<Zeroizing<String>>,
    prompt: Option<Item>,
    pub journal: Journal,
    pub validation: crate::validation::Report,
    page: Page,
    host: Option<Host>,
    active: Option<ActiveBot>,
    local: Option<crate::local::LocalMatch>,
    event_grants: HashMap<String, Zeroizing<String>>,
    event_credentials: HashMap<String, Zeroizing<String>>,
    event_page: (bool, usize),
    events: HashMap<String, tournament::Snapshot>,
    watch_url: Option<WatchLink>,
    names: HashMap<String, String>,
}

struct WatchLink {
    arena_id: String,
    url: String,
}

struct Host {
    readout: Option<MatchReadout>,
    session: Session,
    id: String,
    practice: bool,
    phase: Option<MatchPhase>,
    ready: String,
    clock: String,
}

struct ActiveBot {
    process: Option<Process>,
    checked_disconnect: bool,
    manifest: std::path::PathBuf,
    connection: Connection,
    target: Target,
    structured: bool,
    focus_watch: bool,
    // Only undo resources created by this launch before the runner is ready.
    launch_deadline: Option<Instant>,
}

enum Target {
    QuickMatch(String),
    Match { id: String, claim: String },
    Practice(String),
    Tournament(String),
}

impl Target {
    fn match_id(&self) -> Option<&str> {
        match self {
            Self::Match { id, .. } | Self::QuickMatch(id) => Some(id),
            Self::Practice(_) | Self::Tournament(_) => None,
        }
    }
}

impl App {
    pub fn new(journal: Journal, starter: Option<std::path::PathBuf>) -> Result<Self> {
        Self::with_settings(journal, starter, Settings::load()?)
    }

    fn with_settings(
        journal: Journal,
        starter: Option<std::path::PathBuf>,
        settings: Settings,
    ) -> Result<Self> {
        Ok(Self {
            starter,
            api: PlayerClient::new(&settings.current().server)?,
            settings,
            journal,
            validation: Default::default(),
            signed_in: false,
            practice_opponent: ControllerType::Cpu,
            pending: None,
            after_selection: None,
            imported_event: None,
            prompt: None,
            page: Page::Main,
            host: None,
            active: None,
            local: None,
            event_grants: HashMap::new(),
            event_credentials: HashMap::new(),
            event_page: (false, 0),
            events: HashMap::new(),
            watch_url: None,
            names: HashMap::new(),
        })
    }

    pub async fn open_local(&mut self, options: crate::local::Options) -> Result<()> {
        if self.local.is_none() {
            let game = crate::local::LocalMatch::new(&options, &self.api.origin()).await?;
            if options.attach.is_none() {
                crate::tui::open_url(&game.lobby_url)?;
            }
            self.local = Some(game);
        }
        self.page = Page::Local;
        Ok(())
    }

    pub fn poll_local(&mut self) -> Result<bool> {
        let Some(game) = &mut self.local else {
            return Ok(false);
        };
        if game.ended() {
            self.local = None;
            self.journal.log("Local browser connection closed".into());
            return Ok(self.page == Page::Local);
        }
        Ok(game.poll(&self.journal)? && self.page == Page::Local)
    }

    pub async fn restore_login(&mut self) -> Result<String> {
        if self.page == Page::Local {
            return Ok(String::new());
        }
        let mut warning = "";
        if !self.settings.current().email.is_empty() {
            match self.key("account").and_then(|entry| entry.get_password()) {
                Ok(value) => {
                    let value = Zeroizing::new(value);
                    self.api.import_session(Some(&value))?;
                }
                Err(keyring::Error::NoEntry) => {}
                Err(_) => warning = "OS credential store unavailable. Sign in each time.",
            }
        }
        if self.settings.current().email.is_empty()
            && self.api.origin() == "https://programtheflag.dev"
        {
            return Ok(warning.into());
        }
        self.signed_in = self.api.account().await?["signedIn"] == true;
        if !self.signed_in {
            self.api.import_session(None)?;
        }
        Ok(warning.into())
    }

    fn key(&self, kind: &str) -> keyring::Result<keyring::Entry> {
        profile::entry(&self.api.origin(), &self.settings.current().email, kind)
    }

    fn ensure_switchable(&self) -> Result<()> {
        if self
            .active
            .as_ref()
            .is_some_and(|bot| bot.process.is_some())
            || self.host.is_some()
        {
            return Err(err("Stop the bot and detach from the host console first"));
        }
        Ok(())
    }

    async fn switch(&mut self, name: String) -> Result<String> {
        self.ensure_switchable()?;
        let api = PlayerClient::new(&self.settings.profiles[&name].server)?;
        let previous = std::mem::replace(&mut self.settings.active, name);
        if let Err(error) = self.settings.save() {
            self.settings.active = previous;
            return Err(error);
        }
        self.api = api;
        self.active = None;
        self.signed_in = false;
        self.events.clear();
        self.event_grants.clear();
        self.event_credentials.clear();
        self.names.clear();
        self.watch_url = None;
        self.restore_login().await
    }

    fn login_item(&self) -> Item {
        self.auth_item(false)
    }

    fn auth_item(&self, signup: bool) -> Item {
        Item::auth(signup, &self.settings.current().email)
    }

    pub fn cancel_form(&mut self) {
        self.imported_event = None;
        self.pending = None;
        self.after_selection = None;
    }

    pub fn account_expired(
        &mut self,
        error: &(dyn std::error::Error + Send + Sync + 'static),
    ) -> bool {
        if !matches!(error.downcast_ref::<PlayerError>(), Some(PlayerError::Api {status: 401, code, ..}) if code == "authentication_required")
        {
            return false;
        }
        self.signed_in = false;
        self.events.clear();
        let _ = self.api.import_session(None);
        if self.page.needs_login() {
            self.pending = Some(Item::open(self.page.clone()));
            self.page = Page::Main;
        }
        self.prompt = Some(self.login_item());
        true
    }

    pub async fn select(
        &mut self,
        item: Item,
        cancel: &mut watch::Receiver<bool>,
    ) -> Result<String> {
        if !self.signed_in && item.action.needs_login() {
            self.pending = Some(item);
            self.prompt = Some(self.login_item());
        } else if matches!(
            item.action,
            Action::LaunchPractice(_)
                | Action::LocalExercise(_)
                | Action::QuickPlay(_)
                | Action::Follow(..)
                | Action::Join(_)
                | Action::ConnectClaim { .. }
        ) && self.manifest().is_err()
        {
            self.page = Page::Bots;
            self.after_selection = Some(item);
            return Ok("Select your bot to continue".into());
        } else if let Action::QuickPlay(opponent) = item.action {
            self.prompt = Some(
                Item::new(
                    format!(
                        "Public match · {} · Team {}",
                        item.label,
                        self.settings
                            .current()
                            .team
                            .as_deref()
                            .unwrap_or("assigned automatically")
                    ),
                    Action::QuickPlay(opponent),
                )
                .confirm(),
            );
        } else if item.confirm || !item.fields.is_empty() {
            self.prompt = Some(item);
        } else {
            return self.perform(item.action, &[], cancel).await;
        }
        Ok(String::new())
    }

    pub async fn submit(
        &mut self,
        mut item: Item,
        answers: &[Zeroizing<String>],
        cancel: &mut watch::Receiver<bool>,
    ) -> Result<String> {
        let result = self.perform(item.action.clone(), answers, cancel).await;
        if let Err(error) = &result
            && let Some(error) = error.downcast_ref::<PlayerError>()
            && let Some(name) = answers.first()
            && let Some(notice) = item.retry_team_name(error, name)
        {
            self.prompt = Some(item);
            return Ok(notice.into());
        }
        if let Action::Login(signup) = item.action {
            if result.is_err() && !self.signed_in {
                self.prompt = Some(self.auth_item(signup));
            } else if result.is_ok()
                && let Some(item) = self.pending.take()
            {
                self.select(item, cancel).await?;
            }
        }
        if matches!(item.action, Action::SelectBot)
            && result.is_ok()
            && let Some(item) = self.after_selection.take()
        {
            return self.select(item, cancel).await;
        }
        result
    }

    fn manifest(&self) -> Result<&Path> {
        self.starter
            .as_deref()
            .or(self.settings.current().bot.as_deref())
            .ok_or_else(|| err("Select a starter controller or bot.toml on the Bots tab"))
    }

    fn ensure_bot_stopped(&self) -> Result<()> {
        if self
            .active
            .as_ref()
            .is_some_and(|bot| bot.process.is_some())
        {
            return Err(err("Stop the current bot before launching another one"));
        }
        Ok(())
    }

    async fn prepared(
        &self,
        cancel: &mut watch::Receiver<bool>,
    ) -> Result<(Bot, std::path::PathBuf)> {
        self.ensure_bot_stopped()?;
        let path = self.manifest()?.to_owned();
        let bot = Bot::load(&path)?;
        bot.prepare(&self.journal, cancel).await?;
        if *cancel.borrow() {
            return Err(err("Launch cancelled"));
        }
        Ok((bot, path))
    }

    fn connection(
        &self,
        arena: &Value,
        grant: &Value,
        role: &'static str,
        name: String,
    ) -> Result<Connection> {
        let url = self
            .api
            .websocket_url(string(arena, "controllerWebsocketPath")?)?;
        let (credential, team) = if role == "practice" {
            (
                grant["credential"]
                    .as_str()
                    .or(grant["controllerCredential"].as_str())
                    .ok_or_else(|| err("Missing practice credential"))?,
                "player",
            )
        } else {
            (string(grant, "credential")?, string(grant, "teamId")?)
        };
        Ok(Connection {
            url,
            credential: Zeroizing::new(credential.into()),
            team_id: team.into(),
            role,
            team_name: name,
        })
    }

    fn launch(
        &mut self,
        bot: Bot,
        manifest: std::path::PathBuf,
        connection: Connection,
        target: Target,
        rollback: bool,
    ) -> Result<()> {
        let process = bot.start(&connection, &self.journal)?;
        let timeout = if bot.runner_status { 15 } else { 3 };
        self.active = Some(ActiveBot {
            process: Some(process),
            checked_disconnect: false,
            manifest,
            connection,
            target,
            structured: bot.runner_status,
            focus_watch: true,
            launch_deadline: rollback.then(|| Instant::now() + Duration::from_secs(timeout)),
        });
        self.watch_url = None;
        Ok(())
    }

    async fn stop(&mut self) {
        if let Some(process) = self
            .active
            .as_mut()
            .and_then(|active| active.process.take())
        {
            process.stop().await;
        }
    }

    async fn undo_launch(&mut self) -> Result<()> {
        let Some(active) = self.active.take() else {
            return Ok(());
        };
        let result = match &active.target {
            Target::Match { id, claim } => self.api.leave_team(id, claim).await,
            Target::Practice(id) => self.api.end_practice(id).await,
            Target::QuickMatch(_) | Target::Tournament(_) => return Ok(()),
        };
        if let Err(error) = result {
            self.active = Some(active);
            return Err(error.into());
        }
        self.watch_url = None;
        Ok(())
    }

    async fn attach(&mut self, arena: &Value, id: String, practice: bool) -> Result<()> {
        let session = self.api.host(arena)?.connect().await?;
        let readout = self.active.as_ref().and_then(|bot| {
            matches!(&bot.target, Target::QuickMatch(current) if current == &id)
                .then(|| MatchReadout::new(&bot.connection))
        });
        self.host = Some(Host {
            readout,
            session,
            id,
            practice,
            phase: None,
            ready: String::new(),
            clock: String::new(),
        });
        Ok(())
    }

    pub fn active_match_id(&self) -> Option<&str> {
        self.active.as_ref().and_then(|bot| bot.target.match_id())
    }

    async fn clear_match(&mut self, id: &str) {
        if self.host.as_ref().is_some_and(|host| host.id == id) {
            self.host = None;
        }
        if self.active_match_id() == Some(id) {
            self.stop().await;
            self.active = None;
        }
        if self
            .watch_url
            .as_ref()
            .is_some_and(|link| link.arena_id == id)
        {
            self.watch_url = None;
        }
        if matches!(&self.page, Page::RunningMatch(current) | Page::Lobby(current) if current == id)
        {
            self.page = Page::Matches;
        }
        self.names.remove(id);
    }

    pub async fn finish_match(&mut self, id: &str, summary: &str) {
        self.clear_match(id).await;
        self.journal.log(summary.to_owned());
    }

    pub async fn poll_host(&mut self) -> Option<(String, String)> {
        let Some(host) = &mut self.host else {
            // This branch is used in select! while no host connection exists.
            return std::future::pending().await;
        };
        match host.session.next_event().await {
            Ok(Some(event)) => match event.message {
                ServerMessage::MatchResult(result) => {
                    // Finish outside select! so another event cannot cancel process cleanup.
                    return Some((host.id.clone(), crate::hosted::result_summary(&result)));
                }
                message => host.receive(event.tick, message),
            },
            result => {
                if let Err(error) = result {
                    self.journal.log(format!("Host connection lost: {error}"));
                }
                self.host = None;
            }
        }
        None
    }

    pub async fn tick(&mut self) -> Result<Option<String>> {
        let Some(bot) = &mut self.active else {
            return Ok(None);
        };
        let exited = bot
            .process
            .as_mut()
            .map(Process::exited)
            .transpose()?
            .flatten();
        if exited.is_some()
            && let Some(mut process) = bot.process.take()
        {
            // Drain the runner's last status line before deciding why it exited.
            process.wait().await?;
        }
        let runner = self.journal.status();
        if bot.process.is_none()
            && runner.as_deref() == Some("complete")
            && let Some(id) = bot.target.match_id()
        {
            if self.host.as_ref().is_some_and(|host| host.id == id) {
                // The host socket still owes us the authoritative score.
                return Ok(None);
            }
            let id = id.to_owned();
            self.clear_match(&id).await;
            return Ok(Some("Match complete".into()));
        }
        if exited.is_none() && bot.process.is_none() {
            return Ok(None);
        }
        if let Target::Practice(id) = &bot.target {
            let disconnected = runner.as_deref() == Some("disconnected");
            if ((disconnected && !bot.checked_disconnect) || exited.is_some())
                && crate::hosted::practice_gone(&self.api, id).await
            {
                self.stop().await;
                self.active = None;
                self.watch_url = None;
                return Ok(Some("Practice ended".into()));
            }
            bot.checked_disconnect = disconnected;
        }
        if let Some(deadline) = bot.launch_deadline {
            if runner.as_deref() == Some("ready")
                || (!bot.structured && deadline <= Instant::now() && exited.is_none())
            {
                bot.launch_deadline = None;
            } else if deadline <= Instant::now() && exited.is_none() {
                self.stop().await;
                self.undo_launch().await?;
                return Ok(Some(
                    "Bot did not become ready. Launch was cancelled. See Logs.".into(),
                ));
            }
        }
        if let Some(status) = exited {
            if bot.launch_deadline.take().is_some()
                && self.journal.status().as_deref() != Some("ready")
            {
                self.undo_launch().await?;
            }
            return Ok(Some(format!("Bot exited ({status}). See Logs.")));
        }
        Ok(None)
    }

    pub fn take_ready_practice(&mut self) -> Option<String> {
        let active = self.active.as_mut()?;
        let Target::Practice(id) = &active.target else {
            return None;
        };
        if active.focus_watch
            && active.process.is_some()
            && active.launch_deadline.is_none()
            && (!active.structured
                || matches!(
                    self.journal.status().as_deref(),
                    Some("ready" | "connected")
                ))
        {
            active.focus_watch = false;
            return Some(id.clone());
        }
        None
    }

    pub fn live_summary(&self) -> String {
        let host = self.host.as_ref().map(|host| {
            format!(
                "Host {}  {}  {} {}",
                host.id,
                host.phase
                    .map(|phase| format!("{phase:?}"))
                    .unwrap_or_else(|| "connecting".into()),
                host.clock,
                host.ready,
            )
        });
        let bot = self
            .active
            .as_ref()
            .filter(|bot| bot.process.is_some())
            .map(|_| "Bot running");
        [host.as_deref(), bot]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("  |  ")
    }

    pub async fn quit_summary(&self) -> String {
        if self.page == Page::Local && !self.signed_in {
            return String::new();
        }
        let arenas = self.api.owned_arenas().await.ok();
        let mut names: Vec<String> = arenas
            .as_ref()
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|arena| arena["tournament"] != true)
            .map(|arena| format!("{} {}", value(arena, "kind"), value(arena, "arenaId")))
            .collect();
        if let Ok(event) = self.api.owned_tournament().await
            && let Some(id) = event["id"].as_str()
        {
            names.push(format!("tournament {id}"));
        }
        match (names.is_empty(), arenas.is_some()) {
            (false, _) => format!("Still hosted on server: {}", names.join(", ")),
            (true, false) => "Could not check the server for remaining arenas.".into(),
            _ => String::new(),
        }
    }

    pub async fn perform(
        &mut self,
        action: Action,
        input: &[Zeroizing<String>],
        cancel: &mut watch::Receiver<bool>,
    ) -> Result<String> {
        let get = |index: usize| input.get(index).map(|v| v.as_str()).unwrap_or("");
        let practice_name = || self.settings.current().team.clone().unwrap_or_default();
        match action {
            Action::Open(page) => {
                self.after_selection = None;
                self.page = page;
            }
            Action::LocalExercise(item) => {
                if self.local.is_some() {
                    return Err(err("Detach the current Local Practice session first"));
                }
                let path = self.manifest()?.to_path_buf();
                self.open_local(crate::local::Options {
                    advanced: self.practice_opponent == ControllerType::CpuAdvanced
                        && item.opponent == "cpu",
                    xtreme: self.practice_opponent == ControllerType::CpuXtreme
                        && item.opponent == "cpu",
                    preset: Some(item.id.clone()),
                    ..Default::default()
                })
                .await?;
                let game = self.local.as_mut().unwrap();
                game.launch_player(&path, cancel, &self.journal).await?;
            }
            Action::Local => self.open_local(Default::default()).await?,
            Action::LocalLaunch(team) => {
                let local = self
                    .local
                    .as_mut()
                    .ok_or_else(|| err("Open Local Practice first"))?;
                let path = if get(0).is_empty() {
                    local
                        .projects
                        .get(&team)
                        .cloned()
                        .ok_or_else(|| err("Choose a bot project"))?
                } else {
                    std::path::PathBuf::from(get(0))
                };
                local.launch(&team, &path, cancel, &self.journal).await?;
                return Ok(format!("Launched bot for {team}"));
            }
            Action::LocalStop(team) => {
                if let Some(local) = &mut self.local {
                    local.stop(&team).await?;
                }
            }
            Action::LocalWatch => {
                let url = self
                    .local
                    .as_ref()
                    .and_then(|l| l.watch_url())
                    .ok_or_else(|| err("Waiting for browser lobby"))?;
                crate::tui::open_url(&url)?;
            }
            Action::LocalEnd => {
                self.local = None;
                self.page = Page::Main;
            }
            Action::FindLobby => {
                let games = self.api.list_games().await?;
                self.page = Page::Lobby(resolve_lobby(&games, &self.api.origin(), get(0))?);
            }
            Action::AddProfile => {
                self.ensure_switchable()?;
                let label = get(0).trim();
                if label.is_empty() || self.settings.profiles.contains_key(label) {
                    return Err(err("Give the new profile a unique name"));
                }
                let server = PlayerClient::new(get(1).trim())?.origin();
                self.settings
                    .profiles
                    .insert(label.into(), Profile::new(server));
                return self.switch(label.into()).await;
            }
            Action::Switch(label) => return self.switch(label).await,
            Action::Login(signup) => {
                let email = get(0).trim().to_lowercase();
                if email.is_empty() {
                    return Err(err("Enter your email address"));
                }
                let same_account = !signup && email == self.settings.current().email;
                if !same_account {
                    self.ensure_switchable()?;
                }
                if signup {
                    self.api.signup(&email, get(1), get(2)).await?;
                } else {
                    self.api.login(&email, get(1)).await?;
                }
                self.signed_in = true;
                if !same_account {
                    self.active = None;
                    self.events.clear();
                    self.event_grants.clear();
                    self.event_credentials.clear();
                    self.names.clear();
                    self.watch_url = None;
                }
                self.settings.current_mut().email = email;
                self.settings.save()?;
                if let Some(token) = self.api.export_session() {
                    let token = Zeroizing::new(token);
                    if self
                        .key("account")
                        .and_then(|entry| entry.set_password(&token))
                        .is_err()
                    {
                        return Ok(
                            "Signed in. OS credential store unavailable. Sign in each time.".into(),
                        );
                    }
                }
                return Ok("Signed in".into());
            }
            Action::Logout => {
                self.ensure_switchable()?;
                self.page = Page::Main;
                let result = self.api.logout().await;
                self.api.import_session(None)?;
                self.signed_in = false;
                self.active = None;
                self.events.clear();
                self.event_grants.clear();
                self.event_credentials.clear();
                self.watch_url = None;
                result?;
                if let Err(error) = self
                    .key("account")
                    .and_then(|entry| entry.delete_credential())
                    && !matches!(error, keyring::Error::NoEntry)
                {
                    return Ok("Signed out. Could not remove the expired session from the OS credential store.".into());
                }
            }
            Action::Team => {
                self.settings.current_mut().set_team_name(get(0));
                self.settings.save()?;
                return Ok(match &self.settings.current().team {
                    Some(name) => format!("Default team name saved · {name}"),
                    None => "Default team name cleared. Matches will assign a name.".into(),
                });
            }
            Action::SelectBot => {
                let path = Path::new(get(0)).canonicalize()?;
                let bot = Bot::load(&path)?;
                self.starter = None;
                self.settings.current_mut().bot = Some(path);
                self.settings.save()?;
                return Ok(format!("Selected {}", bot.name));
            }
            Action::CheckBot => {
                let bot = Bot::load(self.manifest()?)?;
                bot.prepare(&self.journal, cancel).await?;
                return Ok(format!(
                    "Build check passed for {}. Choose Test my bot to check gameplay.",
                    bot.name
                ));
            }
            Action::Practice => {
                self.page = Page::PracticeSetup(PracticeField::Scripted);
            }
            Action::LaunchPractice(field) => {
                let (bot, manifest) = self.prepared(cancel).await?;
                let grant = field
                    .preset()
                    .and_then(|(id, _, _)| self.event_grants.get(id));
                let mut setup = field.setup();
                if self.practice_opponent != ControllerType::Cpu && field.competitive() {
                    setup["opponent"] = json!(self.practice_opponent);
                }
                let arena = self
                    .api
                    .create_practice_with_grant(&setup, grant.map(|v| v.as_str()))
                    .await?;
                let id = string(&arena, "arenaId")?.to_owned();
                let result = self
                    .connection(&arena, &arena, "practice", practice_name())
                    .and_then(|connection| {
                        self.launch(
                            bot,
                            manifest,
                            connection,
                            Target::Practice(id.clone()),
                            true,
                        )
                    });
                if let Err(error) = result {
                    return Err(after_cleanup(error, self.api.end_practice(&id).await));
                }
                self.watch_url = self.practice_watch(&arena);
                self.page = Page::Practice;
            }
            Action::RecoverPractice(ref arena) => {
                let team_name = practice_name();
                let (bot, manifest) = self.prepared(cancel).await?;
                let id = string(arena, "arenaId")?.to_owned();
                let grant = self.api.rotate_practice_credential(&id).await?;
                let connection = self.connection(arena, &grant, "practice", team_name)?;
                self.launch(bot, manifest, connection, Target::Practice(id), false)?;
                self.page = Page::Practice;
                self.watch_url = self.practice_watch(arena);
            }
            Action::Stop => {
                self.stop().await;
                if let Some(bot) = self.active.as_mut() {
                    bot.launch_deadline = None;
                }
            }
            Action::Restart => {
                if self.followed_event().is_some() {
                    self.page = Page::Test(TestTarget::Restart, TestView::Offer);
                } else {
                    return self
                        .validate_or_launch(TestTarget::Restart, false, cancel)
                        .await;
                }
            }
            Action::Leave => {
                let Some(Target::Match { id, claim }) = self.active.as_ref().map(|bot| &bot.target)
                else {
                    return Err(err("No local reservation. Choose Connect bot in Matches."));
                };
                let (id, claim) = (id.clone(), claim.clone());
                self.stop().await;
                self.api.leave_team(&id, &claim).await?;
                self.active = None;
            }
            Action::EndPractice(id) => {
                self.api.end_practice(&id).await?;
                if self.host.as_ref().is_some_and(|host| host.id == id) {
                    self.host = None;
                }
                if self.active.as_ref().is_some_and(
                    |bot| matches!(&bot.target, Target::Practice(arena) if arena == &id),
                ) {
                    self.stop().await;
                    self.active = None;
                }
                self.watch_url = None;
            }
            Action::Join(id) => {
                let (bot, manifest) = self.prepared(cancel).await?;
                let team_name = get(0).trim();
                let password = (!get(1).is_empty()).then(|| get(1));
                let grant = self
                    .api
                    .join_match(&id, (!team_name.is_empty()).then_some(team_name), password)
                    .await?;
                let claim = string(&grant, "claimId")?.to_owned();
                let result = self
                    .connection(&grant, &grant, "controller", string(&grant, "name")?.into())
                    .and_then(|connection| {
                        self.launch(
                            bot,
                            manifest,
                            connection,
                            Target::Match {
                                id: id.clone(),
                                claim: claim.clone(),
                            },
                            true,
                        )
                    });
                if let Err(error) = result {
                    return Err(after_cleanup(error, self.api.leave_team(&id, &claim).await));
                }
                self.watch_url = self.api.watch_link(&id).await.ok().map(|url| WatchLink {
                    arena_id: id,
                    url: url.into(),
                });
            }
            Action::ConnectClaim { id, claim, replace } => {
                let (bot, manifest) = self.prepared(cancel).await?;
                let grant = if replace {
                    self.api.resume_team(&id, &claim).await?
                } else {
                    self.api.connect_team(&id, &claim).await?
                };
                let claim = string(&grant, "claimId")?.to_owned();
                let team_name = string(&grant, "name")?.into();
                let connection = self.connection(&grant, &grant, "controller", team_name)?;
                self.launch(
                    bot,
                    manifest,
                    connection,
                    Target::Match {
                        id: id.clone(),
                        claim,
                    },
                    false,
                )?;
                self.watch_url = self.api.watch_link(&id).await.ok().map(|url| WatchLink {
                    arena_id: id,
                    url: url.into(),
                });
                if !replace {
                    self.page = Page::Logs;
                }
            }
            Action::QuickPlay(controller) => self.quick_play(controller, cancel).await?,
            Action::ToggleOpponent => {
                self.practice_opponent = next_opponent(self.practice_opponent)
            }
            Action::CreateMatch => {
                let minutes = if get(4).is_empty() {
                    5
                } else {
                    get(4).parse::<u16>()?
                };
                let max = program_the_flag_sdk::protocol::MAX_REGULATION_MINUTES;
                if minutes > max {
                    return Err(err(format!("Duration must be 0–{max} minutes")));
                }
                let access = access(get(1), get(2))?;
                let config = if get(5).is_empty() {
                    let mut config = self.api.match_defaults().await?;
                    let team_type = match get(3).trim() {
                        "" | "cpu" => "cpu",
                        "external" => "external",
                        "cpu_advanced" => "cpu_advanced",
                        "cpu_xtreme" => "cpu_xtreme",
                        _ => {
                            return Err(err(
                                "Opponent must be cpu, cpu_advanced, cpu_xtreme or external",
                            ));
                        }
                    };
                    config["teams"][0]["controllerType"] = json!(ControllerType::External);
                    config["teams"][1]["controllerType"] = json!(team_type);
                    if !get(6).is_empty() {
                        let count: u16 = get(6).parse()?;
                        config["roster"][0]["count"] = json!(count);
                    }
                    config
                } else {
                    read_json(get(5))?
                };
                let arena = self
                    .api
                    .create_match(
                        &json!({"access":access,"config":config,"timeLimitMinutes":minutes}),
                    )
                    .await?;
                let id = string(&arena, "matchId")?.to_owned();
                self.names.insert(id.clone(), get(0).trim().into());
                self.attach(&arena, id.clone(), false)
                    .await
                    .map_err(|error| {
                        err(format!(
                            "Match {id} created. Open its host console from Matches. {error}"
                        ))
                    })?;
            }
            Action::Attach(arena) => {
                self.attach(
                    &arena,
                    string(&arena, "arenaId")?.into(),
                    arena["kind"] == "practice",
                )
                .await?
            }
            Action::Host(command) => return self.host_command(command, get(0)).await,
            Action::Detach => {
                self.host = None;
            }
            Action::EndMatch(id) => {
                self.api.end_match(&id).await?;
                self.clear_match(&id).await;
            }
            Action::WatchInBrowser(id) => {
                let url = self.api.watch_link(&id).await?;
                self.watch_url = Some(WatchLink {
                    arena_id: id,
                    url: url.to_string(),
                });
                crate::tui::open_url(url.as_str())?;
            }
            Action::Watch(id) => {
                self.watch_url = Some(WatchLink {
                    url: self.api.watch_link(&id).await?.into(),
                    arena_id: id,
                });
            }
            Action::WatchPractice(arena) => {
                self.watch_url = self.practice_watch(&arena);
                if let Some(link) = &self.watch_url {
                    crate::tui::open_url(&link.url)?;
                }
            }
            Action::Tournament(id) => {
                self.page = Page::Tournament(id);
            }
            Action::ListEvents(archived, offset) => {
                self.event_page = (archived, offset);
                self.page = Page::Tournaments;
            }
            Action::Unlock(id) => {
                let grant = self.api.unlock_tournament(&id, get(0)).await?;
                self.event_grants
                    .insert(id, Zeroizing::new(string(&grant, "grant")?.into()));
            }
            Action::Register(id) => {
                self.api
                    .enter_event_with_grant(
                        &id,
                        get(0).trim(),
                        self.event_grants.get(&id).map(|grant| grant.as_str()),
                    )
                    .await?;
            }
            Action::Follow(id, replace) => {
                self.ensure_bot_stopped()?;
                self.page = Page::Test(TestTarget::Follow(id, replace), TestView::Offer);
            }
            Action::TestBot(target) => return self.validate_or_launch(target, true, cancel).await,
            Action::SkipTest(target) => {
                return self.validate_or_launch(target, false, cancel).await;
            }
            Action::EventWatch(id, stage, index, match_id) => {
                self.watch_url = None;
                let url = self.fixture_watch_url(&id, stage, index, &match_id).await?;
                crate::tui::open_url(url.as_str())?;
                return Ok("Opened live fixture in browser".into());
            }
            Action::EventReplay(id, stage, index) => {
                let detail = self
                    .api
                    .tournament(&id, self.event_grants.get(&id).map(|g| g.as_str()))
                    .await?;
                if detail["tournament"]["rounds"][stage][index]["hasReplay"] != true {
                    return Err(err(
                        "This replay is unavailable. Refresh to see the latest fixtures.",
                    ));
                }
                crate::tui::open_url(&tournament::replay_url(
                    &self.api.origin(),
                    &id,
                    stage,
                    index,
                )?)?;
                return Ok("Opened fixture replay".into());
            }
            Action::LoadEvent => {
                self.imported_event = None;
                let raw = Zeroizing::new(fs::read_to_string(get(0))?);
                let payload: Value = serde_json::from_str(&raw)?;
                let summary = event_summary(&payload)?;
                self.imported_event = Some(raw);
                self.prompt = Some(Item::new(summary, Action::ConfirmEvent).confirm());
            }
            Action::CreateEvent | Action::ConfirmEvent => {
                let payload = if matches!(action, Action::CreateEvent) {
                    let stages: Vec<Value> = get(2)
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(|name| json!({"name":name}))
                        .collect();
                    let manual = match get(3).trim() {
                        "manual" => true,
                        "auto" | "" => false,
                        _ => return Err(err("Advancement must be auto or manual")),
                    };
                    let mut event =
                        json!({"title":get(0).trim(),"stages":stages,"manualAdvancement":manual});
                    match get(5).trim() {
                        "full" | "" => {
                            event["format"] = json!("fullPlacement");
                            event["standaloneGrandFinal"] = match get(6).trim() {
                                "standalone" | "" => json!(true),
                                "parallel" => json!(false),
                                _ => return Err(err("Final must be standalone or parallel")),
                            };
                            if !get(7).is_empty() {
                                event["placementPreset"] = read_json(get(7))?;
                            }
                        }
                        "single" => event["format"] = json!("singleElimination"),
                        _ => return Err(err("Format must be full or single")),
                    }
                    json!({"access":access(get(1), get(4))?, "event":event})
                } else {
                    let request = self
                        .imported_event
                        .take()
                        .ok_or("Load the tournament request again")?;
                    serde_json::from_str(&request)?
                };
                let event = self.api.create_tournament(&payload).await?;
                self.page = Page::Tournament(string(&event, "id")?.into());
            }
            Action::ManageEvent(id, command) => {
                let detail = self
                    .api
                    .tournament(&id, self.event_grants.get(&id).map(|g| g.as_str()))
                    .await?;
                let mut available = Vec::new();
                tournament::organizer_items(&id, &detail, &mut available);
                if !available.iter().any(|item| matches!(&item.action, Action::ManageEvent(_, current) if current == &command)) {
                    return Err(err("Tournament changed. Review the current organizer actions."));
                }
                match command {
                    EventCommand::Lock => {
                        self.api.lock_registration(&id).await?;
                    }
                    EventCommand::Prepare(stage, fixture) => {
                        self.api.prepare_wave(&id, stage, fixture).await?;
                    }
                    EventCommand::Start(stage, fixture) => {
                        self.api.start_wave(&id, stage, fixture).await?;
                    }
                    EventCommand::Retry(stage, fixture, _) => {
                        self.api.retry_event_fixture(&id, stage, fixture).await?;
                    }
                    EventCommand::Advance(stage) => {
                        self.api.advance_stage(&id, stage).await?;
                    }
                    EventCommand::End => {
                        self.api.delete_tournament(&id).await?;
                        self.page = Page::Tournaments;
                    }
                }
            }
            Action::Quit => self.stop().await,
        }
        Ok("Done".into())
    }

    async fn validate_or_launch(
        &mut self,
        target: TestTarget,
        test: bool,
        cancel: &mut watch::Receiver<bool>,
    ) -> Result<String> {
        // Restart the original session's project even if the player selected a different bot since.
        let manifest = match &target {
            TestTarget::Restart => self
                .active
                .as_ref()
                .ok_or_else(|| err("There is no bot session to restart"))?
                .manifest
                .clone(),
            _ => {
                self.ensure_bot_stopped()?;
                self.manifest()?.to_owned()
            }
        };
        let bot = if test {
            self.page = Page::Test(target.clone(), TestView::Results);
            let bot = self.validation.run(&manifest, cancel).await?;
            if target == TestTarget::Standalone {
                return Ok("Bot validation passed".into());
            }
            bot
        } else {
            let bot = Bot::load(&manifest)?;
            bot.prepare(&self.journal, cancel).await?;
            bot
        };
        if *cancel.borrow() {
            return Err(err("Launch cancelled"));
        }
        if matches!(self.page, Page::Test(..)) {
            self.page = target.back();
        }
        match target {
            TestTarget::Standalone => return Err(err("Choose a tournament before following it.")),
            TestTarget::Restart => {
                self.stop().await;
                let active = self.active.as_mut().expect("bot session");
                active.process = Some(bot.start(&active.connection, &self.journal)?);
                active.focus_watch = true;
                active.launch_deadline = None;
            }
            TestTarget::Follow(id, replace) => {
                let state = self.api.participation(&id).await?;
                if !matches!(state["status"].as_str(), Some("waiting" | "playable")) {
                    return Err(err(
                        "Your tournament run has finished. Open the fixture results.",
                    ));
                }
                let kind = format!("event:{id}");
                let saved = if replace {
                    None
                } else {
                    self.event_credentials.get(&id).cloned().or_else(|| {
                        self.key(&kind)
                            .and_then(|entry| entry.get_password())
                            .ok()
                            .map(Zeroizing::new)
                    })
                };
                let grant = if let Some(saved) = saved {
                    serde_json::from_str(&saved)?
                } else {
                    match self.api.tournament_credential(&id, replace).await {
                        Err(PlayerError::Api { code, .. })
                            if code == "credential_already_issued" =>
                        {
                            return Err(err(
                                "A key already exists. Choose Replace lost credential to revoke it and issue a new one.",
                            ));
                        }
                        result => result?,
                    }
                };
                let team_name = self
                    .api
                    .tournament(&id, self.event_grants.get(&id).map(|g| g.as_str()))
                    .await
                    .ok()
                    .and_then(|event| event["myTeam"]["name"].as_str().map(str::to_owned))
                    .unwrap_or_default();
                let connection = self.connection(&grant, &grant, "tournament", team_name)?;
                let secret = Zeroizing::new(serde_json::to_string(&grant)?);
                self.event_credentials.insert(id.clone(), secret.clone());
                let persisted = self
                    .key(&kind)
                    .and_then(|entry| entry.set_password(&secret))
                    .is_ok();
                self.launch(bot, manifest, connection, Target::Tournament(id), false)?;
                if !persisted {
                    return Ok(
                        "Bot launched. Tournament key is only available for this session.".into(),
                    );
                }
            }
        }
        Ok(if test {
            "Tests passed. Bot launched."
        } else {
            "Bot launched."
        }
        .into())
    }

    fn practice_watch(&self, arena: &Value) -> Option<WatchLink> {
        let path = arena["watchPath"]
            .as_str()
            .filter(|p| p.starts_with('/') && !p.starts_with("//"))?;
        Some(WatchLink {
            arena_id: arena["arenaId"].as_str()?.into(),
            url: format!("{}{path}", self.api.origin()),
        })
    }

    async fn host_command(&mut self, command: HostCommand, config_path: &str) -> Result<String> {
        let host = self
            .host
            .as_mut()
            .ok_or_else(|| err("Open a host console first"))?;
        let seq = match command {
            HostCommand::Start => host.session.start_match().await?,
            HostCommand::Pause => host.session.pause_match().await?,
            HostCommand::Resume => host.session.resume_match().await?,
            HostCommand::Reset => host.session.reset_match().await?,
            HostCommand::ResetPractice => {
                let stats: PracticeUnitStats = if config_path.is_empty() {
                    PracticeUnitStats::default()
                } else {
                    serde_json::from_value(read_json(config_path)?)?
                };
                host.session.reset_practice(stats).await?
            }
        };
        let summary = tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(event) = host.session.next_event().await? {
                match event.message {
                    ServerMessage::Ack(ack) if ack.acknowledged_sequence == seq => {
                        return Ok(None);
                    }
                    ServerMessage::MatchResult(result) => {
                        return Ok(Some(crate::hosted::result_summary(&result)));
                    }
                    ServerMessage::Error(error)
                        if error.recoverable && error.code == "match_finished" => {}
                    ServerMessage::Error(ref error) if error.related_sequence == Some(seq) => {
                        return Err(err(format!("{}: {}", error.code, error.message)));
                    }
                    message => host.receive(event.tick, message),
                }
            }
            Err(err("Host connection closed before acknowledgement"))
        })
        .await??;
        if let Some(summary) = summary {
            let id = host.id.clone();
            self.finish_match(&id, &summary).await;
            Ok(summary)
        } else {
            Ok("Done".into())
        }
    }
}

fn clock_label(clock: program_the_flag_sdk::protocol::MatchClock) -> String {
    let seconds = clock.seconds_remaining;
    format!(
        "{} {}:{:02}",
        if clock.overtime { "OT" } else { "REG" },
        seconds / 60,
        seconds % 60
    )
}

impl Host {
    fn receive(&mut self, tick: u64, message: ServerMessage) {
        if let Some(readout) = &mut self.readout {
            readout.receive(tick, &message);
        }
        match message {
            ServerMessage::StateSnapshot(state) => {
                self.phase = Some(state.phase);
                self.clock = state.clock.map(clock_label).unwrap_or_default();
            }
            ServerMessage::MatchConfig(config) => {
                self.ready = config
                    .teams
                    .iter()
                    .filter(|team| team.controller_type == ControllerType::External)
                    .map(|team| {
                        let ready = config
                            .team_setup
                            .get(&team.id)
                            .and_then(|setup| setup.ready)
                            .unwrap_or(false);
                        format!("{} {}", team.id, if ready { "ready" } else { "not ready" })
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
            }
            _ => {}
        }
    }
}

fn event_summary(payload: &Value) -> Result<String> {
    let event = &payload["event"];
    let title = string(event, "title")?.trim();
    if title.is_empty()
        || title.chars().any(char::is_control)
        || !event["stages"].as_array().is_some_and(|stages| {
            stages.len() == 4
                && stages
                    .iter()
                    .all(|s| s["name"].as_str().is_some_and(|n| !n.trim().is_empty()))
        })
    {
        return Err(err("Expected a title and four named tournament stages"));
    }
    let settings = &payload["access"];
    let visibility = string(settings, "visibility")?;
    if !matches!(visibility, "public" | "private") {
        return Err(err("Expected public or private visibility"));
    }
    let password = match settings.get("password") {
        None | Some(Value::Null) => "",
        Some(value) => value.as_str().ok_or("Expected a password string")?,
    };
    access(visibility, password)?;
    let mode = match event.get("manualAdvancement") {
        Some(Value::Bool(true)) => "manual",
        None | Some(Value::Bool(false)) => "automatic",
        _ => return Err(err("Expected true or false for manualAdvancement")),
    };
    Ok(format!(
        "Create {visibility} tournament · {mode} advancement · {title}"
    ))
}

fn read_json(path: &str) -> Result<Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

fn string<'a>(object: &'a Value, key: &str) -> Result<&'a str> {
    object[key]
        .as_str()
        .ok_or_else(|| err(format!("Server response is missing {key}")))
}
fn value<'a>(object: &'a Value, key: &str) -> &'a str {
    object[key].as_str().unwrap_or("—")
}
fn entries(value: &Value) -> std::slice::Iter<'_, Value> {
    value
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
}

fn access(visibility: &str, password: &str) -> Result<Value> {
    match visibility.trim() {
        "" | "public" if password.is_empty() => Ok(json!({"visibility":"public"})),
        "private" if (8..=256).contains(&password.len()) && !password.trim().is_empty() => {
            Ok(json!({"visibility":"private","password":password}))
        }
        "public" | "" => Err(err("Use private visibility with a password")),
        "private" => Err(err("Enter a private password between 8 and 256 bytes")),
        _ => Err(err("Visibility must be public or private")),
    }
}

pub(crate) fn resolve_lobby(games: &Value, origin: &str, input: &str) -> Result<String> {
    let input = input.trim();
    let path = if input.contains("://") {
        let path = input
            .strip_prefix(origin)
            .filter(|path| path.starts_with('/'))
            .ok_or_else(|| {
                err("This link belongs to another server. Switch profiles to join there.")
            })?;
        if path.contains('#') || !path.starts_with("/watch/") {
            return Err(err(
                "Use the match link from Games or its lobby ID. Guest links are for spectators.",
            ));
        }
        Some(path)
    } else {
        if !matches!(input.len(), 8 | 32) || !input.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(err(
                "Enter an eight-character lobby ID, full match ID, or match link from Games",
            ));
        }
        None
    };
    let prefix = input.to_ascii_lowercase();
    let mut ids = entries(games)
        .filter(|g| g["gameType"] == "match")
        .filter_map(|g| {
            let id = g["gameId"].as_str()?;
            let matched = match path {
                Some(p) => [g["watchPath"].as_str(), g["joinPath"].as_str()].contains(&Some(p)),
                None => id.starts_with(&prefix),
            };
            matched.then_some(id)
        });
    let id = ids
        .next()
        .ok_or_else(|| err("No matching lobby. Check Games for the current link or ID."))?;
    if ids.next().is_some() {
        return Err(err(
            "That prefix matches multiple lobbies. Paste the full ID or match link.",
        ));
    }
    Ok(id.into())
}

fn after_cleanup(
    error: Box<dyn std::error::Error + Send + Sync>,
    cleanup: std::result::Result<Value, PlayerError>,
) -> Box<dyn std::error::Error + Send + Sync> {
    match cleanup {
        Ok(_) => error,
        Err(cleanup) => err(format!(
            "{error}. Could not release the server resource: {cleanup}"
        )),
    }
}

#[cfg(test)]
mod menu_tests {
    use super::*;

    #[tokio::test]
    async fn offline_test_needs_no_login_and_failure_keeps_tournament_choices() {
        let path = tempfile::tempdir().unwrap().path().join("missing.toml");
        let mut app =
            App::with_settings(Journal::default(), Some(path), Settings::default()).unwrap();
        let (_tx, mut cancel) = watch::channel(false);
        app.page = Page::Bots;
        let item = app.cached_view().await.items.remove(0);
        assert_eq!(item.label, "Test my bot");
        assert!(
            app.select(item, &mut cancel)
                .await
                .unwrap_err()
                .to_string()
                .contains("Project error")
        );
        assert!(app.prompt.is_none());
        assert_eq!(
            app.page,
            Page::Test(TestTarget::Standalone, TestView::Results)
        );
        assert_eq!(app.page.tab(), Page::Bots.tab());

        app.signed_in = true;
        for replace in [false, true] {
            let target = TestTarget::Follow("cup".into(), replace);
            app.perform(Action::Follow("cup".into(), replace), &[], &mut cancel)
                .await
                .unwrap();
            assert_eq!(app.page, Page::Test(target.clone(), TestView::Offer));
            assert_eq!(app.page.tab(), Page::Tournaments.tab());
            let offer = app.cached_view().await;
            assert_eq!(offer.items.len(), 3);
            assert!(offer.items[0].action == Action::TestBot(target.clone()));
            assert!(offer.items[1].action == Action::SkipTest(target.clone()));
            assert!(offer.items[2].action == Action::Open(Page::Tournament("cup".into())));
            assert!(
                app.select(offer.items[0].clone(), &mut cancel)
                    .await
                    .is_err()
            );
            assert_eq!(app.page, Page::Test(target.clone(), TestView::Results));
            let results = app.cached_view().await;
            assert!(results.items[0].action == Action::TestBot(target.clone()));
            assert!(results.items[1].action == Action::SkipTest(target));
            assert!(app.active.is_none());
            assert!(app.event_credentials.is_empty());
            app.select(results.items.last().unwrap().clone(), &mut cancel)
                .await
                .unwrap();
            assert_eq!(app.page, Page::Tournament("cup".into()));
        }
    }

    #[tokio::test]
    async fn cancelled_test_keeps_existing_tournament_session_and_key() {
        let mut app = App::with_settings(Journal::default(), None, Settings::default()).unwrap();
        let (tx, mut cancel) = watch::channel(false);
        let grant = Connection {
            url: "ws://127.0.0.1:1/controller".into(),
            credential: Zeroizing::new("original".into()),
            role: "tournament",
            team_id: "test".into(),
            team_name: "Test".into(),
        };
        app.active = Some(ActiveBot {
            checked_disconnect: false,
            process: None,
            manifest: "unchanged.toml".into(),
            connection: grant,
            target: Target::Tournament("cup".into()),
            structured: false,
            focus_watch: false,
            launch_deadline: None,
        });
        app.perform(Action::Restart, &[], &mut cancel)
            .await
            .unwrap();
        assert_eq!(app.page, Page::Test(TestTarget::Restart, TestView::Offer));
        tx.send(true).unwrap();
        let check = app.cached_view().await.items.remove(0);
        let error = app.select(check, &mut cancel).await.unwrap_err();
        assert_eq!(error.to_string(), "Test cancelled");
        assert_eq!(
            app.active.unwrap().connection.credential.as_str(),
            "original"
        );
        assert!(
            app.validation
                .lines
                .lines()
                .iter()
                .any(|line| line.contains("cancelled"))
        );
    }

    #[tokio::test]
    async fn exercises_follow_general_practice_options() {
        let mut settings = Settings::default();
        settings.current_mut().server = "http://127.0.0.1:1".into();
        let mut app = App::with_settings(Journal::default(), None, settings).unwrap();
        app.signed_in = true;
        app.page = Page::Practice;
        let view = app.cached_view().await;
        assert_eq!(
            view.items
                .iter()
                .take(4)
                .map(|item| item.label.as_str())
                .collect::<Vec<_>>(),
            [
                "Local Practice",
                "Set up Online Practice",
                "Obstacle Course · solo challenge",
                "1v1"
            ]
        );
        for item in view.items.into_iter().skip(2).take(2) {
            let Action::Open(page) = item.action else {
                panic!()
            };
            app.page = page;
            let setup = app.cached_view().await;
            let Action::LocalExercise(exercise) = setup.items[0].action else {
                panic!()
            };
            let Action::LaunchPractice(ref field) = setup.items[1].action else {
                panic!()
            };
            assert_eq!(field.setup(), json!({"presetId":exercise.id}));
            let switch = setup
                .items
                .iter()
                .find(|i| i.action == Action::ToggleOpponent);
            assert_eq!(switch.is_some(), exercise.opponent == "cpu");
            if let Some(item) = switch {
                let (_tx, mut cancel) = watch::channel(false);
                app.select(item.clone(), &mut cancel).await.unwrap();
                assert_eq!(app.practice_opponent, ControllerType::CpuAdvanced);
                assert!(
                    app.cached_view()
                        .await
                        .details
                        .iter()
                        .any(|s| s.contains("vs CPU - Advanced"))
                );
                app.select(item.clone(), &mut cancel).await.unwrap();
                assert_eq!(app.practice_opponent, ControllerType::CpuXtreme);
                assert!(
                    app.cached_view()
                        .await
                        .details
                        .iter()
                        .any(|s| s.contains("vs xtreme-CPU"))
                );
                app.select(item.clone(), &mut cancel).await.unwrap();
                assert_eq!(app.practice_opponent, ControllerType::Cpu);
            }
        }
    }

    #[tokio::test]
    async fn practice_defaults_to_drills_and_keeps_field_during_bot_selection() {
        let mut app = App::with_settings(Journal::default(), None, Settings::default()).unwrap();
        app.signed_in = true;
        let (_tx, mut cancel) = watch::channel(false);
        app.starter = Some("controller.mjs".into());
        let item = app
            .view()
            .await
            .items
            .into_iter()
            .find(|item| item.label == "Practice with this bot")
            .unwrap();
        app.select(item, &mut cancel).await.unwrap();
        assert_eq!(app.page, Page::PracticeSetup(PracticeField::Scripted));
        app.starter = None;
        assert_eq!(PracticeField::Scripted.setup(), json!({}));
        let field = PracticeField::Builtin {
            id: "red_gulch".into(),
            name: "Red Gulch".into(),
        };
        assert_eq!(field.setup(), json!({"mapId":"red_gulch"}));
        app.select(
            Item::new("Select controller", Action::LaunchPractice(field.clone())),
            &mut cancel,
        )
        .await
        .unwrap();
        assert_eq!(app.page, Page::Bots);
        assert!(
            matches!(app.after_selection.unwrap().action, Action::LaunchPractice(saved) if saved == field)
        );
    }

    #[test]
    fn only_released_tournament_stages_offer_both_practice_sides() {
        let event = json!({"title":"Cup", "releasedStages":1, "tournament":{"config":{"stages":[
            {"name":"Groups"}, {"name":"Final"}
        ]}}});
        let mut items = Vec::new();
        App::practice_stage_items("cup", &event, &mut items);
        assert_eq!(items.len(), 2);
        for (side, item) in items.iter().enumerate() {
            let Action::Open(Page::PracticeSetup(field)) = &item.action else {
                panic!("expected practice setup")
            };
            assert_eq!(field.preset(), Some(("cup", 0, side)));
            assert_eq!(
                field.setup(),
                json!({"preset":{"tournamentId":"cup","stage":0,"side":side}})
            );
        }
    }

    #[test]
    fn placement_practice_uses_the_shared_roster_and_requests_the_correct_preset() {
        let event = json!({"releasedStages":1,"tournament":{"config":{"stages":[{"name":"Final"}]},
            "rounds":[[{"positions":[1,2]},{"positions":[3,4]}]],"event":{"resolvedPlacement":{"roster":[{"count":3},{"count":2}]}}}});
        let mut items = Vec::new();
        App::practice_stage_items("cup", &event, &mut items);
        assert_eq!(items.len(), 4);
        let Action::Open(Page::PracticeSetup(field)) = &items[3].action else {
            panic!()
        };
        assert!(matches!(
            field,
            PracticeField::Tournament {
                placement_size: Some(5),
                ..
            }
        ));
        assert_eq!(
            field.setup(),
            json!({"preset":{"tournamentId":"cup","stage":0,"side":1,"placement":true}})
        );
    }

    #[test]
    fn resolves_only_games_links_and_unique_match_ids() {
        let games = json!([
            {"gameType":"match","gameId":"abcdef01999999999999999999999999","watchPath":"/watch/first"},
            {"gameType":"match","gameId":"abcdef01000000000000000000000000","joinPath":"/watch/second"},
            {"gameType":"match","gameId":"12345678999999999999999999999999"}
        ]);
        let lookup = |input| resolve_lobby(&games, "https://example.test", input);
        assert!(lookup("abcdef01").is_err());
        assert_eq!(
            lookup("12345678").unwrap(),
            "12345678999999999999999999999999"
        );
        for (link, id) in [
            ("first", "abcdef01999999999999999999999999"),
            ("second", "abcdef01000000000000000000000000"),
        ] {
            assert_eq!(
                resolve_lobby(
                    &games,
                    "https://example.test",
                    &format!("https://example.test/watch/{link}")
                )
                .unwrap(),
                id
            );
            assert_eq!(lookup(id).unwrap(), id);
        }
        for link in [
            "https://example.test.other/watch/first",
            "https://example.test/watch/first#ticket",
            "https://example.test/view/first",
            "99999999",
        ] {
            assert!(lookup(link).is_err());
        }
    }

    #[tokio::test]
    async fn missing_bot_sends_player_to_selection_and_navigation_cancels_continuation() {
        let mut app = App::with_settings(Journal::default(), None, Settings::default()).unwrap();
        app.signed_in = true;
        let (_tx, mut cancel) = watch::channel(false);
        app.select(
            Item::new("Play against CPU", Action::QuickPlay(ControllerType::Cpu)),
            &mut cancel,
        )
        .await
        .unwrap();
        assert_eq!(app.page, Page::Bots);
        assert!(matches!(
            app.after_selection.as_ref().unwrap().action,
            Action::QuickPlay(ControllerType::Cpu)
        ));
        app.select(Item::open(Page::Main), &mut cancel)
            .await
            .unwrap();
        assert!(app.after_selection.is_none());
    }

    #[test]
    fn tournament_import_previews_access_without_disclosing_password() {
        let mut payload = json!({"access":{"visibility":"private","password":"hidden-example"},
            "event":{"title":"Cup","manualAdvancement":true,"stages":[{"name":"G"},{"name":"Q"},{"name":"S"},{"name":"F"}]}});
        assert_eq!(
            event_summary(&payload).unwrap(),
            "Create private tournament · manual advancement · Cup"
        );
        payload["access"]["password"] = json!("short");
        assert!(event_summary(&payload).is_err());
        payload["access"]["visibility"] = json!("public");
        assert!(event_summary(&payload).is_err());
        payload["access"]["password"] = Value::Null;
        assert!(event_summary(&payload).unwrap().contains("public"));
        payload["event"]["stages"] = json!([]);
        assert!(event_summary(&payload).is_err());
    }

    #[test]
    fn name_conflicts_reopen_only_the_registration_name() {
        let conflict = PlayerError::Api {
            status: 409,
            code: "team_name_taken".into(),
            message: String::new(),
        };
        let mut join = Item::new("Join match", Action::Join("lobby".into()))
            .fields([field("Team name", ""), secret("Match password")]);
        let notice = join.retry_team_name(&conflict, "Owls").unwrap();
        assert!(notice.contains("match") && notice.contains("Ctrl+U"));
        assert_eq!(join.fields[0].default, "Owls");
        assert!(join.fields[1].secret && join.fields[1].default.is_empty());

        let mut register = Item::new("Register", Action::Register("event".into()))
            .fields([field("Team name", "")]);
        let missing = PlayerError::Api {
            status: 400,
            code: "invalid_team_name".into(),
            message: String::new(),
        };
        assert!(
            register
                .retry_team_name(&missing, "")
                .unwrap()
                .contains("Enter a tournament team name")
        );
        let notice = register.retry_team_name(&conflict, "Player").unwrap();
        assert!(notice.contains("tournament") && !notice.contains("automatic"));
        assert_eq!(register.fields[0].default, "Player");
        let unrelated = PlayerError::Invalid("Invalid team name".into());
        assert!(register.retry_team_name(&unrelated, "Other").is_none());
    }

    #[tokio::test]
    async fn cpu_match_confirmation_precedes_creation_for_both_opponents() {
        let mut app = App::with_settings(
            Journal::default(),
            Some("bot/controller.rs".into()),
            Settings::default(),
        )
        .unwrap();
        app.signed_in = true;
        let (_tx, mut cancel) = watch::channel(false);
        for (cpu, name, label) in [
            (ControllerType::Cpu, "", "assigned automatically"),
            (ControllerType::CpuAdvanced, "Player", "Player"),
            (ControllerType::CpuXtreme, "Challenger", "Challenger"),
            (ControllerType::Cpu, "Study side", "Study side"),
        ] {
            app.settings.current_mut().set_team_name(name);
            app.select(Item::new("CPU", Action::QuickPlay(cpu)), &mut cancel)
                .await
                .unwrap();
            let prompt = app.prompt.take().unwrap();
            assert!(
                prompt.confirm
                    && prompt.label.contains("Public match")
                    && prompt.label.contains(label)
            );
            app.cancel_form();
            assert!(app.active.is_none());
        }
    }

    #[tokio::test]
    async fn main_menu_tracks_account_and_protects_practice() {
        let mut app = App::with_settings(Journal::default(), None, Settings::default()).unwrap();
        let (_tx, mut cancel) = watch::channel(false);
        let view = app.view().await;
        assert_eq!(view.page, Page::Main);
        let labels = |view: &View| {
            view.items
                .iter()
                .map(|item| item.label.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(&view),
            [
                "Login",
                "Play against CPU",
                "My bots",
                "Run my bot in Practice",
                "Local Practice",
                "Join by link or lobby ID"
            ]
        );
        for item in [
            view.items[1].clone(),
            view.items[3].clone(),
            Item::open(Page::Matches),
            Item::open(Page::Tournaments),
        ] {
            app.select(item, &mut cancel).await.unwrap();
            assert!(matches!(
                app.view().await.prompt.unwrap().action,
                Action::Login(false)
            ));
            assert_eq!(app.page, Page::Main);
            app.cancel_form();
            assert!(app.pending.is_none());
        }
        app.select(view.items[2].clone(), &mut cancel)
            .await
            .unwrap();
        assert_eq!(app.page, Page::Bots);
        app.signed_in = true;
        app.select(Item::open(Page::Main), &mut cancel)
            .await
            .unwrap();
        assert_eq!(
            labels(&app.view().await),
            [
                "Play against CPU",
                "My bots",
                "Run my bot in Practice",
                "Local Practice",
                "Join by link or lobby ID",
                "Logout"
            ]
        );
    }

    #[tokio::test]
    async fn expired_account_returns_to_login_without_replaying_mutations() {
        let mut app = App::with_settings(Journal::default(), None, Settings::default()).unwrap();
        app.page = Page::Tournament("event".into());
        app.signed_in = true;
        let error = |code: &str| PlayerError::Api {
            status: 401,
            code: code.into(),
            message: String::new(),
        };
        assert!(!app.account_expired(&error("controller_auth_required")));
        assert!(app.account_expired(&error("authentication_required")));
        assert!(!app.signed_in);
        assert!(
            matches!(app.pending.as_ref().unwrap().action, Action::Open(Page::Tournament(ref id)) if id == "event")
        );
        assert_eq!(app.page, Page::Main);
        let (_tx, mut cancel) = watch::channel(false);
        assert!(
            app.submit(Item::auth(false, ""), &[], &mut cancel)
                .await
                .is_err()
        );
        assert!(app.view().await.prompt.is_some());
        app.cancel_form();
        assert!(app.pending.is_none());
    }
}
