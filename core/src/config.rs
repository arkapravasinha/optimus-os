use crate::util::{config_dir, Res};
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Deserialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub model: Model,
    pub browser: Browser,
    pub music: Music,
    /// Per-tool rules set by the owner: "allow", "ask" or "deny".
    pub rules: HashMap<String, String>,
    pub max_steps: usize,
    pub approval_timeout_s: u64,
    /// How long "everything" lasts before the mode before it returns.
    pub everything_s: u64,
    /// Agents and scheduled tasks that may work at the same time.
    pub max_agents: usize,
}
#[derive(Deserialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Model {
    /// "anthropic" or "openai-compatible".
    pub kind: String,
    pub base_url: String,
    pub name: String,
    pub effort: String,
    /// File name under ~/.config/optimus/keys holding the API key.
    pub key: String,
}
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Browser {
    /// host:port pairs on the local network the browser may open, such as a router page.
    pub allow_private: Vec<String>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Music {
    /// Where Spotify's service is. Only changed for tests.
    pub spotify_api: String,
    pub spotify_accounts: String,
}
impl Default for Music {
    fn default() -> Self {
        Music { spotify_api: "https://api.spotify.com/v1".into(), spotify_accounts: "https://accounts.spotify.com".into() }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config { model: Model::default(), browser: Browser::default(), music: Music::default(), rules: HashMap::new(), max_steps: 60, approval_timeout_s: 300, everything_s: 3600, max_agents: 4 }
    }
}
impl Default for Model {
    fn default() -> Self {
        Model {
            kind: "anthropic".into(),
            base_url: "https://api.anthropic.com".into(),
            name: "claude-opus-5-6".into(),
            effort: "low".into(),
            key: "anthropic".into(),
        }
    }
}

impl Config {
    /// A broken config is an error, never silently replaced by defaults: it may contain "deny" rules.
    pub fn load() -> Res<Config> {
        let p = config_dir().join("config.toml");
        match std::fs::read_to_string(&p) {
            Ok(t) => Self::parse(&t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e.to_string()),
        }.map_err(|e| format!("{}: {e}", p.display()))
    }
    fn parse(t: &str) -> Res<Config> {
        let c: Config = toml::from_str(t).map_err(|e| e.to_string())?;
        for (k, v) in &c.rules {
            if !["allow", "ask", "deny"].contains(&v.as_str()) {
                return Err(format!("rule for {k} must be allow, ask or deny, not {v:?}"));
            }
            if !k.starts_with("connector:") && !crate::tools::TOOLS.iter().any(|t| t.name == k) {
                return Err(format!("rule for unknown tool {k:?}"));
            }
        }
        if c.model.kind != "anthropic" && c.model.kind != "openai-compatible" {
            return Err(format!("model.kind {:?} is not supported", c.model.kind));
        }
        if !(1..=86400).contains(&c.everything_s) {
            return Err("everything_s must be between 1 and 86400".into());
        }
        Ok(c)
    }
}
impl Model {
    pub fn read_key(&self) -> Res<String> {
        std::fs::read_to_string(config_dir().join("keys").join(&self.key))
            .map(|s| s.trim().to_string())
            .map_err(|_| "No model is set up yet. Open Settings, Models and add your key.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_empty_file_means_the_defaults() {
        let c = Config::parse("").unwrap();
        assert_eq!((c.model.kind.as_str(), c.max_agents, c.approval_timeout_s), ("anthropic", 4, 300));
    }
    #[test]
    fn mistakes_stop_the_start_and_are_never_skipped() {
        for t in ["[rules]\nfile_trash = \"denny\"", "[rules]\nfile_trsh = \"deny\"", "rulse = 1", "[model]\nkind = \"other\"", "[browser]\nallow = []", "max_steps = \"x\"", "[rules"] {
            assert!(Config::parse(t).is_err(), "{t}");
        }
        assert!(Config::parse("[rules]\nfile_trash = \"deny\"\n\"connector:notes.send\" = \"ask\"").is_ok());
    }
}
