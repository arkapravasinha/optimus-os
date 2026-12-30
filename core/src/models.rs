//! Which model service answers. The owner sets this up; the AI may only ask to switch between services
//! that are already set up, because a new address would receive everything Optimus sends.
use crate::config::Model;
use crate::util::{clip, config_dir, write_atomic, Res};
use serde_json::{json, Map, Value};
use std::sync::Mutex;

/// (id, name, wire format, address, model used until the owner picks one)
const PRESETS: &[(&str, &str, &str, &str, &str)] = &[
    ("anthropic", "Anthropic", "anthropic", "https://api.anthropic.com", "claude-opus-5-6"),
    ("openai", "OpenAI", "openai-compatible", "https://api.openai.com/v1", ""),
    ("google", "Google Gemini", "openai-compatible", "https://generativelanguage.googleapis.com/v1beta/openai", ""),
    ("openrouter", "OpenRouter", "openai-compatible", "https://openrouter.ai/api/v1", ""),
    ("vercel", "Vercel AI Gateway", "openai-compatible", "https://ai-gateway.vercel.sh/v1", ""),
    ("groq", "Groq", "openai-compatible", "https://api.groq.com/openai/v1", ""),
    ("mistral", "Mistral", "openai-compatible", "https://api.mistral.ai/v1", ""),
    ("local", "On your network", "openai-compatible", "http://127.0.0.1:11434/v1", ""),
    ("custom", "Other service", "openai-compatible", "", ""),
];

struct State {
    active: String,
    saved: Map<String, Value>,
}
pub struct Models {
    base: Model,
    state: Mutex<State>,
}

pub fn has_key(name: &str) -> bool {
    config_dir().join("keys").join(name).exists()
}
fn is_local(url: &str) -> bool {
    url.starts_with("http://")
}

impl Models {
    /// Uses the settings file until the owner chooses something on the screen.
    pub fn load(base: Model) -> Models {
        let v: Value = std::fs::read(config_dir().join("models.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let state = State { active: v["active"].as_str().unwrap_or("").into(), saved: v["saved"].as_object().cloned().unwrap_or_default() };
        Models { base, state: Mutex::new(state) }
    }
    fn of(&self, st: &State, id: &str) -> Option<Model> {
        let p = PRESETS.iter().find(|p| p.0 == id)?;
        // The settings file describes a service until the owner changes it on the screen.
        if id == self.base.key && !st.saved.contains_key(id) {
            return Some(self.base.clone());
        }
        let s = &st.saved.get(id).cloned().unwrap_or_default();
        let get = |k: &str, d: &str| s[k].as_str().unwrap_or(d).to_string();
        Some(Model { kind: p.2.into(), base_url: get("base_url", p.3), name: get("model", p.4), effort: get("effort", "low"), key: id.into() })
    }
    /// A service as it is set up now, and its plain name.
    pub fn service(&self, id: &str) -> Option<(Model, &'static str)> {
        let m = self.of(&self.state.lock().unwrap(), id)?;
        Some((m, PRESETS.iter().find(|p| p.0 == id)?.1))
    }
    /// Keeps a key for speech without changing which service answers. Only for services with a fixed address.
    pub fn keep_key(&self, id: &str, key: &str) -> Res<()> {
        let (m, name) = self.service(id).ok_or("There is no such service.")?;
        if !m.base_url.starts_with("https://") {
            return Err(format!("Set up {name} in Models first."));
        }
        write_atomic(&config_dir().join("keys").join(id), key.trim().as_bytes(), 0o600)
    }
    /// Address and key for speech. The key goes only to the address it was entered for.
    pub fn speech(&self, id: &str) -> Res<(String, String)> {
        let (m, name) = self.service(id).ok_or("There is no such service.")?;
        let key = m.read_key().unwrap_or_default();
        if m.base_url.is_empty() || key.is_empty() && !is_local(&m.base_url) {
            return Err(format!("{name} has no key yet. Set it up in Models."));
        }
        Ok((m.base_url.trim_end_matches('/').into(), key))
    }
    pub fn current(&self) -> Model {
        let st = self.state.lock().unwrap();
        self.of(&st, &st.active).unwrap_or(self.base.clone())
    }
    pub fn ready(&self) -> bool {
        let m = self.current();
        !m.name.is_empty() && (has_key(&m.key) || is_local(&m.base_url))
    }
    pub fn list(&self) -> Vec<Value> {
        let st = self.state.lock().unwrap();
        let active = if st.active.is_empty() { self.base.key.clone() } else { st.active.clone() };
        PRESETS.iter().map(|p| {
            let m = self.of(&st, p.0).unwrap();
            json!({"id": p.0, "name": p.1, "base_url": m.base_url, "model": m.name, "effort": m.effort, "key": has_key(p.0), "active": p.0 == active, "anthropic": p.2 == "anthropic"})
        }).collect()
    }
    fn store(st: &State) -> Res<()> {
        write_atomic(&config_dir().join("models.json"), json!({"active": st.active, "saved": st.saved}).to_string().as_bytes(), 0o600)
    }
    /// Saves what the owner entered and starts using it.
    pub fn set(&self, id: &str, url: &str, model: &str, effort: &str, key: &str) -> Res<String> {
        let p = PRESETS.iter().find(|p| p.0 == id).ok_or("There is no such service.")?;
        let url = url.trim().trim_end_matches('/');
        crate::connect::check(id, url)?;
        if model.trim().is_empty() {
            return Err("Choose a model first.".into());
        }
        if !["low", "medium", "high"].contains(&effort) {
            return Err("Effort is low, medium or high.".into());
        }
        let mut st = self.state.lock().unwrap();
        let before = self.of(&st, id).map(|m| m.base_url).unwrap_or_default();
        // A saved key belongs to the address it was entered for.
        if key.trim().is_empty() && has_key(id) && before != url && before.split('/').nth(2) != url.split('/').nth(2) {
            return Err("The address changed, so enter the key for the new one.".into());
        }
        if key.trim().is_empty() && !has_key(id) && !is_local(url) {
            return Err(format!("{} needs an API key.", p.1));
        }
        if !key.trim().is_empty() {
            write_atomic(&config_dir().join("keys").join(id), key.trim().as_bytes(), 0o600)?;
        }
        st.saved.insert(id.into(), json!({"base_url": url, "model": model.trim(), "effort": effort}));
        st.active = id.into();
        Self::store(&st)?;
        Ok(format!("Using {} from {}.", model.trim(), p.1))
    }
    /// Switches between services that are already set up. No address or key can be changed this way.
    pub fn switch(&self, id: &str, model: &str) -> Res<(String, Value)> {
        let mut st = self.state.lock().unwrap();
        let old = self.of(&st, &st.active).unwrap_or(self.base.clone());
        let mut m = self.of(&st, id).ok_or("There is no such service.")?;
        if !has_key(id) && !is_local(&m.base_url) {
            return Err("The owner has not set up that service. They can do it in Settings, Models.".into());
        }
        if !model.is_empty() {
            m.name = model.into();
        }
        if m.name.is_empty() {
            return Err("Name the model to use.".into());
        }
        st.saved.insert(id.into(), json!({"base_url": m.base_url, "model": m.name, "effort": m.effort}));
        st.active = id.into();
        Self::store(&st)?;
        Ok((format!("Now using {}.", m.name), json!({"service": old.key, "model": old.name})))
    }
    /// Asks a service which models it offers. Also shows that the address and key work.
    pub fn offered(&self, id: &str, url: &str, key: &str) -> Res<Vec<String>> {
        let p = PRESETS.iter().find(|p| p.0 == id).ok_or("There is no such service.")?;
        let url = url.trim().trim_end_matches('/');
        crate::connect::check(id, url)?;
        let saved = { let st = self.state.lock().unwrap(); self.of(&st, id).unwrap().base_url };
        let key = match key.trim() {
            "" if saved.split('/').nth(2) == url.split('/').nth(2) => std::fs::read_to_string(config_dir().join("keys").join(id)).unwrap_or_default().trim().to_string(),
            k => k.to_string(),
        };
        let http = crate::net::agent(10, 15);
        let q = if p.2 == "anthropic" {
            http.get(&format!("{url}/v1/models?limit=100")).set("x-api-key", &key).set("anthropic-version", "2023-06-01")
        } else {
            let q = http.get(&format!("{url}/models"));
            if key.is_empty() { q } else { q.set("authorization", &format!("Bearer {key}")) }
        };
        let v: Value = match q.call() {
            Ok(r) => r.into_json().map_err(|_| "That address did not answer like a model service.")?,
            Err(ureq::Error::Status(401 | 403, _)) => return Err("The service refused this key.".into()),
            Err(ureq::Error::Status(404, _)) => return Err("This service does not list its models. Type the model's name.".into()),
            Err(ureq::Error::Status(c, _)) => return Err(format!("The service returned an error ({c}).")),
            Err(e) if crate::net::unsafe_link(&e).is_some() => return Err(crate::net::unsafe_link(&e).unwrap_or_default()),
            Err(_) => return Err("The service cannot be reached. Check the address and the network.".into()),
        };
        let mut names: Vec<String> = v["data"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str()).map(|s| clip(s.trim_start_matches("models/"), 120)).collect();
        names.sort();
        names.truncate(400);
        if names.is_empty() { Err("The service answered, but listed no models.".into()) } else { Ok(names) }
    }
}
