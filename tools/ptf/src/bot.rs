use crate::{Result, err};
use clap::ValueEnum;
use process_wrap::tokio::{KillOnDrop, TokioChildWrapper, TokioCommandWrap};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    process::{ExitStatus, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
    task::JoinHandle,
};

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum Sdk {
    Node,
    Java,
    Rust,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u8,
    name: String,
    #[serde(default = "dot")]
    working_directory: PathBuf,
    build: Option<Vec<String>>,
    launch: Vec<String>,
    #[serde(default)]
    runner_status: bool,
}

fn dot() -> PathBuf {
    ".".into()
}

pub struct Bot {
    pub name: String,
    base: PathBuf,
    cwd: PathBuf,
    build: Option<Vec<String>>,
    launch: Vec<String>,
    pub runner_status: bool,
}

#[derive(Clone)]
pub struct Connection {
    pub url: String,
    pub credential: zeroize::Zeroizing<String>,
    pub team_id: String,
    pub role: &'static str,
    pub team_name: String,
}

const CONNECTION_ENV: [&str; 5] = [
    "PTF_URL",
    "PTF_CREDENTIAL",
    "PTF_TEAM_ID",
    "PTF_ROLE",
    "PTF_TEAM_NAME",
];

impl Bot {
    pub fn runner_hint(&self) -> &'static str {
        match self.launch[0].as_str() {
            "node" => {
                "Node · Let runBot handle connections and phases. Edit setup and inputs in your strategy."
            }
            "java" => "Java · Use BotRunner.run with a Strategy for setup and inputs.",
            path if path.contains("ptf-bot") || path.contains("ptf-build-your-bot") => {
                "Rust · Implement Strategy and let runner::run manage the session."
            }
            _ => {
                "Check the SDK bot contract for connection settings, readiness and tournament retries."
            }
        }
    }

    pub fn practice_example() -> Result<Self> {
        let executable = std::env::current_exe()?;
        let root = executable
            .parent()
            .ok_or_else(|| err("Missing CLI directory"))?
            .to_owned();
        Ok(Self {
            name: "Practice example".into(),
            base: root.clone(),
            cwd: root,
            build: None,
            launch: vec![
                executable
                    .into_os_string()
                    .into_string()
                    .map_err(|_| err("CLI path must be UTF-8"))?,
                "practice-example-controller".into(),
            ],
            runner_status: true,
        })
    }

    pub fn load(path: &Path) -> Result<Self> {
        let path = path.canonicalize()?;
        let base = path
            .parent()
            .ok_or_else(|| err("Manifest needs a parent directory"))?
            .to_owned();
        if base.file_name() == Some(OsStr::new("bot")) {
            let root = base.parent().ok_or_else(|| err("Missing SDK root"))?;
            let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
            let gradle = if cfg!(windows) {
                "./gradlew.bat"
            } else {
                "./gradlew"
            };
            let rust_executable;
            let (build, launch) = match path.file_name().and_then(OsStr::to_str) {
                Some("controller.mjs") => {
                    (vec![npm, "run", "check:bot"], vec!["node", "bot/run.mjs"])
                }
                Some("controller-build-your-bot.mjs") => (
                    vec![npm, "run", "check:bot", "--", "--build-your-bot"],
                    vec!["node", "bot/run.mjs", "--build-your-bot"],
                ),
                Some("Controller.java") => (
                    vec![gradle, "--no-daemon", "prepareBot"],
                    vec!["java", "-cp", "build/ptf-bot/*", "Starter"],
                ),
                Some("controller-build-your-bot.java") => (
                    vec![gradle, "--no-daemon", "prepareBuildYourBot"],
                    vec!["java", "-cp", "build/ptf-build-your-bot/*", "Starter"],
                ),
                Some(file @ ("controller.rs" | "controller-build-your-bot.rs")) => {
                    let binary = if file == "controller.rs" {
                        "ptf-bot"
                    } else {
                        "ptf-build-your-bot"
                    };
                    rust_executable =
                        format!("./target/debug/{binary}{}", std::env::consts::EXE_SUFFIX);
                    (
                        vec![
                            "cargo",
                            "build",
                            "--locked",
                            "--bin",
                            binary,
                            "--target-dir",
                            "target",
                        ],
                        vec![rust_executable.as_str()],
                    )
                }
                _ => (vec![], vec![]),
            };
            if !launch.is_empty() {
                return Ok(Self {
                    name: path.display().to_string(),
                    base: root.into(),
                    cwd: root.into(),
                    build: Some(build.into_iter().map(String::from).collect()),
                    launch: launch.into_iter().map(String::from).collect(),
                    runner_status: true,
                });
            }
        }
        let manifest: Manifest = toml::from_str(&fs::read_to_string(&path)?)?;
        if manifest.version != 1 || manifest.name.trim().is_empty() {
            return Err(err(
                "Expected a version 1 manifest with a nonempty bot name",
            ));
        }
        for args in manifest.build.iter().chain([&manifest.launch]) {
            if args.first().is_none_or(|program| program.trim().is_empty()) {
                return Err(err("Build and launch commands need an executable"));
            }
        }
        let cwd = base.join(manifest.working_directory).canonicalize()?;
        if !cwd.is_dir() {
            return Err(err("Bot working directory is not a directory"));
        }
        Ok(Self {
            name: manifest.name,
            base,
            cwd,
            build: manifest.build,
            launch: manifest.launch,
            runner_status: manifest.runner_status,
        })
    }

    fn command(&self, args: &[String]) -> Command {
        let program = Path::new(&args[0]);
        let executable = if program.components().count() > 1 {
            self.base.join(program).into_os_string()
        } else {
            OsString::from(program)
        };
        let mut command = Command::new(executable);
        command.current_dir(&self.cwd).args(&args[1..]);
        // Both subprocesses start without the CLI's sign-in and private game
        // credentials. Only start() adds the selected connection back.
        for key in CONNECTION_ENV.into_iter().chain([
            "PTF_LOCAL_INVITE",
            "PTF_LOCAL_ORIGIN",
            "PTF_EMAIL",
            "PTF_PASSWORD",
            "PTF_EVENT_PASSWORD",
            "PTF_MATCH_PASSWORD",
        ]) {
            command.env_remove(key);
        }
        command
    }

    pub async fn prepare(
        &self,
        journal: &Journal,
        cancel: &mut tokio::sync::watch::Receiver<bool>,
    ) -> Result<()> {
        if let Some(args) = &self.build {
            journal.log(format!("Building {}", self.name));
            let mut process = Process::spawn(self.command(args), journal.clone(), None, false)?;
            let status = tokio::select! {
                result = process.wait() => result?,
                _ = cancel.wait_for(|cancelled| *cancelled) => return Err(err("Build cancelled")),
            };
            if !status.success() {
                return Err(err(format!("Bot build failed ({status}). See Logs.")));
            }
        }
        Ok(())
    }

    pub fn start(&self, connection: &Connection, journal: &Journal) -> Result<Process> {
        let mut command = self.command(&self.launch);
        command.envs(CONNECTION_ENV.into_iter().zip([
            connection.url.as_str(),
            connection.credential.as_str(),
            &connection.team_id,
            connection.role,
            &connection.team_name,
        ]));
        Process::spawn(
            command,
            journal.clone(),
            Some(connection.credential.clone()),
            self.runner_status,
        )
    }
}

#[derive(Default)]
struct Output {
    lines: VecDeque<String>,
    status: Option<String>,
    score: Option<String>,
    generation: u64,
    line_count: usize,
}

#[derive(Clone, Default)]
pub struct Journal(Arc<Mutex<Output>>);

impl Journal {
    pub fn clear(&self) {
        *self.0.lock().expect("bot logs") = Output::default();
    }

    pub fn log(&self, line: String) {
        let mut output = self.0.lock().expect("bot logs");
        let clean: String = line
            .chars()
            .filter(|ch| !ch.is_control())
            .take(4096)
            .collect();
        if output.lines.len() >= 400 {
            output.lines.pop_front();
        }
        output.lines.push_back(clean);
        output.line_count += 1;
    }

    pub fn lines(&self) -> Vec<String> {
        self.0
            .lock()
            .expect("bot logs")
            .lines
            .iter()
            .cloned()
            .collect()
    }

    pub fn since(&self, cursor: &mut usize) -> Vec<String> {
        let output = self.0.lock().expect("bot logs");
        let count = output
            .line_count
            .saturating_sub(*cursor)
            .min(output.lines.len());
        *cursor = output.line_count;
        output
            .lines
            .iter()
            .skip(output.lines.len() - count)
            .cloned()
            .collect()
    }

    fn reset_status(&self) -> u64 {
        let mut output = self.0.lock().expect("bot logs");
        output.generation += 1;
        output.status = None;
        output.score = None;
        output.generation
    }

    pub fn score(&self) -> Option<String> {
        self.0.lock().expect("bot logs").score.clone()
    }

    pub fn status(&self) -> Option<String> {
        self.0.lock().expect("bot logs").status.clone()
    }

    fn record(&self, line: &str, generation: Option<u64>) {
        if let Some(generation) = generation
            && let Some(body) = line.strip_prefix("PTF_STATUS ")
            && let Ok(value) = serde_json::from_str::<serde_json::Value>(body)
            && value["version"] == 1
            && let Some(
                event @ ("score" | "connected" | "ready" | "disconnected" | "waiting" | "error"
                | "complete"),
            ) = value["event"].as_str()
        {
            let mut output = self.0.lock().expect("bot logs");
            if output.generation == generation {
                if event == "score" {
                    output.score = value["scores"]
                        .as_array()
                        .map(|_| value["scores"].to_string());
                } else {
                    output.status = Some(event.into());
                }
            }
        } else {
            self.log(line.to_owned());
        }
    }
}

pub struct Process {
    child: Box<dyn TokioChildWrapper>,
    readers: Vec<JoinHandle<()>>,
}

impl Process {
    fn spawn(
        mut command: Command,
        journal: Journal,
        secret: Option<zeroize::Zeroizing<String>>,
        structured: bool,
    ) -> Result<Self> {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut command = TokioCommandWrap::from(command);
        command.wrap(KillOnDrop);
        #[cfg(unix)]
        command.wrap(process_wrap::tokio::ProcessGroup::leader());
        #[cfg(windows)]
        command.wrap(process_wrap::tokio::JobObject);
        let mut child = command.spawn()?;
        let generation = secret
            .as_ref()
            .map(|_| journal.reset_status())
            .filter(|_| structured);
        let stdout = child.stdout().take().expect("piped stdout");
        let stderr = child.stderr().take().expect("piped stderr");
        Ok(Self {
            child,
            readers: vec![
                tokio::spawn(drain(stdout, journal.clone(), secret.clone(), generation)),
                tokio::spawn(drain(stderr, journal, secret, None)),
            ],
        })
    }

    pub fn exited(&mut self) -> Result<Option<ExitStatus>> {
        Ok(self.child.try_wait()?)
    }

    pub async fn wait(&mut self) -> Result<ExitStatus> {
        let status = std::pin::Pin::from(self.child.wait()).await?;
        // The validator may observe an early exit before cleanup calls wait again.
        while let Some(reader) = self.readers.last_mut() {
            if tokio::time::timeout(Duration::from_millis(250), &mut *reader)
                .await
                .is_err()
            {
                reader.abort();
            }
            self.readers.pop();
        }
        Ok(status)
    }

    pub async fn stop(mut self) {
        let _ = self.child.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(2), self.wait()).await;
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
        for reader in &self.readers {
            reader.abort();
        }
    }
}

async fn drain(
    mut input: impl AsyncRead + Unpin,
    journal: Journal,
    secret: Option<zeroize::Zeroizing<String>>,
    generation: Option<u64>,
) {
    let mut buffer = [0u8; 2048];
    let mut line = Vec::new();
    let mut truncated = false;
    let emit = |line: &[u8]| {
        let text = String::from_utf8_lossy(line);
        if let Some(secret) = &secret {
            journal.record(&text.replace(secret.as_str(), "[redacted]"), generation);
        } else {
            journal.record(&text, generation);
        }
    };
    while let Ok(count) = input.read(&mut buffer).await {
        if count == 0 {
            break;
        }
        for byte in &buffer[..count] {
            if *byte == b'\n' {
                if truncated {
                    journal.log("[oversized output omitted]".into());
                } else {
                    emit(&line);
                }
                line.clear();
                truncated = false;
            } else if line.len() < 4096 {
                line.push(*byte);
            } else {
                truncated = true;
            }
        }
    }
    if truncated {
        journal.log("[oversized output omitted]".into());
    } else if !line.is_empty() {
        emit(&line);
    }
}

pub fn init(sdk: Sdk, path: &Path, sdk_path: Option<&Path>) -> Result<PathBuf> {
    let sdk_path = sdk_path.map(Path::canonicalize).transpose()?;
    let mut files = Vec::<(&str, String)>::new();
    let (controller, build, launch) = match sdk {
        Sdk::Node => {
            let dependency = sdk_path
                .as_ref()
                .map(|path| format!("file:{}", path.display()))
                .unwrap_or_else(|| "0.1.0".into());
            files.push((
                "package.json",
                serde_json::to_string_pretty(&serde_json::json!({
                    "name": "ptf-bot", "private": true, "type": "module",
                    "dependencies": { "@program-the-flag/node-sdk": dependency },
                }))?,
            ));
            files.push(("run.mjs", include_str!("../templates/node/run.mjs").into()));
            files.push((
                "controller.mjs",
                include_str!("../templates/node/controller.mjs").into(),
            ));
            (
                "controller.mjs",
                vec!["node", "run.mjs", "--check"],
                vec!["node", "run.mjs"],
            )
        }
        Sdk::Java => {
            let settings = match sdk_path {
                Some(path) => format!(
                    "rootProject.name = \"ptf-bot\"\nincludeBuild({})\n",
                    kotlin_path(&path)?
                ),
                None => "rootProject.name = \"ptf-bot\"\n".into(),
            };
            files.push(("settings.gradle.kts", settings));
            files.push((
                "build.gradle.kts",
                include_str!("../templates/java/build.gradle.kts").into(),
            ));
            let controller = "src/main/java/Controller.java";
            files.push((
                controller,
                include_str!("../templates/java/Controller.java").into(),
            ));
            (
                controller,
                vec![
                    if cfg!(windows) {
                        "gradle.bat"
                    } else {
                        "gradle"
                    },
                    "--no-daemon",
                    "installDist",
                ],
                vec!["java", "-cp", "build/install/ptf-bot/lib/*", "Controller"],
            )
        }
        Sdk::Rust => {
            let mut manifest = "[workspace]\n\n[package]\nname = \"ptf-bot\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\ntokio = { version = \"1\", features = [\"macros\", \"rt-multi-thread\"] }\n".to_owned();
            if let Some(path) = &sdk_path {
                let path = if path.join("sdk/rust/Cargo.toml").is_file() {
                    path.join("sdk/rust")
                } else {
                    path.clone()
                };
                manifest.push_str(&format!(
                    "program-the-flag-sdk = {{ path = {} }}\n",
                    toml::Value::String(path.to_string_lossy().into_owned())
                ));
            } else {
                manifest.push_str("program-the-flag-sdk = \"0.1.0\"\n");
            }
            files.push(("Cargo.toml", manifest));
            files.push((
                "src/main.rs",
                include_str!("../templates/rust/controller.rs").into(),
            ));
            let executable = if cfg!(windows) {
                "./target/debug/ptf-bot.exe"
            } else {
                "./target/debug/ptf-bot"
            };
            (
                "src/main.rs",
                vec!["cargo", "build", "--target-dir", "target"],
                vec![executable],
            )
        }
    };
    let manifest = Manifest {
        version: 1,
        name: "My bot".into(),
        working_directory: dot(),
        build: Some(build.into_iter().map(str::to_owned).collect()),
        launch: launch.into_iter().map(str::to_owned).collect(),
        runner_status: true,
    };
    files.push(("bot.toml", toml::to_string_pretty(&manifest)?));
    files.push((
        ".gitignore",
        "/node_modules/\n/.gradle/\n/build/\n/target/\n".into(),
    ));
    if path.exists() && (!path.is_dir() || fs::read_dir(path)?.next().is_some()) {
        return Err(err("Choose an empty directory for the bot template"));
    }
    fs::create_dir_all(path)?;
    for (name, content) in files {
        let file = path.join(name);
        fs::create_dir_all(file.parent().expect("template file parent"))?;
        use std::io::Write;
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(file)?
            .write_all(content.as_bytes())?;
    }
    Ok(path.join(controller))
}

fn kotlin_path(path: &Path) -> Result<String> {
    let path = path
        .as_os_str()
        .to_str()
        .ok_or_else(|| err("Java SDK path must be UTF-8"))?;
    Ok(serde_json::to_string(path)?.replace('$', "\\$"))
}

pub fn env_required(name: &str) -> Result<String> {
    std::env::var_os(name)
        .filter(|s| s != OsStr::new(""))
        .and_then(|value| value.into_string().ok())
        .ok_or_else(|| err(format!("Set {name} before launching the bot")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_manifest_resolves_from_another_directory() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let path = scratch.path().join("my bot");
        assert_eq!(init(Sdk::Rust, &path, None)?, path.join("src/main.rs"));
        let manifest = Bot::load(&path.join("bot.toml"))?;
        let command = manifest.command(&manifest.launch);
        assert!(Path::new(command.as_std().get_program()).starts_with(path.canonicalize()?));
        assert_eq!(
            command.as_std().get_current_dir(),
            Some(path.canonicalize()?.as_path())
        );
        assert!(init(Sdk::Rust, &path, None).is_err());
        Ok(())
    }

    #[tokio::test]
    async fn output_is_bounded_and_credentials_are_redacted() {
        let journal = Journal::default();
        let generation = journal.reset_status();
        let text = [
            "credential=secret-key\n".into(),
            "PTF_STATUS {\"version\":1,\"event\":\"ready\"}\n".into(),
            "x".repeat(15000),
            "\nend\n".into(),
        ]
        .concat();
        drain(
            text.as_bytes(),
            journal.clone(),
            Some(zeroize::Zeroizing::new("secret-key".into())),
            Some(generation),
        )
        .await;
        assert_eq!(journal.status().as_deref(), Some("ready"));
        assert_eq!(
            journal.lines(),
            ["credential=[redacted]", "[oversized output omitted]", "end"]
        );
        for n in 0..1000 {
            journal.log(n.to_string());
        }
        assert_eq!(journal.lines().len(), 400);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn cancellation_stops_build_descendants_and_preserves_spaced_arguments() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let marker = scratch.path().join("child marker");
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(r#"sh -c 'sleep 1; touch "$1"' child "$1" & printf 'started\n'; wait"#)
            .arg("parent")
            .arg(&marker);
        let journal = Journal::default();
        let process = Process::spawn(command, journal.clone(), None, false)?;
        tokio::time::timeout(Duration::from_secs(3), async {
            while journal.lines().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await?;
        process.stop().await;
        tokio::time::sleep(Duration::from_millis(1200)).await;
        assert!(!marker.exists());
        Ok(())
    }
}
