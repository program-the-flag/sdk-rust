//! Command-line sign-in and tournament entry share the TUI profile and event grants.
use crate::{Result, bot::Connection, err, profile};
use program_the_flag_sdk::player::{PlayerClient, PlayerError};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

pub(crate) fn name_hint(mut error: PlayerError, hint: &str) -> PlayerError {
    if let PlayerError::Api { code, message, .. } = &mut error
        && code == "team_name_taken"
    {
        message.push(' ');
        message.push_str(hint);
    }
    error
}

#[derive(clap::Args)]
pub(crate) struct Enter {
    /// Tournament ID from the invitation page.
    id: String,
    /// Name for first registration. Required if the profile has no default.
    #[arg(long)]
    team: Option<String>,
    /// Store the reusable grant in an owner-only file instead of the OS keyring.
    #[arg(long)]
    credential_file: Option<PathBuf>,
    /// Revoke the previous team key and issue a new one.
    #[arg(long, conflicts_with = "supplied")]
    replace: bool,
    /// Use the team key in PTF_CREDENTIAL.
    #[arg(long)]
    supplied: bool,
}

pub(crate) async fn account() -> Result<(PlayerClient, String, Option<String>)> {
    let settings = profile::Settings::load()?;
    let profile = settings.current();
    let api =
        PlayerClient::new(&env::var("PTF_SERVER_URL").unwrap_or_else(|_| profile.server.clone()))?;
    let mut email = env::var("PTF_EMAIL").unwrap_or_else(|_| profile.email.clone());
    if api.account().await?["signedIn"] == true {
        return Ok((api, email, profile.team.clone()));
    }
    if let Ok(password) = env::var("PTF_PASSWORD") {
        api.login(&email, &password).await?;
    } else {
        if !email.is_empty()
            && let Ok(entry) = profile::entry(&api.origin(), &email, "account")
            && let Ok(session) = entry.get_password()
        {
            api.import_session(Some(&session))?;
            if api.account().await?["signedIn"] == true {
                return Ok((api, email, profile.team.clone()));
            }
            api.import_session(None)?;
        }
        eprintln!("Server {}", api.origin());
        let signup = prompt("Sign in [Enter] or create an account [signup]: ", false)? == "signup";
        email = prompt("Email: ", false)?;
        let password = Zeroizing::new(prompt("Password: ", true)?);
        if signup {
            api.signup(&email, &password, &prompt("Beta key: ", true)?)
                .await?;
        } else {
            api.login(&email, &password).await?;
        }
    }
    Ok((api, email, profile.team.clone()))
}

fn prompt(label: &str, secret: bool) -> Result<String> {
    eprint!("{label}");
    io::stderr().flush()?;
    if secret && io::stdin().is_terminal() {
        return Ok(rpassword::read_password()?);
    }
    let mut line = String::new();
    if io::stdin().read_line(&mut line)? == 0 {
        return Err(err(
            "Sign in using the player menu or set PTF_EMAIL and PTF_PASSWORD.",
        ));
    }
    Ok(line.trim_end_matches(['\r', '\n']).into())
}

fn read_file(path: &Path) -> Result<Option<String>> {
    let file = match fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if file.metadata()?.permissions().mode() & 0o077 != 0 {
            return Err(err(
                "Restrict the credential file to its owner (chmod 600).",
            ));
        }
    }
    use std::io::Read;
    let mut s = String::new();
    file.take(16384).read_to_string(&mut s)?;
    Ok(Some(s))
}

impl Enter {
    pub(crate) async fn connection(self) -> Result<Connection> {
        let (api, email, default_team) = account().await?;
        let event_grant = match env::var("PTF_EVENT_PASSWORD") {
            Ok(p) => Some(
                api.unlock_tournament(&self.id, &p).await?["grant"]
                    .as_str()
                    .ok_or("Missing event grant")?
                    .to_owned(),
            ),
            Err(_) => None,
        };
        let detail = api.tournament(&self.id, event_grant.as_deref()).await?;
        let team = if detail["myTeam"].is_null() {
            let name = self.team.as_deref().or(default_team.as_deref())
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .ok_or("Choose a tournament team name with --team \"New name\" or set a default in Profiles.")?;
            api.enter_event_with_grant(&self.id, name, event_grant.as_deref())
                .await
                .map_err(|error| name_hint(error, "Retry with --team \"New name\"."))?["myTeam"]
                .clone()
        } else {
            detail["myTeam"].clone()
        };
        let id = team["id"].as_str().ok_or("Missing team id")?;
        let name = team["name"]
            .as_str()
            .ok_or("Missing registered team name")?;
        let target = format!("/ws/v2/tournaments/{}/controller", self.id);
        let kind = format!("event:{}", self.id);
        let key = || profile::entry(&api.origin(), &email, &kind);
        let grant = if self.supplied {
            json!({"credential":crate::bot::env_required("PTF_CREDENTIAL")?})
        } else {
            let file = self.credential_file.as_deref();
            #[cfg(not(unix))]
            if file.is_some() {
                return Err(err("Use the OS keyring or --supplied on this platform."));
            }
            let saved = match file {
                Some(path) => read_file(path)?,
                None => match key()?.get_password() {
                    Ok(v) => Some(v),
                    Err(keyring::Error::NoEntry) => None,
                    Err(_) => {
                        return Err(err(
                            "Keyring unavailable. Select --credential-file or --supplied.",
                        ));
                    }
                },
            };
            let existing = saved
                .as_deref()
                .map(serde_json::from_str::<Value>)
                .transpose()?;
            if let Some(g) = &existing
                && (g["teamId"] != id
                    || g["controllerWebsocketPath"] != target
                    || (file.is_some() && g["origin"] != api.origin()))
            {
                return Err(err(
                    "Saved credential belongs to a different team, tournament or server.",
                ));
            }
            if let Some(g) = existing.filter(|_| !self.replace) {
                g
            } else {
                // Check the destination before consuming a single-issue grant.
                let pending = file
                    .map(|path| {
                        let parent = path
                            .parent()
                            .filter(|p| !p.as_os_str().is_empty())
                            .unwrap_or(Path::new("."));
                        tempfile::NamedTempFile::new_in(parent)
                    })
                    .transpose()?;
                let mut g = match api.tournament_credential(&self.id, self.replace).await {
                    Err(PlayerError::Api { code, .. }) if code == "credential_already_issued" => {
                        return Err(err(
                            "A key already exists. Supply the saved key with PTF_CREDENTIAL and --supplied, or use --replace to revoke it.",
                        ));
                    }
                    result => result?,
                };
                g["origin"] = json!(api.origin());
                let secret = Zeroizing::new(serde_json::to_string(&g)?);
                if let (Some(path), Some(mut tmp)) = (file, pending) {
                    tmp.write_all(secret.as_bytes())?;
                    tmp.as_file().sync_all()?;
                    if saved.is_some() {
                        tmp.persist(path)?;
                    } else {
                        tmp.persist_noclobber(path)?;
                    }
                } else {
                    key()?.set_password(&secret)?;
                }
                g
            }
        };
        println!("Tournament: {}/tournaments/{}", api.origin(), self.id);
        Ok(Connection {
            url: api.websocket_url(&target)?,
            credential: Zeroizing::new(
                grant["credential"]
                    .as_str()
                    .ok_or("Missing team credential")?
                    .into(),
            ),
            team_id: id.into(),
            role: "tournament",
            team_name: name.into(),
        })
    }
}
