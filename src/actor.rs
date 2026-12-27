//! Chi sta lavorando: un agente AI o una persona.
//!
//! Dal server MCP il nome lo dice l'agente. Un agente che lancia git da sé si riconosce dalle variabili
//! che imposta o dal programma da cui discende questo processo. Nel dubbio è una persona.

use std::cell::RefCell;
use std::sync::OnceLock;

/// L'agente per cui si lavora: la imposta il server MCP e arriva a git e agli hook.
pub const AGENT_VAR: &str = "GHSWITCH_AGENT";
/// Perché lo fa, con parole sue.
pub const WHY_VAR: &str = "GHSWITCH_WHY";
/// Solo nei test (build di debug): il nome dell'agente, vuoto = una persona.
const TEST_VAR: &str = "GHSWITCH_TEST_ACTOR";

/// Le variabili che un agente lascia ai comandi che lancia.
const MARKS: [(&str, &str); 6] = [
    ("CLAUDECODE", "Claude Code"),
    ("CODEX_THREAD_ID", "Codex"),
    ("CODEX_SANDBOX", "Codex"),
    ("CODEX_SANDBOX_NETWORK_DISABLED", "Codex"),
    ("GEMINI_CLI", "Gemini"),
    ("CURSOR_AGENT", "Cursor"),
];

/// I programmi da riga di comando degli agenti: il nome esatto, così l'app «Claude» non conta.
const PROGRAMS: [(&str, &str); 9] = [
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("muse", "Muse"),
    ("hermes", "Hermes"),
    ("gemini", "Gemini"),
    ("cursor-agent", "Cursor"),
    ("opencode", "opencode"),
    ("aider", "Aider"),
    ("copilot", "Copilot"),
];

fn value(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// L'agente AI che sta lavorando; `None` se è una persona.
pub fn agent() -> Option<String> {
    static FOUND: OnceLock<Option<String>> = OnceLock::new();
    if let Some(name) = value(AGENT_VAR) {
        return Some(name);
    }
    if cfg!(debug_assertions)
        && let Some(name) = std::env::var_os(TEST_VAR)
    {
        let name = name.to_string_lossy().into_owned();
        return (!name.is_empty()).then_some(name);
    }
    FOUND
        .get_or_init(|| {
            let marked = MARKS.iter().find(|(key, _)| value(key).is_some());
            marked.map(|(_, name)| name.to_string()).or_else(parent)
        })
        .clone()
}

/// Da chiamare all'avvio dell'app, prima di ogni altro thread: aperta da un agente, resta di chi la usa.
pub fn forget_agent() {
    for key in MARKS.iter().map(|(k, _)| *k).chain([AGENT_VAR, WHY_VAR]) {
        // SAFETY: c'è un solo thread.
        unsafe { std::env::remove_var(key) };
    }
}

#[cfg(unix)]
fn parent() -> Option<String> {
    let out = std::process::Command::new("/bin/ps")
        .args(["-axo", "pid=,ppid=,comm="])
        .output()
        .ok()?;
    ancestor(&String::from_utf8_lossy(&out.stdout), std::process::id())
}

#[cfg(not(unix))]
fn parent() -> Option<String> {
    None
}

/// Risale i processi da `pid` fino al primo che è un agente.
#[cfg(unix)]
fn ancestor(table: &str, pid: u32) -> Option<String> {
    let rows: std::collections::HashMap<u32, (u32, &str)> = table
        .lines()
        .filter_map(|line| {
            let (pid, rest) = line.trim_start().split_once(char::is_whitespace)?;
            let (ppid, program) = rest.trim_start().split_once(char::is_whitespace)?;
            let name = program.trim().rsplit('/').next()?;
            Some((pid.parse().ok()?, (ppid.parse().ok()?, name)))
        })
        .collect();
    let mut at = pid;
    for _ in 0..40 {
        let (up, name) = rows.get(&at)?;
        if let Some((_, agent)) = PROGRAMS.iter().find(|(p, _)| p == name) {
            return Some(agent.to_string());
        }
        at = *up;
    }
    None
}

thread_local! {
    static WHY: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Il motivo dato dall'agente per il lavoro di questo thread; `Git` lo passa agli hook.
pub fn set_why(why: Option<&str>) {
    WHY.set(why.map(|w| w.chars().filter(|c| !c.is_control()).take(300).collect()));
}

pub fn why() -> Option<String> {
    WHY.with_borrow(Clone::clone).or_else(|| value(WHY_VAR))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn finds_the_agent_among_the_parents() {
        let table = "    1     0 /sbin/launchd\n   50     1 /Applications/Claude.app/Contents/MacOS/Claude\n\
                     \x20  60    50 /Users/x/claude.app/Contents/MacOS/claude\n   70    60 /bin/zsh\n   80    70 git\n\
                     \x20  90    50 /bin/zsh\n  100     1 codex\n  110   100 git\n";
        assert_eq!(ancestor(table, 80).as_deref(), Some("Claude Code"));
        assert_eq!(ancestor(table, 110).as_deref(), Some("Codex"));
        // Un terminale aperto dalla persona nell'app Claude.
        assert_eq!(ancestor(table, 90), None);
        assert_eq!(ancestor(table, 999), None);
    }
}
