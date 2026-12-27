//! `ghswitch use [nome] [--auto]`: sceglie l'account per il repo corrente, o torna alla regola automatica.
use crate::accounts::{Account, AccountStore};
use crate::git::Git;
use crate::lang::{tr, ts};
use crate::prompt::Prompter;
use crate::resolve::{clear_repo_account, identity_for, set_repo_account};
use anyhow::{Result, bail};

fn ensure_repo(git: &Git) -> Result<()> {
    if !git.is_repo() {
        bail!(
            "{}",
            tr!("Non sei in un progetto git. Entra nella cartella del progetto e riprova.")
        );
    }
    Ok(())
}

fn available(store: &AccountStore) -> String {
    store
        .accounts
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Un account per nome; se il nome non esiste, l'errore elenca quelli disponibili.
fn find<'a>(store: &'a AccountStore, name: &str) -> Result<&'a Account> {
    match store.get(name) {
        Some(a) => Ok(a),
        None => bail!(
            "{}",
            tr!(
                "Non esiste nessun account \"{name}\". Account disponibili: {}.",
                available(store)
            )
        ),
    }
}

/// Senza nome: lista da scegliere. Se non si può chiedere (o l'utente annulla) è un errore con l'istruzione.
fn pick<'a>(store: &'a AccountStore, prompter: &dyn Prompter) -> Result<&'a Account> {
    let items: Vec<String> = store
        .accounts
        .iter()
        .map(|a| {
            let (name, email) = identity_for(a);
            format!("{} · {name} <{email}>", a.name)
        })
        .collect();
    match prompter.choose(ts!("Quale account usare per questo progetto?"), &items)? {
        Some(i) => Ok(&store.accounts[i]),
        None => bail!(
            "{}",
            tr!(
                "Non posso chiedertelo da qui: passa il nome dell'account, ad esempio `ghswitch use <nome>`. \
             Account disponibili: {}.",
                available(store)
            )
        ),
    }
}

pub fn run(name: Option<String>, auto: bool, prompter: &dyn Prompter) -> Result<()> {
    let git = Git::new(".");
    ensure_repo(&git)?;
    if auto {
        clear_repo_account(&git)?;
        println!(
            "{}",
            tr!(
                "Scelta tolta: questo progetto torna alla regola automatica (proprietario del remote o predefinito)."
            )
        );
        return Ok(());
    }
    let store = AccountStore::load()?;
    if store.accounts.is_empty() {
        bail!(
            "{}",
            tr!("Nessun account configurato. Aggiungine uno con `ghswitch add`.")
        );
    }
    let account = match name {
        Some(n) => find(&store, &n)?,
        None => pick(&store, prompter)?,
    };
    set_repo_account(&git, account)?;
    let (commit_name, email) = identity_for(account);
    println!(
        "{}",
        tr!(
            "Questo progetto ora usa \"{}\" · {commit_name} <{email}>.",
            account.name
        )
    );
    Ok(())
}
