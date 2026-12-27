//! `ghswitch setup`: backup della config globale, identità predefinita, blocco ghswitch.

use crate::accounts::AccountStore;
use crate::git::Git;
use crate::lang::{tr, ts};
use crate::prompt::Prompter;
use crate::{gitconfig, paths};
use anyhow::{Context, Result, bail};

/// Identità globale attuale (`user.name`, `user.email`) letta dal file globale.
fn current_identity() -> (Option<String>, Option<String>) {
    let global = gitconfig::global_path();
    let global = global.to_string_lossy().into_owned();
    let git = Git::new(".");
    let read = |key: &str| {
        git.run(&["config", "--file", &global, "--get", key])
            .ok()
            .map(|v| v.trim_end_matches(['\n', '\r']).to_string())
            .filter(|v| !v.is_empty())
    };
    (read("user.name"), read("user.email"))
}

/// I `core.hooksPath` della config globale che non sono la cartella di ghswitch.
fn foreign_hooks_paths() -> Vec<String> {
    let global = gitconfig::global_path();
    let ours = paths::hooks_dir();
    Git::new(".")
        .run(&[
            "config",
            "--file",
            &global.to_string_lossy(),
            "--get-all",
            "core.hooksPath",
        ])
        .map(|out| {
            out.lines()
                .map(str::to_string)
                .filter(|v| !v.is_empty() && std::path::Path::new(v) != ours)
                .collect()
        })
        .unwrap_or_default()
}

/// La domanda quando la config globale ha già un `core.hooksPath` di altri.
fn hooks_path_question(other: &str) -> String {
    tr!(
        "La config globale ha già core.hooksPath = {other}.\n\
         Dopo setup git userà la cartella degli hook di ghswitch ({}): gli script in {other} non \
         partiranno più (quelli in .git/hooks dei singoli repo sì). `ghswitch uninstall` lo rimette.\n\
         Procedo comunque?",
        paths::hooks_dir().display()
    )
}

/// Il testo con cui si chiede conferma: identità globale attuale e nuova.
fn confirm_question(store: &AccountStore, name: &Option<String>, email: &Option<String>) -> String {
    let current = match (name, email) {
        (None, None) => ts!("nessuna").to_string(),
        _ => format!(
            "{} <{}>",
            name.as_deref().unwrap_or(ts!("(nome mancante)")),
            email.as_deref().unwrap_or(ts!("email mancante"))
        ),
    };
    let new = match store.default.as_deref().and_then(|d| store.get(d)) {
        Some(a) => tr!(
            "{} <{}> (account predefinito \"{}\")",
            a.commit_name,
            a.commit_email,
            a.name
        ),
        None => ts!("invariata (nessun account predefinito)").to_string(),
    };
    tr!(
        "ghswitch setup modifica la config globale di git ({}).\n\
         Identità globale attuale: {current}\n\
         Identità globale nuova: {new}\n\
         Prima di toccare qualcosa ne salvo una copia in {}.\n\
         Procedo?",
        gitconfig::global_path().display(),
        paths::backup_dir().display()
    )
}

/// `yes`: conferma già data con `--yes`. Altrimenti si chiede tramite `prompter`;
/// se non si può chiedere (`None`) è un errore che suggerisce `--yes`.
pub fn run(yes: bool, prompter: &dyn Prompter) -> Result<()> {
    let store = AccountStore::load()?;
    if store.accounts.is_empty() {
        bail!(
            "{}",
            tr!(
                "Non c'è nessun account configurato: senza account git non saprebbe come autenticarsi su github.com.\n\
             Aggiungine uno con `ghswitch add`, poi rilancia `ghswitch setup`. Non ho modificato niente."
            )
        );
    }
    let (name, email) = current_identity();
    let foreign = foreign_hooks_paths();
    // Il valore che git usa adesso (l'ultimo); già registrato = setup già fatto sopra di lui.
    let previous = foreign.last().cloned();
    let recorded = std::fs::read_to_string(paths::previous_hooks_path_file()).ok();
    let new_foreign = previous
        .as_deref()
        .filter(|p| recorded.as_deref() != Some(*p));
    if !yes {
        match prompter.confirm(&confirm_question(&store, &name, &email), false)? {
            Some(true) => {}
            Some(false) => {
                println!("{}", tr!("Annullato: non ho modificato niente."));
                return Ok(());
            }
            None => bail!(
                "{}",
                tr!(
                    "`ghswitch setup` modifica la config globale di git ({}) e serve la tua conferma, \
                 ma qui non posso chiedertela.\n\
                 Prima di toccare qualcosa ne salva una copia in {}.\n\
                 Per procedere lancia: ghswitch setup --yes",
                    gitconfig::global_path().display(),
                    paths::backup_dir().display()
                )
            ),
        }
    }

    if let (false, Some(other)) = (yes, new_foreign) {
        match prompter.confirm(&hooks_path_question(other), false)? {
            Some(true) => {}
            Some(false) => {
                println!("{}", tr!("Annullato: non ho modificato niente."));
                return Ok(());
            }
            None => bail!(
                "{}",
                tr!(
                    "La config globale ha già core.hooksPath = {other}: con `ghswitch setup` i suoi script non \
                 partirebbero più e serve la tua conferma, ma qui non posso chiedertela. \
                 Per procedere comunque lancia: ghswitch setup --yes"
                )
            ),
        }
    }

    let existing = gitconfig::read_global()?;
    let global = gitconfig::global_path();

    // Un secondo `setup` non deve sostituire il backup "originale" con una config già modificata
    // (ma se il backup non esiste, va fatto comunque).
    match existing.as_deref() {
        Some(text) if gitconfig::has_block(text) && gitconfig::has_backup() => {
            println!(
                "{}",
                tr!(
                    "Il blocco ghswitch c'è già in {}: tengo il backup precedente.",
                    global.display()
                )
            );
        }
        _ => {
            let backup = gitconfig::backup_global()?;
            println!(
                "{}",
                tr!(
                    "Copia di sicurezza di {}: {}",
                    global.display(),
                    backup.display()
                )
            );
        }
    }

    match (&name, &email) {
        (None, None) => println!("{}", tr!("Identità globale attuale: nessuna.")),
        _ => println!(
            "{}",
            tr!(
                "Identità globale attuale: {} <{}>",
                name.as_deref().unwrap_or(ts!("(nome mancante)")),
                email.as_deref().unwrap_or(ts!("email mancante"))
            )
        ),
    }
    match store.default.as_deref().and_then(|d| store.get(d)) {
        Some(a) => println!(
            "{}",
            tr!(
                "La sostituisco con quella dell'account predefinito \"{}\": {} <{}>",
                a.name,
                a.commit_name,
                a.commit_email
            )
        ),
        None => println!(
            "{}",
            tr!(
                "Nessun account predefinito: lascio com'è l'identità globale (si imposta con `ghswitch default`)."
            )
        ),
    }

    // Scrive gli script degli hook (anche al posto di quelli sovrascritti da `git lfs install`)
    // prima di `core.hooksPath`.
    gitconfig::sync_global(&store)?;
    if let Some(other) = new_foreign {
        let file = paths::previous_hooks_path_file();
        std::fs::write(&file, other)
            .with_context(|| tr!("Impossibile scrivere {}", file.display()))?;
    }
    println!(
        "{}",
        tr!(
            "Hook globali: {} (gli hook di ogni repo continuano a funzionare).",
            paths::hooks_dir().display()
        )
    );
    for other in foreign {
        println!(
            "{}",
            tr!(
                "Attenzione: la config globale aveva già core.hooksPath = {other}. Ora git usa la cartella di ghswitch: \
             gli script di {other} non partono più (quelli in .git/hooks dei singoli repo sì). \
             `ghswitch uninstall` rimette com'era."
            )
        );
    }

    println!(
        "{}",
        tr!("Fatto: git usa ora ghswitch per l'account giusto su github.com.")
    );
    println!("{}", tr!("Per tornare indietro: ghswitch uninstall"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::Account;

    fn store(default: Option<&str>) -> AccountStore {
        AccountStore {
            default: default.map(str::to_string),
            accounts: vec![Account {
                name: "personale".into(),
                login: "elenab".into(),
                commit_name: "Elena".into(),
                commit_email: "elena@example.com".into(),
                owners: vec!["elenab".into()],
            }],
        }
    }

    #[test]
    fn question_shows_current_and_new_identity() {
        let q = confirm_question(
            &store(Some("personale")),
            &Some("Studio".into()),
            &Some("s@x.it".into()),
        );
        assert!(q.contains("attuale: Studio <s@x.it>"), "{q}");
        assert!(q.contains("nuova: Elena <elena@example.com>"), "{q}");
        assert!(q.ends_with("Procedo?"));
    }

    #[test]
    fn question_without_identity_or_default() {
        let q = confirm_question(&store(None), &None, &None);
        assert!(q.contains("attuale: nessuna"), "{q}");
        assert!(q.contains("nuova: invariata"), "{q}");
    }
}
