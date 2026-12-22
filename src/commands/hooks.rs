//! `ghswitch hook <nome>` (nascosto, lo lanciano gli script degli hook) e `ghswitch hooks install`.

use crate::git::Git;
use crate::hooks;
use crate::lang::{tr, ts};
use crate::prompt::Prompter;
use anyhow::{Context, Result, bail};
use std::io::Read;
use std::path::{Path, PathBuf};

/// `ghswitch hook <name> [args…]`: restituisce il codice d'uscita dell'hook.
/// Lo stdin si legge (per intero) solo per gli hook a cui git lo scrive.
pub fn run_hook(name: &str, args: &[String], prompter: &dyn Prompter) -> Result<i32> {
    let mut stdin = Vec::new();
    if hooks::receives_stdin(name) {
        std::io::stdin()
            .read_to_end(&mut stdin)
            .with_context(|| tr!("Impossibile leggere lo stdin dell'hook"))?;
    }
    hooks::run_hook(name, args, stdin, prompter)
}

/// Il suggerimento stampato quando `ghswitch hook <name>` fallisce e ferma l'operazione.
pub fn bypass_hint(name: &str) -> String {
    let command = match name {
        "pre-push" => "git push --no-verify",
        "pre-merge-commit" => "git merge --no-verify",
        _ => "git commit --no-verify",
    };
    let help = crate::paths::advice(ts!("apri ghswitch e guarda Progetti"), "ghswitch doctor");
    tr!("Per passare comunque: {command}; per capire: {help}")
}

/// Le righe che `hooks install` aggiunge allo script `name` di un `core.hooksPath` locale (percorso
/// tra apici singoli, come negli script di passaggio). Se il binario manca il controllo si salta
/// senza bloccare. In `pre-push` lo stdin (i ref da caricare) si salva una volta: va a ghswitch e
/// poi, con `exec <`, al resto dello script (es. `git lfs pre-push`).
fn chain_line(bin: &Path, name: &str) -> String {
    let q = hooks::sh_quote(&hooks::sh_path(bin));
    let missing = format!(
        "echo {} >&2",
        hooks::sh_quote(&tr!(
            "ghswitch non trovato in {}: controllo saltato",
            hooks::sh_path(bin)
        ))
    );
    if hooks::receives_stdin(name) {
        format!(
            "# ghswitch (`ghswitch hooks install`): lo stdin va a ghswitch e poi al resto dello script.\n\
             ghswitch_in=$(mktemp \"${{TMPDIR:-/tmp}}/ghswitch.XXXXXX\") || exit 1\n\
             cat > \"$ghswitch_in\"\n\
             if [ -x {q} ]; then {q} hook {name} \"$@\" <\"$ghswitch_in\"; ghswitch_rc=$?; \
             else {missing}; ghswitch_rc=0; fi\n\
             exec <\"$ghswitch_in\"\n\
             rm -f \"$ghswitch_in\"\n\
             [ \"$ghswitch_rc\" -eq 0 ] || exit \"$ghswitch_rc\"\n"
        )
    } else {
        format!("if [ -x {q} ]; then {q} hook {name} \"$@\" || exit $?; else {missing}; fi\n")
    }
}

/// Se lo script `text` di `name` chiama già `ghswitch hook <name>`.
pub(crate) fn calls_ghswitch(text: &str, name: &str) -> bool {
    text.contains(&format!(" hook {name} \"$@\""))
}

/// Il testo dello script con la riga di ghswitch subito dopo lo shebang (prima di un eventuale `exit`).
/// `None` se la chiamata a ghswitch c'è già.
fn with_chain_line(existing: Option<&str>, line: &str, name: &str) -> Option<String> {
    let Some(text) = existing else {
        return Some(format!("#!/bin/sh\n{line}"));
    };
    if calls_ghswitch(text, name) {
        return None;
    }
    if text.starts_with("#!") {
        let end = text.find('\n').map_or(text.len(), |i| i + 1);
        let (first, rest) = text.split_at(end);
        let first = if first.ends_with('\n') {
            first.to_string()
        } else {
            format!("{first}\n")
        };
        Some(format!("{first}{line}{rest}"))
    } else {
        Some(format!("{line}{text}"))
    }
}

/// `ghswitch hooks install [cartella]`: nei repo con un `core.hooksPath` locale (es. husky) gli hook
/// globali non partono; aggiunge la chiamata a ghswitch agli script di `GHSWITCH_HOOKS`
/// (`pre-commit`, `pre-merge-commit`, `commit-msg`, `pre-push`) di quella cartella, dopo una conferma (due se la
/// cartella è tracciata da git).
pub fn install(dir: Option<PathBuf>, prompter: &dyn Prompter) -> Result<()> {
    let dir = match dir {
        Some(d) => d,
        None => std::env::current_dir().with_context(|| tr!("Cartella corrente non leggibile"))?,
    };
    let git = Git::new(&dir);
    let top = git
        .toplevel()
        .with_context(|| tr!("{} non è dentro un repo git", dir.display()))?;
    let Some(local) = Git::new(&top)
        .config_get_local("core.hooksPath")
        .filter(|v| !v.is_empty())
    else {
        println!(
            "{}",
            tr!("Questo repo non ha un core.hooksPath locale: gli hook di ghswitch partono già.")
        );
        return Ok(());
    };
    let hooks_dir = top.join(&local);
    let bin = crate::gitconfig::bin_path();
    let mut changes: Vec<(PathBuf, String)> = Vec::new();
    for name in hooks::GHSWITCH_HOOKS {
        let path = hooks_dir.join(name);
        let existing = match std::fs::read_to_string(&path) {
            Ok(t) => Some(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                return Err(e).with_context(|| tr!("Impossibile leggere {}", path.display()));
            }
        };
        if let Some(text) = with_chain_line(existing.as_deref(), &chain_line(&bin, name), name) {
            changes.push((path, text));
        }
    }
    if changes.is_empty() {
        println!(
            "{}",
            tr!(
                "Gli script di {} chiamano già ghswitch.",
                hooks_dir.display()
            )
        );
        return Ok(());
    }
    let list: Vec<String> = changes
        .iter()
        .map(|(p, _)| format!("  {}", p.display()))
        .collect();
    let question = tr!(
        "Questo repo usa i propri hook ({}), quindi i controlli di ghswitch non partono.\n\
         Aggiungo la chiamata a ghswitch in:\n{}\nProcedo?",
        hooks_dir.display(),
        list.join("\n")
    );
    match prompter.confirm(&question, true)? {
        Some(true) => {}
        Some(false) => {
            println!("{}", tr!("Annullato: non ho modificato niente."));
            return Ok(());
        }
        None => bail!(
            "{}",
            tr!(
                "Serve la tua conferma per modificare gli hook in {}, ma qui non posso chiedertela: \
             lancia `ghswitch hooks install` da un terminale.",
                hooks_dir.display()
            )
        ),
    }
    // Una cartella tracciata (es. `.husky/`) finisce nei commit: anche il percorso del binario.
    let tracked = Git::new(&top)
        .run(&["ls-files", "--", &local])
        .is_ok_and(|out| !out.trim().is_empty());
    if tracked {
        let warning = tr!(
            "Attenzione: {local} è tracciata da git. Le righe aggiunte contengono il percorso assoluto di \
             ghswitch su questo computer ({}) e, se le committi, arrivano anche ai collaboratori \
             (da loro, senza ghswitch, il controllo viene saltato senza bloccare).\nProcedo lo stesso?",
            bin.display()
        );
        match prompter.confirm(&warning, false)? {
            Some(true) => {}
            Some(false) => {
                println!("{}", tr!("Annullato: non ho modificato niente."));
                return Ok(());
            }
            None => bail!(
                "{}",
                tr!(
                    "{local} è tracciata da git e serve una seconda conferma, ma qui non posso chiedertela: \
                 lancia `ghswitch hooks install` da un terminale."
                )
            ),
        }
    }
    std::fs::create_dir_all(&hooks_dir)
        .with_context(|| tr!("Impossibile creare {}", hooks_dir.display()))?;
    for (path, text) in changes {
        std::fs::write(&path, text)
            .with_context(|| tr!("Impossibile scrivere {}", path.display()))?;
        make_executable(&path)?;
        println!("{}", tr!("Aggiornato {}", path.display()));
    }
    Ok(())
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path)?.permissions().mode() | 0o755;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .with_context(|| tr!("Impossibile rendere eseguibile {}", path.display()))
}

#[cfg(not(unix))]
fn make_executable(_: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_line_goes_after_the_shebang() {
        let line = chain_line(Path::new("/b/ghswitch"), "pre-commit");
        assert_eq!(
            line,
            "if [ -x '/b/ghswitch' ]; then '/b/ghswitch' hook pre-commit \"$@\" || exit $?; \
             else echo 'ghswitch non trovato in /b/ghswitch: controllo saltato' >&2; fi\n"
        );
        assert_eq!(
            with_chain_line(
                Some("#!/usr/bin/env sh\nnpm test\nexit 0\n"),
                &line,
                "pre-commit"
            )
            .unwrap(),
            format!("#!/usr/bin/env sh\n{line}npm test\nexit 0\n")
        );
        assert_eq!(
            with_chain_line(Some("npm test\n"), &line, "pre-commit").unwrap(),
            format!("{line}npm test\n")
        );
        assert_eq!(
            with_chain_line(None, &line, "pre-commit").unwrap(),
            format!("#!/bin/sh\n{line}")
        );
        assert_eq!(
            with_chain_line(Some("#!/bin/sh"), &line, "pre-commit").unwrap(),
            format!("#!/bin/sh\n{line}")
        );
    }

    #[test]
    fn pre_push_chain_saves_stdin_for_the_rest_of_the_script() {
        let line = chain_line(Path::new("/b/ghswitch"), "pre-push");
        assert!(line.contains("cat > \"$ghswitch_in\""));
        assert!(line.contains("hook pre-push \"$@\" <\"$ghswitch_in\""));
        assert!(line.contains("exec <\"$ghswitch_in\""));
    }

    #[cfg(unix)]
    #[test]
    fn chain_lines_are_valid_sh() {
        for name in hooks::GHSWITCH_HOOKS {
            let text = chain_line(Path::new("/x y/it's/ghswitch"), name);
            let out = std::process::Command::new("sh")
                .args(["-n", "-c", &text])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    #[test]
    fn already_chained_is_left_alone() {
        let line = chain_line(Path::new("/b/ghswitch"), "pre-push");
        let text = format!("#!/bin/sh\n{line}");
        assert_eq!(with_chain_line(Some(&text), &line, "pre-push"), None);
    }
}
