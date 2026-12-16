mod app;
mod bot;
mod enter;
mod hosted;
mod local;
mod profile;
mod tui;
mod validation;

use bot::{Bot, Connection, Journal, Sdk, env_required};
use clap::{Parser, Subcommand};
use program_the_flag_sdk::protocol::ControllerType;
use std::{io::IsTerminal, path::PathBuf, time::Duration};
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn err(message: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> {
    message.into().into()
}

#[derive(Debug, PartialEq, serde::Deserialize)]
pub struct Exercise {
    id: String,
    name: String,
    description: String,
    opponent: String,
    side: String,
    runners: u16,
}

static EXERCISES: std::sync::LazyLock<Vec<Exercise>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../protocol/practice-presets.json"))
        .expect("valid exercise catalog")
});

fn cpu_level(advanced: bool, xtreme: bool) -> ControllerType {
    if xtreme {
        ControllerType::CpuXtreme
    } else if advanced {
        ControllerType::CpuAdvanced
    } else {
        ControllerType::Cpu
    }
}

fn exercise(id: &str, custom_opponent: bool) -> Result<&'static Exercise> {
    let item = EXERCISES
        .iter()
        .find(|item| item.id == id)
        .ok_or_else(|| err("Unknown preset. Run ptf practice list"))?;
    if custom_opponent && item.opponent == "none" {
        return Err(err("Solo exercises have no opponent"));
    }
    Ok(item)
}

fn selected_controller(path: Option<PathBuf>) -> Result<PathBuf> {
    path.or_else(|| {
        [
            "bot/controller.rs",
            "bot/controller.mjs",
            "bot/Controller.java",
            "bot.toml",
        ]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
    })
    .or_else(|| profile::Settings::load().ok()?.current().bot.clone())
    .ok_or_else(|| err("Select a bot with --controller PATH"))
}

#[derive(Parser)]
#[command(version, about = "Play and host Program the Flag with your bot")]
struct Options {
    /// Starter controller supplied by an SDK checkout.
    #[arg(long)]
    controller: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Configure and play a browser-hosted match with local bot projects.
    Local(local::Options),
    /// Register or resume your team and launch its controller.
    Enter(enter::Enter),
    /// Host or join an ordinary match with your controller.
    #[command(subcommand)]
    Match(hosted::Match),
    /// Register or resume a tournament team.
    #[command(subcommand)]
    Tournament(Tournament),
    /// Run hosted Practice, list exercises, or choose a preset.
    Practice {
        #[arg(value_parser = ["list"], conflicts_with = "preset")]
        action: Option<String>,
        #[arg(long)]
        preset: Option<String>,
        /// Use CPU - Advanced on Grass Field or in a competitive preset.
        #[arg(long, conflicts_with = "action")]
        advanced: bool,
        /// Use xtreme-CPU on Grass Field or in a competitive preset.
        #[arg(long, conflicts_with_all = ["action", "advanced"])]
        xtreme: bool,
    },
    /// Print the live hosted Practice summary as JSON.
    PracticeSummary {
        arena: String,
        #[arg(long)]
        end: bool,
    },
    /// Create, validate, or launch a local bot
    Bot {
        #[command(subcommand)]
        command: BotCommand,
    },
}

#[derive(Subcommand)]
enum Tournament {
    /// Register or resume a team and follow its fixtures.
    Join(enter::Enter),
}

#[derive(Subcommand)]
enum BotCommand {
    /// Create a controller project from this SDK checkout in an empty directory
    Init {
        #[arg(long, value_enum)]
        sdk: Sdk,
        /// Override checkout detection with an SDK directory (Java/Rust) or packed .tgz (Node)
        #[arg(long)]
        sdk_path: Option<PathBuf>,
        #[arg(default_value = ".")]
        directory: PathBuf,
    },
    /// Validate a manifest and run its build command
    Check {
        #[arg(default_value = "bot.toml")]
        manifest: PathBuf,
    },
    /// Test the selected bot through an offline match and tournament
    Test {
        /// Starter controller or trusted bot.toml
        path: Option<PathBuf>,
    },
    /// Build and launch using PTF_URL, PTF_CREDENTIAL and related environment settings
    Run {
        #[arg(default_value = "bot.toml")]
        manifest: PathBuf,
    },
}

#[tokio::main]
async fn main() {
    if let Err(error) = run(Options::parse()).await {
        eprintln!("ptf: {error}");
        std::process::exit(1);
    }
}

async fn run(options: Options) -> Result<()> {
    if let Some(Command::Local(local)) = options.command {
        if !local.default_match
            && local.preset.is_none()
            && local.bot.is_empty()
            && std::io::stdin().is_terminal()
            && std::io::stdout().is_terminal()
        {
            return tui::run_with_local(options.controller, Some(local)).await;
        }
        if let Some(id) = &local.preset {
            exercise(id, local.advanced || local.xtreme)?;
        }
        let starter = if local.default_match || local.preset.is_some() {
            Some(selected_controller(options.controller)?)
        } else {
            None
        };
        let origin = profile::Settings::load()?.current().server.clone();
        let mut game = local::LocalMatch::new(&local, &origin).await?;
        if local.attach.is_none() {
            tui::open_url(&game.lobby_url)?;
        }
        let (_keep, mut cancel) = tokio::sync::watch::channel(false);
        let work = async {
            let journal = Journal::default();
            if let Some(path) = starter {
                if local.default_match {
                    println!(
                        "Opening Local Practice. Allow local network access in the browser if asked."
                    );
                    println!(
                        "Starting {} against the CPU. Close the match tab to stop.",
                        path.display()
                    );
                }
                game.launch_player(&path, &mut cancel, &journal).await?;
            } else {
                game.wait_lobby().await?;
            }
            let mut cursor = 0;
            let mut teams = std::collections::BTreeSet::new();
            for entry in &local.bot {
                let (team, path) = entry
                    .split_once('=')
                    .ok_or_else(|| err("Use --bot TEAM=PATH"))?;
                if !teams.insert(team) {
                    return Err(err(format!("Duplicate team {team}")));
                }
                game.launch(team, std::path::Path::new(path), &mut cancel, &journal)
                    .await?;
            }
            if let Some(url) = game.watch_url() {
                println!("Watch {url}");
            }
            while !game.ended() {
                game.poll(&journal)?;
                for line in journal.since(&mut cursor) {
                    eprintln!("{line}");
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Ok(())
        };
        tokio::select! { result = work => return result, _ = interrupt()? => return Ok(()) }
    }
    if let Some(Command::PracticeSummary { arena, end }) = &options.command {
        let (api, _, _) = enter::account().await?;
        let summary = api.practice_summary(arena).await?;
        println!("{}", serde_json::to_string(&summary)?);
        if *end {
            api.end_practice(arena).await?;
        }
        return Ok(());
    }
    let checkout_controller = options.controller.clone();
    let mut tournament = None;
    let mut hosted = None;
    let command = match options.command {
        Some(Command::Practice {
            action,
            preset,
            advanced,
            xtreme,
        }) => {
            if action.is_some() {
                for item in EXERCISES.iter() {
                    println!("{}  {}  {}", item.id, item.name, item.description);
                }
                return Ok(());
            }
            let preset = preset
                .as_deref()
                .map(|id| exercise(id, advanced || xtreme))
                .transpose()?
                .map(|e| e.id.as_str());
            hosted = Some(hosted::Mode::Practice {
                preset,
                opponent: cpu_level(advanced, xtreme),
            });
            BotCommand::Run {
                manifest: selected_controller(options.controller)?,
            }
        }
        Some(Command::Match(action)) => {
            hosted = Some(hosted::Mode::Match(action));
            BotCommand::Run {
                manifest: selected_controller(options.controller)?,
            }
        }
        Some(Command::Bot {
            command: BotCommand::Test { path },
        }) => {
            let path = selected_controller(path.or(options.controller))?;
            let report = validation::Report {
                console: true,
                ..Default::default()
            };
            let (tx, mut cancel) = tokio::sync::watch::channel(false);
            let stop = interrupt()?;
            tokio::spawn(async move {
                stop.await;
                let _ = tx.send(true);
            });
            let result = report.run(&path, &mut cancel).await;
            if result.is_err() {
                for line in report.logs.lines() {
                    eprintln!("{line}");
                }
            }
            return result.map(|_| ());
        }
        Some(Command::Bot { command }) => command,
        Some(Command::Enter(enter) | Command::Tournament(Tournament::Join(enter))) => {
            let path = selected_controller(options.controller)?;
            tournament = Some(enter);
            BotCommand::Run { manifest: path }
        }
        None => {
            if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
                return Err(err("Run ptf in a terminal, or use ptf --help"));
            }
            let starter = options
                .controller
                .or_else(|| {
                    let p = PathBuf::from("bot/controller.rs");
                    p.is_file().then_some(p)
                })
                .map(std::fs::canonicalize)
                .transpose()?;
            return tui::run(starter).await;
        }
        _ => unreachable!(),
    };
    let (manifest, launch) = match command {
        BotCommand::Init {
            sdk,
            sdk_path,
            directory,
        } => {
            let controller = bot::init(
                sdk,
                &directory,
                sdk_path.as_deref(),
                checkout_controller.as_deref(),
            )?;
            println!("Edit {}", controller.display());
            if matches!(sdk, Sdk::Node) {
                println!("Run npm install in {}", directory.display());
            }
            println!(
                "Then select {} in ptf.",
                directory.join("bot.toml").display()
            );
            return Ok(());
        }
        BotCommand::Test { .. } => unreachable!(),
        BotCommand::Check { manifest } => (manifest, false),
        BotCommand::Run { manifest } => (manifest, true),
    };
    let bot = Bot::load(&manifest)?;
    let journal = Journal::default();
    let (_keep_alive, mut cancel) = tokio::sync::watch::channel(false);
    let mut output = tokio::time::interval(Duration::from_millis(100));
    let mut printed = 0;
    let mut previous_status = None;
    let mut report = || {
        for line in journal.since(&mut printed) {
            eprintln!("{line}");
        }
        let status = journal.status();
        if status != previous_status {
            if let Some(status) = &status {
                eprintln!("Bot {status}");
            }
            previous_status = status;
        }
    };
    let interrupt = interrupt()?;
    tokio::pin!(interrupt);
    {
        let work = async {
            tokio::select! {
                _ = &mut interrupt => return Ok(()),
                result = bot.prepare(&journal, &mut cancel) => result?,
            }
            if !launch {
                println!(
                    "Build check passed for {}. Run bot test to check gameplay.",
                    bot.name
                );
                return Ok(());
            }
            if let Some(mode) = hosted {
                return hosted::run(mode, &bot, &journal, &mut interrupt).await;
            }
            let connection = if let Some(enter) = tournament {
                tokio::select! {
                    _ = &mut interrupt => return Ok(()),
                    result = enter.connection() => result?,
                }
            } else {
                let role = match std::env::var("PTF_ROLE").as_deref() {
                    Ok("practice") => "practice",
                    Ok("tournament") => "tournament",
                    Ok("controller") | Err(_) => "controller",
                    _ => return Err(err("PTF_ROLE must be practice, tournament, or controller")),
                };
                Connection {
                    url: env_required("PTF_URL")?,
                    credential: Zeroizing::new(env_required("PTF_CREDENTIAL")?),
                    team_id: if role == "practice" {
                        "player".into()
                    } else {
                        env_required("PTF_TEAM_ID")?
                    },
                    role,
                    team_name: std::env::var("PTF_TEAM_NAME").unwrap_or_default(),
                }
            };
            tokio::select! {
                // Honor an interrupt received during creation before spawning the bot.
                biased;
                _ = &mut interrupt => Ok(()),
                result = hosted::run_bot(&bot, &journal, connection, 0) => result,
            }
        };
        tokio::pin!(work);
        loop {
            tokio::select! {
                result = &mut work => { report(); break result; }
                _ = output.tick() => report(),
            }
        }
    }
}

fn interrupt() -> Result<impl std::future::Future<Output = ()>> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut interrupt = signal(SignalKind::interrupt())?;
        let mut terminate = signal(SignalKind::terminate())?;
        Ok(async move {
            tokio::select! { _ = interrupt.recv() => {}, _ = terminate.recv() => {} }
        })
    }
    #[cfg(not(unix))]
    Ok(async {
        let _ = tokio::signal::ctrl_c().await;
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdk_commands_require_the_right_mode_and_arguments() {
        for args in [
            "local",
            "local --default",
            "local --default --origin http://localhost:3000",
            "local --preset 1v1 --advanced",
            "practice",
            "practice list",
            "practice --preset 1v1",
            "practice --advanced",
            "practice --preset 1v1 --advanced",
            "match host --guest-link",
            "match host --advanced",
            "match host --xtreme",
            "practice --xtreme",
            "practice --preset 1v1 --xtreme",
            "local --preset 1v1 --xtreme",
            "match join ab123456 --replace",
            "tournament join cup --team Owls --supplied",
        ] {
            Options::try_parse_from(std::iter::once("ptf").chain(args.split_whitespace())).unwrap();
        }
        for args in [
            "local --default --preset 1v1",
            "local --default --attach https://example.com",
            "local --default --config match.json",
            "local --default --bot red=bot.toml",
            "local --default --advanced",
            "local --default --xtreme",
            "local --xtreme",
            "practice list --xtreme",
            "match join ab123456 --xtreme",
            "match host --advanced --xtreme",
            "practice --advanced --xtreme",
            "local --preset 1v1 --advanced --xtreme",
            "practice list --advanced",
            "match join ab123456 --advanced",
            "practice host",
            "practice join ab123456",
            "match",
            "match join",
            "match host --replace",
            "tournament join",
            "tournament join cup --replace --supplied",
        ] {
            assert!(
                Options::try_parse_from(std::iter::once("ptf").chain(args.split_whitespace()))
                    .is_err(),
                "{args}"
            );
        }
    }
}
