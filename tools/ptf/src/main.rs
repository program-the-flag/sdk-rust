mod app;
mod bot;
mod enter;
mod local;
mod profile;
mod tui;

use bot::{Bot, Connection, Journal, Sdk, env_required};
use clap::{Parser, Subcommand};
use std::{io::IsTerminal, path::PathBuf, time::Duration};
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn err(message: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> {
    message.into().into()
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
    #[command(hide = true)]
    PracticeExampleController,
    /// Configure and play a browser-hosted match with local bot projects.
    Local(local::Options),
    /// Register or resume your team and launch its controller.
    Enter(enter::Enter),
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
enum BotCommand {
    /// Create a controller project in an empty directory
    Init {
        #[arg(long, value_enum)]
        sdk: Sdk,
        /// SDK export directory (Java/Rust) or packed SDK tarball (Node)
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
    /// Build and launch using PTF_URL, PTF_CREDENTIAL and related environment settings
    Run {
        #[arg(default_value = "bot.toml")]
        manifest: PathBuf,
    },
}

struct PracticeExample;

impl program_the_flag_sdk::runner::Strategy for PracticeExample {
    fn inputs(
        &mut self,
        state: &program_the_flag_sdk::protocol::StateSnapshot,
        context: &program_the_flag_sdk::runner::Context,
    ) -> Vec<program_the_flag_sdk::protocol::UnitInput> {
        let Some(unit) = state
            .units
            .iter()
            .find(|unit| unit.team_id == context.team_id)
        else {
            return vec![];
        };
        if unit.jailed {
            return vec![];
        }
        vec![program_the_flag_sdk::protocol::UnitInput {
            unit_id: unit.id.clone(),
            forward: 0.5,
            lateral: 0.0,
            turn: 0.75,
        }]
    }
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
        if local.bot.is_empty() && std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
        {
            return tui::run_with_local(options.controller, Some(local)).await;
        }
        let origin = profile::Settings::load()?.current().server.clone();
        let mut game = local::LocalMatch::new(&local, &origin).await?;
        if local.attach.is_none() {
            tui::open_url(&game.lobby_url)?;
        }
        let (_keep, mut cancel) = tokio::sync::watch::channel(false);
        let work = async {
            game.wait_lobby().await?;
            let journal = Journal::default();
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
    if matches!(options.command, Some(Command::PracticeExampleController)) {
        return program_the_flag_sdk::runner::run(PracticeExample)
            .await
            .map_err(|e| err(e.to_string()));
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
    let mut tournament = None;
    let command = match options.command {
        Some(Command::Bot { command }) => command,
        Some(Command::Enter(enter)) => {
            let path = options
                .controller
                .or_else(|| {
                    [
                        "bot/controller.rs",
                        "bot/controller.mjs",
                        "bot/Controller.java",
                        "bot.toml",
                    ]
                    .iter()
                    .map(PathBuf::from)
                    .find(|p| p.is_file())
                })
                .ok_or_else(|| err("Select a bot with --controller PATH"))?;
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
            let controller = bot::init(sdk, &directory, sdk_path.as_deref())?;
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
    let work = async {
        bot.prepare(&journal, &mut cancel).await?;
        if !launch {
            println!("{} is ready", bot.name);
            return Ok(());
        }
        let connection = if let Some(enter) = tournament {
            enter.connection().await?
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
                team_name: std::env::var("PTF_TEAM_NAME").unwrap_or_else(|_| "Player".into()),
            }
        };
        let mut process = bot.start(&connection, &journal)?;
        let status = process.wait().await?;
        if !status.success() {
            return Err(err(format!("Bot exited with {status}")));
        }
        Ok(())
    };
    tokio::pin!(work);
    loop {
        tokio::select! {
            result = &mut work => { report(); return result; }
            _ = output.tick() => report(),
            _ = &mut interrupt => return Ok(()),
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
