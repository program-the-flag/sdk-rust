//! Exercise the selected executable through the same process contract as play.
//! The observations here come from the socket, never from PTF_STATUS.
mod field;
mod gate;
mod session;

use crate::{
    Result,
    bot::{Bot, Journal, Process},
    err,
};
use field::Field;
use gate::Gate;
use program_the_flag_sdk::protocol;
use session::Session;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{sync::watch, time::timeout};

const MATCH: &[&str] = &[
    "Connect and join the assigned team",
    "Lobby setup, readiness and kickoff wait",
    "Send valid inputs",
    "Pause and resume",
    "Jail, scoring and round reset",
    "Host reset, ready again and resume",
    "Reconnect during play and send inputs",
];
const CUP: &[&str] = &[
    "Wait for the first fixture",
    "Semi-final · join, ready and play",
    "Wait between stages and through a bye",
    "Final · new side, roster and input rate",
    "Recover from temporary unavailability",
    "Retried final · join a replacement arena",
    "Recognize tournament completion",
    "Exit after completion",
];
const AUTH: &[&str] = &[
    "Handle a rejected credential",
    "Report rejection and stop retrying",
];

#[derive(Clone, Copy, PartialEq)]
enum Scenario {
    Match,
    Tournament,
    Authentication,
}

#[derive(Clone, Default)]
pub struct Report {
    pub lines: Journal,
    pub logs: Journal,
    pub console: bool,
    pub running: Arc<AtomicBool>,
}

impl Report {
    fn line(&self, line: impl Into<String>) {
        let line = line.into();
        if self.console {
            println!("{line}");
        }
        self.lines.log(line);
    }

    pub async fn run(&self, path: &Path, cancel: &mut watch::Receiver<bool>) -> Result<Bot> {
        self.running.store(true, Ordering::Relaxed);
        self.lines.clear();
        self.logs.clear();
        self.line("Testing bot · building controller");
        let mut build_cancel = cancel.clone();
        let result = tokio::select! {
            biased;
            _ = cancel.wait_for(|v| *v) => Err(err("Test cancelled")),
            result = self.suite(path, &mut build_cancel) => result,
        };
        if let Err(e) = &result {
            self.line(format!("Stopped · {e}"));
        }
        self.running.store(false, Ordering::Relaxed);
        result
    }

    async fn suite(&self, path: &Path, cancel: &mut watch::Receiver<bool>) -> Result<Bot> {
        let bot = Bot::load(path).map_err(|e| err(format!("Project error · {e}")))?;
        bot.prepare(&self.logs, cancel)
            .await
            .map_err(|e| err(format!("Build error · {e}")))?;
        self.line("PASS  Build and launch settings");
        let mut failed = 0;
        let mut skipped = 0;
        let mut warnings = 0;
        let mut passed = 1;
        for scenario in [
            Scenario::Match,
            Scenario::Tournament,
            Scenario::Authentication,
        ] {
            let (name, steps) = match scenario {
                Scenario::Match => ("Match", MATCH),
                Scenario::Tournament => ("Tournament", CUP),
                Scenario::Authentication => ("Authentication", AUTH),
            };
            self.line(format!("── {name} ──"));
            let gate = Gate::bind(scenario == Scenario::Tournament)
                .await
                .map_err(|e| err(format!("Local test server error · {e}")))?;
            // The final launch deliberately receives a 401. Its expected
            // exception should not obscure the real bot's diagnostic output.
            let rejected = Journal::default();
            let logs = if scenario == Scenario::Authentication {
                &rejected
            } else {
                &self.logs
            };
            let mut process = bot
                .start(&gate.connection, logs)
                .map_err(|e| err(format!("Launch error · {e}")))?;
            let mut checks = Checks {
                report: self,
                steps,
                current: 0,
                warnings: 0,
            };
            let result = match scenario {
                Scenario::Match => checks.ordinary(&gate, &mut process).await,
                Scenario::Tournament => checks.tournament(&gate, &mut process).await,
                Scenario::Authentication => checks.credential(&gate, &mut process).await,
            };
            process.stop().await;
            passed += checks.current;
            warnings += checks.warnings;
            if let Err(e) = result {
                failed += 1;
                self.line(format!("FAIL  {} · {e}", steps[checks.current]));
                if scenario == Scenario::Authentication {
                    for line in rejected.lines() {
                        self.logs.log(line);
                    }
                }
                for label in &steps[checks.current + 1..] {
                    skipped += 1;
                    self.line(format!("SKIP  {label}"));
                }
            }
        }
        self.line(format!(
            "{passed} passed · {failed} failed · {warnings} warnings · {skipped} skipped"
        ));
        if failed != 0 {
            self.line(bot.runner_hint());
            return Err(err(
                "Bot validation failed. See the failed checks and bot logs.",
            ));
        }
        Ok(bot)
    }
}

struct Checks<'a> {
    report: &'a Report,
    steps: &'static [&'static str],
    current: usize,
    warnings: usize,
}

impl Checks<'_> {
    async fn step<T>(
        &mut self,
        process: &mut Process,
        hint: &str,
        work: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let label = self.steps[self.current];
        self.report.line(format!("RUN   {label}"));
        let outcome = tokio::select! {
            biased;
            result = timeout(Duration::from_secs(12), work) => {
                result.unwrap_or_else(|_| Err(err("Timed out after 12 seconds.")))
            }
            status = process.wait() => Err(err(format!("Controller exited early ({}).", status?))),
        };
        let value = outcome.map_err(|e| err(format!("{e} {hint}")))?;
        self.pass();
        Ok(value)
    }

    fn pass(&mut self) {
        self.report
            .line(format!("PASS  {}", self.steps[self.current]));
        self.current += 1;
    }

    async fn ordinary(&mut self, gate: &Gate, process: &mut Process) -> Result<()> {
        let field = Field::new(&gate.connection.team_id, 0, false);
        let mut s = self
            .step(
                process,
                "Use the supplied URL and credentials.",
                Session::join(gate, field, 0, None),
            )
            .await?;
        self.step(
            process,
            "Signal ready in the lobby after setup is accepted.",
            s.ready(),
        )
        .await?;
        self.step(process, "Check your inputs callback.", s.play())
            .await?;
        self.step(process, "Resume decisions when play restarts.", s.pause())
            .await?;
        self.step(
            process,
            "Handle an empty list of free units and continue after scoring.",
            s.score(),
        )
        .await?;
        if !self
            .step(
                process,
                "A host reset returns to the lobby. Tolerate a late invalid_phase reply.",
                s.reset(),
            )
            .await?
        {
            self.report.line(
                "WARN  No input was in flight at reset. The late rejection could not be exercised.",
            );
            self.warnings += 1;
        }
        let (field, tick) = s.disconnect();
        self.step(
            process,
            "Reconnect using the original team and credential, even without a new lobby.",
            async {
                let mut s = Session::join(gate, field, tick, None).await?;
                s.play().await
            },
        )
        .await
    }

    async fn tournament(&mut self, gate: &Gate, process: &mut Process) -> Result<()> {
        const NEXT: &str =
            "Keep the tournament runner alive and reconnect with the same key until HTTP 410.";
        self.step(process, NEXT, gate.reject(409)).await?;
        self.step(
            process,
            "Retry after HTTP 409 and prepare your team in every lobby.",
            fixture(gate, false),
        )
        .await?;
        self.step(process, NEXT, async {
            gate.reject(409).await?;
            gate.reject(409).await
        })
        .await?;
        self.step(
            process,
            "Read the current configuration and team IDs again.",
            fixture(gate, true),
        )
        .await?;
        self.step(process, NEXT, gate.reject(503)).await?;
        self.step(
            process,
            "Retry after HTTP 503. A replacement arena starts in the lobby at tick zero.",
            fixture(gate, true),
        )
        .await?;
        self.step(process, NEXT, gate.reject(410)).await?;
        self.exit(gate, process, true).await
    }

    async fn credential(&mut self, gate: &Gate, process: &mut Process) -> Result<()> {
        self.step(
            process,
            "Connect using the assigned team.",
            gate.reject(401),
        )
        .await?;
        self.exit(gate, process, false).await
    }

    async fn exit(&mut self, gate: &Gate, process: &mut Process, success: bool) -> Result<()> {
        let status = tokio::select! {
            result = timeout(Duration::from_secs(5), process.wait()) => {
                result.map_err(|_| err("Controller did not exit within five seconds."))??
            }
            _ = gate.reject(if success { 410 } else { 401 }) => {
                return Err(err("Stop retrying after a terminal response."));
            }
        };
        if status.code().is_none() || status.success() != success {
            return Err(err(if success {
                "Exit successfully after HTTP 410."
            } else {
                "Exit with a failure status on HTTP 401."
            }));
        }
        self.pass();
        Ok(())
    }
}

async fn fixture(gate: &Gate, final_round: bool) -> Result<()> {
    let field = Field::new(
        &gate.connection.team_id,
        usize::from(final_round),
        final_round,
    );
    let mut s = Session::join(
        gate,
        field,
        0,
        Some(if final_round { "Final" } else { "Semi-final" }),
    )
    .await?;
    tokio::select! {
        result = async {
            s.ready().await?;
            s.play().await?;
            s.finish().await
        } => result,
        // Java may keep checking HEAD on a live fixture.
        _ = gate.admit() => Err(err("Unexpected second connection during a live fixture.")),
    }
}
