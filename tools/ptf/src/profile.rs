use crate::{Result, err};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, env, fs, io::Write, path::PathBuf};

#[derive(Serialize, Deserialize)]
pub struct Profile {
    pub server: String,
    pub email: String,
    pub team: Option<String>,
    pub bot: Option<PathBuf>,
}

impl Profile {
    pub fn new(server: String) -> Self {
        Self {
            server,
            email: String::new(),
            team: None,
            bot: None,
        }
    }

    pub fn set_team_name(&mut self, name: &str) {
        let name = name.trim();
        self.team = (!name.is_empty()).then(|| name.to_owned());
    }
}

#[derive(Serialize, Deserialize)]
pub struct Settings {
    pub active: String,
    pub profiles: BTreeMap<String, Profile>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            active: "Hosted game".into(),
            profiles: BTreeMap::from([(
                "Hosted game".into(),
                Profile::new("https://programtheflag.dev".into()),
            )]),
        }
    }
}

fn config_path() -> Result<PathBuf> {
    let directory = if let Some(path) = env::var_os("PTF_CONFIG_DIR") {
        PathBuf::from(path)
    } else if cfg!(windows) {
        PathBuf::from(env::var_os("APPDATA").ok_or_else(|| err("APPDATA is unset"))?)
            .join("Program the Flag")
    } else {
        let home = || {
            env::var_os("HOME")
                .map(PathBuf::from)
                .ok_or_else(|| err("HOME is unset"))
        };
        if cfg!(target_os = "macos") {
            home()?.join("Library/Application Support/Program the Flag")
        } else {
            let config = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
            config
                .unwrap_or(home()?.join(".config"))
                .join("program-the-flag")
        }
    };
    Ok(directory.join("profiles.json"))
}

impl Settings {
    pub fn load() -> Result<Self> {
        match fs::read(config_path()?) {
            Ok(bytes) => {
                let config: Self = serde_json::from_slice(&bytes)?;
                if !config.profiles.contains_key(&config.active) {
                    return Err(err("The active profile does not exist"));
                }
                Ok(config)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn save(&self) -> Result<()> {
        let path = config_path()?;
        let directory = path.parent().expect("profiles path parent");
        fs::create_dir_all(directory)?;
        let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
        temporary.write_all(&serde_json::to_vec_pretty(self)?)?;
        temporary.persist(path)?;
        Ok(())
    }

    pub fn current(&self) -> &Profile {
        &self.profiles[&self.active]
    }

    pub fn current_mut(&mut self) -> &mut Profile {
        self.profiles.get_mut(&self.active).expect("active profile")
    }
}

pub fn entry(origin: &str, account: &str, kind: &str) -> keyring::Result<keyring::Entry> {
    // A JSON tuple prevents collisions between origin, account and resource ID.
    let key = serde_json::json!([origin, account.trim().to_lowercase(), kind]).to_string();
    keyring::Entry::new("Program the Flag CLI", &key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_round_trip_preserves_explicit_names_and_clearing() {
        let mut settings = Settings::default();
        assert_eq!(settings.current().team, None);
        for (input, expected) in [
            ("  Player  ", Some("Player")),
            ("", None),
            ("Night Owls", Some("Night Owls")),
            ("   ", None),
        ] {
            settings.current_mut().set_team_name(input);
            let saved = serde_json::to_vec(&settings).unwrap();
            settings = serde_json::from_slice(&saved).unwrap();
            assert_eq!(settings.current().team.as_deref(), expected);
        }
    }
}
