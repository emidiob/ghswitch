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
    /// I file di configurazione. Claude ne ha due: la chat e Claude Code.
    files: &'static [Config],
}

struct Config {
    /// Dalla cartella dell'utente.
    file: &'static str,
    format: Format,
    /// La voce che contiene i server.
    key: &'static str,
    /// Cosa vuole l'agente oltre a programma e argomenti.
    extra: &'static [(&'static str, &'static str)],
}

#[derive(PartialEq)]
enum Format {
    Json,
    Toml,
    Yaml,
}

const CLAUDE_CODE: &str = ".claude.json";
const CLAUDE_CHAT: &str = if cfg!(windows) {
    "AppData/Roaming/Claude/claude_desktop_config.json"
} else if cfg!(target_os = "macos") {
    "Library/Application Support/Claude/claude_desktop_config.json"
} else {
    ".config/Claude/claude_desktop_config.json"
};
const CODEX: &str = ".codex/config.toml";
const MUSE: &str = ".config/muse/settings.json";
const HERMES: &str = if cfg!(windows) {
    "AppData/Local/hermes/config.yaml"
} else {
    ".hermes/config.yaml"
};

const AGENTS: [Agent; 4] = [
    Agent {
        id: "claude",
        name: "Claude",
        files: &[
            Config {
                file: CLAUDE_CHAT,
                format: Format::Json,
                key: "mcpServers",
                extra: &[],
            },
            Config {
                file: CLAUDE_CODE,
                format: Format::Json,
                key: "mcpServers",
                extra: &[("type", "stdio")],
            },
        ],
    },
    // L'app di ChatGPT e Codex leggono lo stesso file.
    Agent {
        id: "codex",
        name: "Codex",
        files: &[Config {
            file: CODEX,
            format: Format::Toml,
            key: "mcp_servers",
            extra: &[],
        }],
    },
    Agent {
        id: "muse",
        name: "Muse Code",
        files: &[Config {
            file: MUSE,
            format: Format::Json,
            key: "mcp_servers",
            // `optional`: se ghswitch non parte, Muse lavora lo stesso.
            extra: &[("transport", "stdio"), ("mode", "optional")],
        }],
    },
    Agent {
        id: "hermes",
        name: "Hermes",
        files: &[Config {
            file: HERMES,
            format: Format::Yaml,
            key: "mcp_servers",
            extra: &[],
        }],
    },
];

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct AgentView {
    pub id: &'static str,
    pub name: &'static str,
    /// `on`, `off`, `old` (c'è, ma punta a un altro eseguibile) o `missing` (mai usato su questo computer).
    pub state: &'static str,
}

impl Agent {
    /// I file dei programmi già usati su questo computer.
    fn present(&self, home: &Path) -> Vec<&'static Config> {
        let used = |c: &&Config| {
            let file = home.join(c.file);
            // Un file nella home c'è solo se l'agente è stato aperto; per gli altri basta la loro cartella.
            file.exists() || file.parent().is_some_and(|d| d != home && d.is_dir())
        };
        self.files.iter().filter(used).collect()
    }
}

/// La voce che c'è adesso in un file: programma e argomenti.
fn entry(home: &Path, config: &Config) -> Option<(String, Vec<String>)> {
    let text = std::fs::read_to_string(home.join(config.file)).ok()?;
    let all: Value = match config.format {
        Format::Json => serde_json::from_str(&text).ok()?,
        Format::Toml => serde_json::to_value(text.parse::<toml::Table>().ok()?).ok()?,
        Format::Yaml => serde_yaml_ng::from_str(&text).ok()?,
    };
    let entry = all.get(config.key)?.get(NAME)?;
    let args = entry["args"].as_array().into_iter().flatten();
    Some((
        entry["command"].as_str().unwrap_or_default().to_string(),
        args.filter_map(|a| Some(a.as_str()?.to_string())).collect(),
    ))
}

/// Gli agenti che ghswitch sa collegare, e a che punto sono.
pub fn list(home: &Path, exe: &Path) -> Vec<AgentView> {
    AGENTS
        .iter()
        .map(|a| {
            let entries: Vec<_> = a.present(home).iter().map(|c| entry(home, c)).collect();
            let current = |(command, args): &(String, Vec<String>)| {
                Path::new(command) == exe && args == &["mcp"]
            };
            let state = if entries.is_empty() {
                "missing"
            } else if entries.iter().flatten().any(|e| !current(e)) {
                "old"
            } else if entries.contains(&None) {
                "off" // anche se manca in uno solo: «Collega» completa
            } else {
                "on"
            };
            AgentView {
                id: a.id,
                name: a.name,
                state,
            }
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
    for config in agent.present(home) {
        connect_file(home, config, exe)?;
    }
    Ok(())
}

fn connect_file(home: &Path, config: &Config, exe: Option<&Path>) -> Result<()> {
    // Un file che è un collegamento (dotfiles) resta tale: si cambia quello vero.
    let file = home.join(config.file);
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
    let new = match config.format {
        Format::Json => edit_json(&old, exe, config),
        Format::Toml => edit_toml(&old, exe),
        Format::Yaml => edit_yaml(&old, exe, config.key),
    }
    .with_context(unreadable)?;
    if new == old {
        return Ok(());
    }
    replace(&file, &old, &new)
}

fn edit_json(old: &str, exe: Option<&Path>, config: &Config) -> Result<String> {
    let mut all: Map<String, Value> = if old.trim().is_empty() {
        let mut new = Map::new();
        if config.file == MUSE {
            new.insert("schema_version".into(), 1.into()); // senza, Muse non parte
        }
        new
    } else {
        serde_json::from_str(old)?
    };
    let servers = all
        .entry(config.key)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .context(config.key)?;
    match exe {
        Some(exe) => {
            let mut entry = Map::new();
            for (key, value) in config.extra {
                entry.insert((*key).into(), (*value).into());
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

/// Come `edit_toml`: si toccano solo le proprie righe, e se il risultato non torna non si scrive.
fn edit_yaml(old: &str, exe: Option<&Path>, key: &str) -> Result<String> {
    use serde_yaml_ng::{Mapping, Value};
    let read = |text: &str| -> Result<Mapping> {
        match serde_yaml_ng::from_str(text)? {
            Value::Null => Ok(Mapping::new()),
            Value::Mapping(m) => Ok(m),
            _ => bail!("{key}"),
        }
    };
    let before = read(old)?;
    let mut lines: Vec<String> = old.lines().map(str::to_string).collect();
    let indent = |l: &str| l.len() - l.trim_start().len();
    let blank = |l: &str| l.trim().is_empty() || l.trim_start().starts_with('#');

    let head = lines.iter().position(|l| {
        l.strip_prefix(key).is_some_and(|rest| {
            let value = rest
                .strip_prefix(':')
                .map(|v| v.split(" #").next().unwrap_or(v));
            value.is_some_and(|v| matches!(v.trim(), "" | "{}" | "null" | "~"))
        })
    });
    let head = match (head, exe) {
        (Some(i), _) => i,
        (None, None) => return Ok(old.to_string()),
        (None, Some(_)) => {
            lines.push(format!("{key}:"));
            lines.len() - 1
        }
    };
    let end = |lines: &[String], from: usize, depth: usize| {
        let next = lines[from..]
            .iter()
            .position(|l| !blank(l) && indent(l) <= depth);
        next.map_or(lines.len(), |n| from + n)
    };
    let first = |lines: &[String]| {
        let stop = end(lines, head + 1, 0);
        (head + 1..stop).find(|i| !blank(&lines[*i]))
    };
    let depth = first(&lines).map_or(2, |i| indent(&lines[i]));
    let stop = end(&lines, head + 1, 0);
    let ours = |l: &String| {
        indent(l) == depth
            && l.trim_start()
                .replace(['"', '\''], "")
                .starts_with("ghswitch:")
    };
    if let Some(at) = (head + 1..stop).find(|i| ours(&lines[*i])) {
        let mut to = end(&lines, at + 1, depth);
        // I commenti e gli spazi prima della voce dopo sono suoi.
        while to > at + 1 && blank(&lines[to - 1]) {
            to -= 1;
        }
        lines.drain(at..to);
    }
    if let Some(exe) = exe {
        lines[head] = format!("{key}:");
        let pad = " ".repeat(depth);
        let command = serde_json::to_string(&exe.to_string_lossy())?; // valida anche in YAML
        let entry = [
            format!("{pad}{NAME}:"),
            format!("{pad}  command: {command}"),
            format!("{pad}  args: [\"mcp\"]"),
        ];
        lines.splice(head + 1..head + 1, entry);
    } else if first(&lines).is_none() {
        lines.remove(head);
    }
    let mut new = lines.join("\n");
    if !new.is_empty() {
        new.push('\n');
    }

    let after = read(&new)?;
    let there = after.get(key).and_then(|v| v.get(NAME)).is_some();
    let rest = |mut all: Mapping| {
        if let Some(servers) = all.get_mut(key).and_then(|v| v.as_mapping_mut()) {
            servers.remove(NAME);
        }
        let empty = |v: &Value| v.is_null() || v.as_mapping().is_some_and(|m| m.is_empty());
        if all.get(key).is_some_and(empty) {
            all.remove(key);
        }
        all
    };
    if there != exe.is_some() || rest(after) != rest(before) {
        bail!("{key}.{NAME}");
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
        assert!(list(home, exe).iter().all(|a| a.state == "missing"));
        let json = "{\n  \"z\": 1,\n  \"mcpServers\": {\n    \"altro\": {\n      \"command\": \"x\"\n    }\n  },\n  \"a\": 1.5\n}\n";
        let toml = "# mio\nmodel = \"m\"\n\n[mcp_servers.altro]\ncommand = \"x\" # resta\n";
        let muse = "{\n  \"schema_version\": 1,\n  \"mcp_servers\": {}\n}\n";
        let yaml = "# mio\nmodel: m\nmcp_servers:\n    # uno\n    altro:\n        command: x # resta\n\n# due\nz: [1]\n";
        for (id, file, text) in [
            ("claude", CLAUDE_CODE, json),
            ("codex", CODEX, toml),
            ("muse", MUSE, muse),
            ("hermes", HERMES, yaml),
        ] {
            let file = home.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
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
        assert!(!home.join(".claude.json.ghswitch").exists());
    }

    #[test]
    fn a_file_it_cannot_read_stays_as_it_is() {
        let d = tempfile::tempdir().unwrap();
        for (id, file, text) in [
            ("claude", ".claude.json", "{ rotto"),
            (
                "hermes",
                HERMES,
                "mcp_servers: { ghswitch: { command: x } }\n",
            ),
            ("hermes", HERMES, "- elenco\n"),
            (
                "codex",
                CODEX,
                "mcp_servers = { ghswitch = { command = \"x\" } }\n",
            ),
        ] {
            let file = d.path().join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, text).unwrap();
            assert!(connect(d.path(), id, Some(Path::new("/x"))).is_err());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        }
    }

    #[test]
    fn claude_is_one_even_with_two_files() {
        let d = tempfile::tempdir().unwrap();
        let (home, exe) = (d.path(), Path::new("/x/ghswitch"));
        let [chat, code] = AGENTS[0].files else {
            panic!()
        };
        std::fs::write(home.join(CLAUDE_CODE), "{}").unwrap();
        connect(home, "claude", Some(exe)).unwrap();
        assert_eq!(state(home, exe, "claude"), "on");
        // La chat si installa dopo: manca solo lei.
        std::fs::create_dir_all(home.join(CLAUDE_CHAT).parent().unwrap()).unwrap();
        assert_eq!(state(home, exe, "claude"), "off");
        connect(home, "claude", Some(exe)).unwrap();
        assert_eq!(state(home, exe, "claude"), "on");
        assert!(entry(home, chat).is_some());
        connect(home, "claude", None).unwrap();
        assert!(entry(home, chat).is_none() && entry(home, code).is_none());
    }

    #[test]
    fn an_agent_never_configured_gets_a_file_that_works() {
        let d = tempfile::tempdir().unwrap();
        let (home, exe) = (d.path(), Path::new("/x/ghswitch"));
        for (id, file) in [("codex", CODEX), ("muse", MUSE), ("hermes", HERMES)] {
            std::fs::create_dir_all(home.join(file).parent().unwrap()).unwrap();
            connect(home, id, Some(exe)).unwrap();
            assert_eq!(state(home, exe, id), "on", "{id}");
        }
        let muse: Value =
            serde_json::from_str(&std::fs::read_to_string(home.join(MUSE)).unwrap()).unwrap();
        assert_eq!(muse["schema_version"], 1);
        assert_eq!(muse["mcp_servers"][NAME]["transport"], "stdio");
    }
}
