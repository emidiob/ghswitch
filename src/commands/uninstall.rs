//! `ghswitch uninstall`: toglie ghswitch dalla config git globale.

use crate::git::Git;
use crate::gitconfig::{self, UninstallOutcome};
use crate::lang::tr;
use crate::paths;
use anyhow::Result;
use std::path::Path;

/// Rimette il `core.hooksPath` globale che c'era prima di `setup` (registrato da `setup`), se dopo
/// aver tolto ghswitch non ce n'è nessuno; se ce n'è un altro lo lascia e lo dice.
fn restore_previous_hooks_path(global: &Path) -> Result<()> {
    let file = paths::previous_hooks_path_file();
    let Ok(previous) = std::fs::read_to_string(&file) else {
        return Ok(());
    };
    let previous = previous.trim_end_matches(['\n', '\r']).to_string();
    let global_str = global.to_string_lossy().into_owned();
    let git = Git::new(".");
    let current: Vec<String> = git
        .run(&[
            "config",
            "--file",
            &global_str,
            "--get-all",
            "core.hooksPath",
        ])
        .map(|out| out.lines().map(str::to_string).collect())
        .unwrap_or_default();
    if previous.is_empty() || current.contains(&previous) {
        // già al suo posto
    } else if current.is_empty() {
        git.run(&["config", "--file", &global_str, "core.hooksPath", &previous])?;
        println!(
            "{}",
            tr!("Rimesso core.hooksPath = {previous}, com'era prima di `ghswitch setup`.")
        );
    } else {
        println!(
            "{}",
            tr!(
                "Prima di `ghswitch setup` core.hooksPath era {previous}; ora è {}: lo lascio così.",
                current.join(", ")
            )
        );
    }
    let _ = std::fs::remove_file(&file);
    Ok(())
}

pub fn run() -> Result<()> {
    let path = gitconfig::global_path();
    let report = gitconfig::uninstall_global()?;
    if let Some(pre) = &report.pre_copy {
        println!(
            "{}",
            tr!(
                "Copia della config attuale prima di toccarla: {}",
                pre.display()
            )
        );
    }
    match report.outcome {
        UninstallOutcome::Missing => {
            println!(
                "{}",
                tr!("{} non esiste: non c'è niente da fare.", path.display())
            )
        }
        UninstallOutcome::NothingToDo => {
            println!(
                "{}",
                tr!(
                    "Nessun backup e nessun blocco ghswitch in {}: non c'è niente da fare.",
                    path.display()
                )
            );
        }
        UninstallOutcome::Restored(backup) => println!(
            "{}",
            tr!(
                "Config git globale ripristinata com'era prima di `setup`, dal backup {}.",
                backup.display()
            )
        ),
        UninstallOutcome::Deleted => println!(
            "{}",
            tr!(
                "{} non esisteva prima di `ghswitch setup` e non è stato modificato da allora: l'ho cancellato.",
                path.display()
            )
        ),
        UninstallOutcome::Merged(backup) => println!(
            "{}",
            tr!(
                "{} è cambiato dopo `setup`: ho tolto solo il blocco ghswitch e rimesso nome ed email originali \
             (dal backup {}). Le altre righe sono rimaste come sono.",
                path.display(),
                backup.display()
            )
        ),
        UninstallOutcome::BlockOnly => {
            println!(
                "{}",
                tr!(
                    "Nessun backup: ho tolto solo il blocco ghswitch da {}.",
                    path.display()
                )
            );
        }
    }
    if path.exists() {
        restore_previous_hooks_path(&path)?;
    } else {
        let _ = std::fs::remove_file(paths::previous_hooks_path_file());
    }
    Ok(())
}
