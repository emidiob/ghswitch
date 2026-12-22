//! Gli agenti AI installati su questo computer, e la riga da mettere nella loro configurazione perché
//! usino ghswitch (vedi `mcp`). Dei loro file si tocca solo la voce `ghswitch`.

use crate::lang::tr;
use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

const NAME: &str = "ghswitch";

struct Agent {
    id: &'static str,
    name: &'static str,
    /// Il file di configurazione, dalla cartella dell'utente.
    file: &'static str,
}

const AGENTS: [Agent; 3] = [
    Agent {
        id: "claude",
        name: "Claude",
        file: if cfg!(windows) {
            "AppData/Roaming/Claude/claude_desktop_config.json"
        } else if cfg!(target_os = "macos") {
            "Library/Application Support/Claude/claude_desktop_config.json"
        } else {
            ".config/Claude/claude_desktop_config.json"
        },
    },
    Agent {
        id: "claude-code",
        name: "Claude Code",
        file: ".claude.json",
    },
    Agent {
        id: "codex",
        name: "Codex",
        file: ".codex/config.toml",
    },
];

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct AgentView {
    pub id: &'static str,
    pub name: &'static str,
    /// `on`, `off`, oppure `old`: c'è, ma punta a un altro eseguibile.
    pub state: &'static str,
}

impl Agent {
    fn is_toml(&self) -> bool {
        self.file.ends_with(".toml")
    }

    /// La voce che c'è adesso: programma e argomenti.
    fn entry(&self, home: &Path) -> Option<(String, Vec<String>)> {
        let text = std::fs::read_to_string(home.join(self.file)).ok()?;
        let entry = if self.is_toml() {
            let all: toml::Table = text.parse().ok()?;
            serde_json::to_value(all.get("mcp_servers")?.get(NAME)?).ok()?
        } else {
            let all: Value = serde_json::from_str(&text).ok()?;
            all.get("mcpServers")?.get(NAME)?.clone()
        };
        let args = entry["args"].as_array().into_iter().flatten();
        Some((
            entry["command"].as_str().unwrap_or_default().to_string(),
            args.filter_map(|a| Some(a.as_str()?.to_string())).collect(),
        ))
    }
}

/// Gli agenti che su questo computer sono già stati usati.
pub fn list(home: &Path, exe: &Path) -> Vec<AgentView> {
    AGENTS
        .iter()
        // Un file nella home c'è solo se l'agente è stato aperto; per gli altri basta la loro cartella.
        .filter(|a| {
            let file = home.join(a.file);
            file.exists() || file.parent().is_some_and(|d| d != home && d.is_dir())
        })
        .map(|a| AgentView {
            id: a.id,
            name: a.name,
            state: match a.entry(home) {
                None => "off",
                Some((command, args)) if Path::new(&command) == exe && args == ["mcp"] => "on",
                Some(_) => "old",
            },
        })
        .collect()
}

/// La voce da incollare nella configurazione di un altro agente.
pub fn example(exe: &Path) -> String {
    let all =
        json!({ "mcpServers": { NAME: { "command": exe.to_string_lossy(), "args": ["mcp"] } } });
    serde_json::to_string_pretty(&all).unwrap_or_default()
}

/// Collega l'agente a `exe`, o con `None` lo scollega.
pub fn connect(home: &Path, id: &str, exe: Option<&Path>) -> Result<()> {
    let Some(agent) = AGENTS.iter().find(|a| a.id == id) else {
        bail!("{}", tr!("Non conosco questo agente."));
    };
    // Un file che è un collegamento (dotfiles) resta tale: si cambia quello vero.
    let file = home.join(agent.file);
    let file = file.canonicalize().unwrap_or(file);
    let unreadable = || {
        tr!(
            "Non riesco a leggere {}, quindi non l'ho toccato.",
            file.display()
        )
    };
    let old = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(unreadable),
    };
    let new = if agent.is_toml() {
        edit_toml(&old, exe)
    } else {
        edit_json(&old, exe, agent.id == "claude-code")
    }
    .with_context(unreadable)?;
    if new == old {
        return Ok(());
    }
    replace(&file, &old, &new)
}

fn edit_json(old: &str, exe: Option<&Path>, with_type: bool) -> Result<String> {
    let mut all: Map<String, Value> = if old.trim().is_empty() {
        Map::new()
    } else {
        serde_json::from_str(old)?
    };
    let servers = all
        .entry("mcpServers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .context("mcpServers")?;
    match exe {
        Some(exe) => {
            let mut entry = Map::new();
            if with_type {
                entry.insert("type".into(), "stdio".into());
            }
            entry.insert("command".into(), exe.to_string_lossy().into());
            entry.insert("args".into(), json!(["mcp"]));
            servers.insert(NAME.into(), entry.into());
        }
        None => {
            servers.shift_remove(NAME);
        }
    }
    Ok(serde_json::to_string_pretty(&all)? + "\n")
}

/// Cambia solo il testo della propria sezione: commenti e ordine del resto non si toccano.
fn edit_toml(old: &str, exe: Option<&Path>) -> Result<String> {
    let before: toml::Table = old.parse()?;
    let mut ours = false;
    let mut new = String::new();
    for line in old.split_inclusive('\n') {
        if line.trim_start().starts_with('[') {
            let header: String = line.chars().filter(|c| !" \t\"'".contains(*c)).collect();
            ours = header.starts_with("[mcp_servers.ghswitch]")
                || header.starts_with("[mcp_servers.ghswitch.");
        }
        if !ours {
            new.push_str(line);
        }
    }
    if new != old && !new.trim().is_empty() {
        new.truncate(new.trim_end().len());
        new.push('\n');
    }
    if let Some(exe) = exe {
        let command = toml::Value::String(exe.to_string_lossy().into_owned());
        let text = new.trim_end();
        let gap = if text.is_empty() { "" } else { "\n\n" };
        new = format!("{text}{gap}[mcp_servers.{NAME}]\ncommand = {command}\nargs = [\"mcp\"]\n");
    }
    // Scritto in un modo che non riconosco (per esempio tutto su una riga): meglio non toccarlo.
    let rest = |mut all: toml::Table| {
        if let Some(servers) = all.get_mut("mcp_servers").and_then(|v| v.as_table_mut()) {
            servers.remove(NAME);
            if servers.is_empty() {
                all.remove("mcp_servers");
            }
        }
        all
    };
    let after: toml::Table = new.parse()?;
    let there = after.get("mcp_servers").and_then(|v| v.get(NAME)).is_some();
    if there != exe.is_some() || rest(after) != rest(before) {
        bail!("mcp_servers.{NAME}");
    }
    Ok(new)
}

/// Sostituisce il file in un colpo solo, con gli stessi permessi, se nel frattempo nessuno l'ha cambiato.
fn replace(file: &Path, old: &str, new: &str) -> Result<()> {
    let failed = || tr!("Non riesco a scrivere {}", file.display());
    let mut temp = file.as_os_str().to_owned();
    temp.push(".ghswitch");
    let temp = PathBuf::from(temp);
    let written = (|| -> Result<()> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let exists = file.exists();
        if exists {
            std::fs::copy(file, &temp)?; // porta con sé i permessi
        }
        std::fs::write(&temp, new)?;
        if exists && std::fs::read_to_string(file)? != old {
            bail!("{}", tr!("Nel frattempo il file è cambiato: riprova."));
        }
        Ok(std::fs::rename(&temp, file)?)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written.with_context(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(home: &Path, exe: &Path, id: &str) -> &'static str {
        list(home, exe).iter().find(|a| a.id == id).unwrap().state
    }

    #[test]
    fn connects_and_disconnects_without_touching_the_rest() {
        let d = tempfile::tempdir().unwrap();
        let (home, exe) = (d.path(), Path::new("/App \"x\"/ghswitch"));
        assert!(list(home, exe).is_empty());
        let json = "{\n  \"z\": 1,\n  \"mcpServers\": {\n    \"altro\": {\n      \"command\": \"x\"\n    }\n  },\n  \"a\": 1.5\n}\n";
        let toml = "# mio\nmodel = \"m\"\n\n[mcp_servers.altro]\ncommand = \"x\" # resta\n";
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        for (id, file, text) in [
            ("claude-code", ".claude.json", json),
            ("codex", ".codex/config.toml", toml),
        ] {
            let file = home.join(file);
            std::fs::write(&file, text).unwrap();
            assert_eq!(state(home, exe, id), "off");
            connect(home, id, Some(Path::new("/vecchio"))).unwrap();
            assert_eq!(state(home, exe, id), "old");
            connect(home, id, Some(exe)).unwrap();
            connect(home, id, Some(exe)).unwrap();
            assert_eq!(state(home, exe, id), "on");
            connect(home, id, None).unwrap();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        }
        assert_eq!(std::fs::read_dir(home).unwrap().count(), 2, "file rimasti");
    }

    #[test]
    fn a_file_it_cannot_read_stays_as_it_is() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(".codex")).unwrap();
        for (id, file, text) in [
            ("claude-code", ".claude.json", "{ rotto"),
            (
                "codex",
                ".codex/config.toml",
                "mcp_servers = { ghswitch = { command = \"x\" } }\n",
            ),
        ] {
            let file = d.path().join(file);
            std::fs::write(&file, text).unwrap();
            assert!(connect(d.path(), id, Some(Path::new("/x"))).is_err());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        }
    }
}
