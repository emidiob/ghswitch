//! `ghswitch scan`: cerca segreti e file da rivedere in ciò che sta per essere pubblicato.
//! Il rapporto è `scan::render`; le domande e le azioni sono in `scan::actions`.
use crate::git::Git;
use crate::lang::tr;
use crate::prompt::Prompter;
use crate::scan::actions::{self, Outcome, Stage};
use crate::scan::source::Target;
use anyhow::{Result, bail};

/// Senza `--all`: modifiche preparate e commit non caricati. Con `--all`: tutti i file tracciati.
/// Stampa il rapporto e, se si può chiedere, fa le stesse domande del commit (togliere un file qui
/// vuol dire `git rm --cached` e `.gitignore`, senza riscrivere commit). Restituisce il codice
/// d'uscita: 0 se non resta nulla da decidere, 1 altrimenti (anche senza nessuno a cui chiedere).
pub fn run(all: bool, prompter: &dyn Prompter) -> Result<i32> {
    let git = Git::new(".");
    if !git.is_repo() {
        bail!(
            "{}",
            tr!("Non sei in un progetto git. Entra nella cartella del progetto e riprova.")
        );
    }
    let targets = if all {
        vec![Target::All]
    } else {
        vec![Target::Staged, Target::Unpushed]
    };
    match actions::review_targets(&git, &Stage::Manual, &targets, prompter)? {
        Outcome::Continue => Ok(0),
        Outcome::Abort(message) | Outcome::Rerun(message) => {
            eprintln!("{message}");
            Ok(1)
        }
    }
}
