use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const CONFIG_FILE: &str = "agents.toml";
pub const DEFAULT_REVIEW_ROUNDS: u8 = 3;
pub const MAX_REVIEW_ROUNDS: u8 = 10;
pub const MAX_WORKERS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Lead,
    Worker,
    Reviewer,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Role::Lead => "Lead",
            Role::Worker => "Worker",
            Role::Reviewer => "Reviewer",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentDef {
    pub id: String,
    pub name: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_flag: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<Role>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub builtin: bool,
}

impl AgentDef {
    fn builtin(id: &str, name: &str, command: &str, prompt_flag: Option<&str>) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            command: command.to_owned(),
            args: Vec::new(),
            prompt_flag: prompt_flag.map(str::to_owned),
            roles: Vec::new(),
            builtin: true,
        }
    }

    pub fn can(&self, role: Role) -> bool {
        self.roles.is_empty() || self.roles.contains(&role)
    }

    pub fn argv(&self, prompt: &str) -> Vec<String> {
        let mut argv = vec![self.command.clone()];
        argv.extend(self.args.iter().cloned());
        let prompt = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
        if !prompt.is_empty() {
            if let Some(flag) = &self.prompt_flag {
                argv.push(flag.clone());
            }
            argv.push(prompt);
        }
        argv
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamDef {
    pub name: String,
    pub lead: String,
    pub workers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<String>,
    #[serde(default = "default_rounds")]
    pub review_rounds: u8,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub builtin: bool,
}

fn default_rounds() -> u8 {
    DEFAULT_REVIEW_ROUNDS
}

#[derive(Debug, Default, Deserialize)]
struct ConfigFile {
    #[serde(default, rename = "agent")]
    agents: Vec<AgentDef>,
    #[serde(default, rename = "team")]
    teams: Vec<TeamDef>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub agents: Vec<AgentDef>,
    pub teams: Vec<TeamDef>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            agents: builtin_agents(),
            teams: builtin_teams(),
        }
    }
}

pub fn builtin_agents() -> Vec<AgentDef> {
    vec![
        AgentDef::builtin("claude", "Claude Code", "claude", None),
        AgentDef::builtin("codex", "Codex", "codex", None),
        AgentDef::builtin("gemini", "Gemini CLI", "gemini", Some("-i")),
    ]
}

pub fn builtin_teams() -> Vec<TeamDef> {
    vec![
        TeamDef {
            name: "Claude team".to_owned(),
            lead: "claude".to_owned(),
            workers: vec!["claude".to_owned(), "claude".to_owned()],
            reviewer: Some("claude".to_owned()),
            review_rounds: DEFAULT_REVIEW_ROUNDS,
            builtin: true,
        },
        TeamDef {
            name: "Claude and Codex".to_owned(),
            lead: "claude".to_owned(),
            workers: vec!["codex".to_owned(), "claude".to_owned()],
            reviewer: Some("codex".to_owned()),
            review_rounds: DEFAULT_REVIEW_ROUNDS,
            builtin: true,
        },
    ]
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl Config {
    pub fn parse(text: &str) -> (Config, Vec<String>) {
        let mut problems = Vec::new();
        let file: ConfigFile = match toml::from_str(text) {
            Ok(file) => file,
            Err(err) => {
                problems.push(format!("{CONFIG_FILE}: {}", err.message()));
                return (Config::default(), problems);
            }
        };
        let mut config = Config::default();
        let mut seen = HashSet::new();
        for mut agent in file.agents {
            agent.builtin = false;
            if !valid_id(&agent.id) {
                problems.push(format!(
                    "Agent id '{}' may only use letters, digits, - and _",
                    agent.id
                ));
                continue;
            }
            if agent.command.trim().is_empty() {
                problems.push(format!("Agent '{}' has no command", agent.id));
                continue;
            }
            if !seen.insert(agent.id.clone()) {
                problems.push(format!("Agent '{}' is listed twice", agent.id));
                continue;
            }
            if agent.name.trim().is_empty() {
                agent.name = agent.id.clone();
            }
            match config.agents.iter_mut().find(|a| a.id == agent.id) {
                Some(existing) => *existing = agent,
                None => config.agents.push(agent),
            }
        }
        let mut team_names = HashSet::new();
        for mut team in file.teams {
            team.builtin = false;
            let unknown: Vec<&str> = std::iter::once(team.lead.as_str())
                .chain(team.workers.iter().map(String::as_str))
                .chain(team.reviewer.as_deref())
                .filter(|id| config.agent(id).is_none())
                .collect();
            if !unknown.is_empty() {
                problems.push(format!(
                    "Team '{}' uses unknown agents: {}",
                    team.name,
                    unknown.join(", ")
                ));
                continue;
            }
            if team.workers.is_empty() {
                problems.push(format!("Team '{}' has no workers", team.name));
                continue;
            }
            if !team_names.insert(team.name.clone()) {
                problems.push(format!("Team '{}' is listed twice", team.name));
                continue;
            }
            team.workers.truncate(MAX_WORKERS);
            team.review_rounds = team.review_rounds.clamp(1, MAX_REVIEW_ROUNDS);
            config.teams.retain(|t| t.name != team.name);
            config.teams.push(team);
        }
        (config, problems)
    }

    pub fn load(dir: &Path) -> (Config, Vec<String>) {
        match std::fs::read_to_string(dir.join(CONFIG_FILE)) {
            Ok(text) => Config::parse(&text),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => (Config::default(), vec![]),
            Err(err) => (
                Config::default(),
                vec![format!("Can't read {CONFIG_FILE}: {err}")],
            ),
        }
    }

    pub fn agent(&self, id: &str) -> Option<&AgentDef> {
        self.agents.iter().find(|a| a.id == id)
    }

    pub fn team(&self, name: &str) -> Option<&TeamDef> {
        self.teams.iter().find(|t| t.name == name)
    }

    pub fn agents_for(&self, role: Role) -> impl Iterator<Item = &AgentDef> {
        self.agents.iter().filter(move |a| a.can(role))
    }
}

pub fn team_toml(team: &TeamDef) -> String {
    let quote = |s: &str| toml::Value::String(s.to_owned()).to_string();
    let workers: Vec<String> = team.workers.iter().map(|w| quote(w)).collect();
    let mut out = format!(
        "\n[[team]]\nname = {}\nlead = {}\nworkers = [{}]\n",
        quote(&team.name),
        quote(&team.lead),
        workers.join(", ")
    );
    if let Some(reviewer) = &team.reviewer {
        out.push_str(&format!("reviewer = {}\n", quote(reviewer)));
    }
    out.push_str(&format!("review_rounds = {}\n", team.review_rounds));
    out
}

pub fn save_team(dir: &Path, team: &TeamDef) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Can't create {}: {e}", dir.display()))?;
    let path = dir.join(CONFIG_FILE);
    let mut text = std::fs::read_to_string(&path).unwrap_or_default();
    let (existing, _) = Config::parse(&text);
    if existing
        .teams
        .iter()
        .any(|t| !t.builtin && t.name == team.name)
    {
        return Err(format!("A team named '{}' already exists", team.name));
    }
    if text.is_empty() {
        text.push_str(SAMPLE_HEADER);
    }
    text.push_str(&team_toml(team));
    std::fs::write(&path, text).map_err(|e| format!("Can't write {}: {e}", path.display()))
}

pub const SAMPLE_HEADER: &str = "# Hive agents and teams. Built in: claude, codex, gemini.
#
# [[agent]]
# id = \"aider\"
# name = \"Aider\"
# command = \"aider\"
# args = [\"--yes-always\"]
# prompt_flag = \"--message\"
# roles = [\"worker\"]
";

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
