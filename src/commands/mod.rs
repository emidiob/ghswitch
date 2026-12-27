//! Un modulo per sottocomando; `main.rs` si limita a smistare.

pub mod add;
pub mod clone;
pub mod credential;
pub mod debug_prompt;
pub mod default;
pub mod doctor;
pub mod hooks;
pub mod list;
pub mod owner;
pub mod remove;
pub mod repos;
pub mod scan;
pub mod setup;
pub mod status;
pub mod suggest_rule;
pub mod uninstall;
pub mod use_;

use crate::accounts::AccountStore;
use crate::gitconfig;
use crate::lang::{tr, ts};
use crate::prompt;
use anyhow::{Context, Result, bail};
use std::path::Path;
use std::process::{Command, Stdio};

/// `ghswitch setup` è già stato fatto: nella config globale c'è il blocco ghswitch.
pub(crate) fn setup_done() -> Result<bool> {
    Ok(gitconfig::read_global()?.is_some_and(|text| gitconfig::has_block(&text)))
}

/// Dopo una modifica agli account: aggiorna i file d'identità e, solo se `ghswitch setup` è già stato
/// fatto (c'è il blocco ghswitch nella config globale), anche il blocco. Altrimenti non tocca la
/// config git dell'utente e ricorda di lanciare `setup`.
pub(crate) fn sync_after_change(store: &AccountStore) -> Result<()> {
    if setup_done()? {
        gitconfig::sync_global(store)
    } else {
        gitconfig::write_identity_files(store)?;
        println!("{}", tr!("Per attivarlo lancia `ghswitch setup`."));
        Ok(())
    }
}

/// Lancia `exe` (ghswitch) come dal terminale, dentro `dir`; le sue domande si aprono in una finestra.
/// `false` se l'utente ha risposto di no o ha chiuso una domanda.
pub fn launch(exe: &Path, dir: &Path, args: &[&str]) -> Result<bool> {
    let mut cmd = Command::new(exe);
    crate::git::no_console(&mut cmd);
    let out = cmd
        .args(args)
        .current_dir(dir)
        .env("GHSWITCH_ASK", "window")
        .stdin(Stdio::null())
        .output()
        .with_context(|| tr!("Non riesco ad avviare ghswitch"))?;
    if out.status.success() {
        return Ok(!cancelled(&String::from_utf8_lossy(&out.stdout)));
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let err = err.trim();
    let err = err.strip_prefix(ts!("Errore: ")).unwrap_or(err);
    if err == prompt::cancelled() {
        return Ok(false);
    }
    bail!("{err}")
}

/// `true` se l'utente ha detto no a una delle domande del comando.
fn cancelled(output: &str) -> bool {
    output.lines().any(|l| l.starts_with(prompt::cancelled()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_question_is_not_a_success() {
        assert!(cancelled("Annullato. Nessuna modifica."));
        assert!(!cancelled("Prima: x\nOra: y"));
    }
}
