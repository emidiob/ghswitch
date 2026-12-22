//! Correzione dell'email nei commit non ancora caricati.
mod common;

use common::TestEnv;
use ghswitch::accounts::{Account, AccountStore};
use ghswitch::authors::{Change, Fixed, fix, fix_online, list};
use std::path::Path;

fn account(name: &str, login: &str, email: &str) -> Account {
    Account {
        name: name.into(),
        login: login.into(),
        commit_name: "Elena Giusta".into(),
        commit_email: email.into(),
        owners: vec![login.into()],
    }
}

fn right() -> Account {
    account("personale", "elenab", "7+elenab@users.noreply.github.com")
}

fn only(emails: &[String]) -> Change<'_> {
    Change {
        emails,
        signatures: false,
    }
}

fn store() -> AccountStore {
    AccountStore {
        accounts: vec![right(), account("dev", "devstudio", "dev@studio.example")],
        ..Default::default()
    }
}

fn commit(env: &TestEnv, dir: &Path, email: &str, message: &str) {
    let (name, mail) = (
        "user.name=Vecchio".to_string(),
        format!("user.email={email}"),
    );
    env.git(
        dir,
        &[
            "-c",
            &name,
            "-c",
            &mail,
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            message,
            "--date",
            "2020-01-02T03:04:05+0200",
        ],
    );
}

fn log(env: &TestEnv, dir: &Path, format: &str) -> Vec<String> {
    env.git(dir, &["log", "--topo-order", &format!("--format={format}")])
        .lines()
        .map(String::from)
        .collect()
}

#[test]
fn only_the_chosen_emails_change_and_everything_else_stays() {
    let env = TestEnv::new();
    let dir = env.repo("p", None);
    std::fs::write(dir.join("a.txt"), "uno").unwrap();
    env.git(&dir, &["add", "."]);
    commit(
        &env,
        &dir,
        "dev@studio.example",
        "primo\n\nriga «due»\n  rientro",
    );
    commit(&env, &dir, "Marta@altri.it", "di Marta");
    env.git(&dir, &["branch", "altro"]);
    commit(&env, &dir, "elenab@users.noreply.github.com", "terzo");
    std::fs::write(dir.join("a.txt"), "due").unwrap();
    env.git(&dir, &["add", "a.txt"]);
    env.git(&dir, &["tag", "v1", "HEAD~2"]);
    let kept = "%T|%B|%ad|%cd";
    let (before, status) = (
        log(&env, &dir, kept),
        env.git(&dir, &["status", "--porcelain"]),
    );

    let found = list(&dir, &store(), &right(), false).unwrap();
    let seen: Vec<_> = found
        .emails
        .iter()
        .map(|e| (e.email.as_str(), e.count, e.mine))
        .collect();
    assert!(seen.contains(&("dev@studio.example", 1, true)));
    assert!(seen.contains(&("elenab@users.noreply.github.com", 1, true)));
    assert!(seen.contains(&("Marta@altri.it", 1, false)));

    let chosen = [
        "dev@studio.example".to_string(),
        "ELENAB@users.noreply.github.com".to_string(),
    ];
    let done = fix(&dir, &store(), &right(), only(&chosen)).unwrap();
    assert_eq!(
        done,
        Fixed {
            commits: 2,
            tags: 1
        }
    );
    let mine = "Elena Giusta 7+elenab@users.noreply.github.com";
    assert_eq!(
        log(&env, &dir, "%an %ae"),
        [mine, "Vecchio Marta@altri.it", mine]
    );
    assert_eq!(log(&env, &dir, "%cn %ce")[0], mine);
    assert_eq!(log(&env, &dir, kept), before);
    assert_eq!(env.git(&dir, &["status", "--porcelain"]), status);
    // L'altro ramo condivide ancora gli stessi commit.
    assert_eq!(
        env.git(&dir, &["rev-parse", "altro"]),
        env.git(&dir, &["rev-parse", "HEAD~1"])
    );
    env.git(&dir, &["fsck", "--strict"]);
    assert_eq!(
        fix(&dir, &store(), &right(), only(&chosen)).unwrap(),
        Fixed::default()
    );
}

#[test]
fn published_commits_are_never_touched_and_merges_survive() {
    let env = TestEnv::new();
    let bare = env.home.join("server.git");
    env.git(&env.home, &["init", "-q", "--bare", bare.to_str().unwrap()]);
    let dir = env.repo("p", Some(bare.to_str().unwrap()));
    commit(&env, &dir, "dev@studio.example", "caricato");
    env.git(&dir, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    // Il computer non sa ancora che è già sul server: lo deve scoprire da solo.
    env.git(&dir, &["update-ref", "-d", "refs/remotes/origin/main"]);
    let public = env.git(&dir, &["rev-parse", "HEAD"]);
    env.git(&dir, &["checkout", "-q", "-b", "lato"]);
    commit(&env, &dir, "dev@studio.example", "lato");
    env.git(&dir, &["checkout", "-q", "-"]);
    commit(&env, &dir, "dev@studio.example", "qui");
    env.git(
        &dir,
        &[
            "-c",
            "user.name=V",
            "-c",
            "user.email=dev@studio.example",
            "-c",
            "core.hooksPath=/dev/null",
            "merge",
            "-q",
            "--no-ff",
            "-m",
            "unione",
            "lato",
        ],
    );

    let found = list(&dir, &store(), &right(), false).unwrap();
    assert_eq!((found.emails[0].count, found.published), (3, 1));
    let done = fix(
        &dir,
        &store(),
        &right(),
        only(&["dev@studio.example".into()]),
    )
    .unwrap();
    assert_eq!(done.commits, 3);
    assert_eq!(env.git(&dir, &["rev-parse", "HEAD~2"]), public);
    assert_eq!(log(&env, &dir, "%P")[0].split(' ').count(), 2);
    assert_eq!(
        env.git(&dir, &["rev-parse", "HEAD^2"]),
        env.git(&dir, &["rev-parse", "lato"])
    );
    env.git(&dir, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
}

#[test]
fn without_knowing_what_is_online_nothing_changes() {
    let env = TestEnv::new();
    let dir = env.repo("p", Some("/non/esiste.git"));
    commit(&env, &dir, "dev@studio.example", "uno");
    let before = env.git(&dir, &["rev-parse", "HEAD"]);
    assert!(
        fix(
            &dir,
            &store(),
            &right(),
            only(&["dev@studio.example".into()])
        )
        .is_err()
    );
    assert_eq!(env.git(&dir, &["rev-parse", "HEAD"]), before);
}

#[test]
fn a_signature_is_dropped_only_from_rewritten_commits() {
    let env = TestEnv::new();
    let dir = env.repo("p", None);
    commit(&env, &dir, "dev@studio.example", "uno");
    let raw = env.git(&dir, &["cat-file", "commit", "HEAD"]);
    let signed = raw.replacen(
        "\n\n",
        "\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n abc\n -----END PGP SIGNATURE-----\n\n",
        1,
    );
    let out = env.git_stdin(
        &dir,
        &["hash-object", "-t", "commit", "-w", "--stdin"],
        &signed,
    );
    let sha = String::from_utf8(out.stdout).unwrap();
    env.git(&dir, &["reset", "-q", "--soft", sha.trim()]);
    fix(
        &dir,
        &store(),
        &right(),
        only(&["dev@studio.example".into()]),
    )
    .unwrap();
    let after = env.git(&dir, &["cat-file", "commit", "HEAD"]);
    assert!(!after.contains("SIGNATURE"), "{after}");
    assert!(after.trim_end().ends_with("\n\nuno"), "{after}");
}

/// Un server con `main` e un ramo `solo-online`, e un commit locale non caricato.
fn online(env: &TestEnv) -> (std::path::PathBuf, std::path::PathBuf) {
    let bare = env.home.join("server.git");
    env.git(&env.home, &["init", "-q", "--bare", bare.to_str().unwrap()]);
    let dir = env.repo("p", Some(bare.to_str().unwrap()));
    commit(env, &dir, "Marta@altri.it", "di Marta");
    commit(env, &dir, "dev@studio.example", "mio");
    env.git(&dir, &["push", "-q", "-u", "origin", "main"]);
    env.git(&dir, &["checkout", "-q", "-b", "solo-online"]);
    commit(env, &dir, "dev@studio.example", "sul ramo");
    env.git(&dir, &["push", "-q", "origin", "solo-online"]);
    env.git(&dir, &["checkout", "-q", "main"]);
    env.git(&dir, &["branch", "-q", "-D", "solo-online"]);
    commit(env, &dir, "dev@studio.example", "da caricare");
    (dir, bare)
}

#[test]
fn online_commits_are_replaced_only_when_asked_and_on_every_branch() {
    let env = TestEnv::new();
    let (dir, bare) = online(&env);
    let dates = env.git(&bare, &["log", "--format=%T|%B|%ad|%cd", "main"]);
    // Un hook che rifiuterebbe tutto: qui non deve partire.
    let hook = dir.join(".git/hooks/pre-push");
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    std::process::Command::new("chmod")
        .args(["+x", hook.to_str().unwrap()])
        .status()
        .unwrap();

    let found = list(&dir, &store(), &right(), false).unwrap();
    assert_eq!((found.emails[0].count, found.published), (1, 2));
    let found = list(&dir, &store(), &right(), true).unwrap();
    assert_eq!((found.emails[0].count, found.emails.len()), (3, 2));

    let done = fix_online(
        &dir,
        &store(),
        &right(),
        only(&["dev@studio.example".into()]),
    )
    .unwrap();
    assert_eq!(done.commits, 3);
    let mine = "7+elenab@users.noreply.github.com";
    let emails = |branch: &str| env.git(&bare, &["log", "--format=%ae", branch]);
    assert_eq!(emails("main"), format!("{mine}\nMarta@altri.it"));
    assert_eq!(
        emails("solo-online"),
        format!("{mine}\n{mine}\nMarta@altri.it")
    );
    assert_eq!(
        env.git(&bare, &["log", "--format=%T|%B|%ad|%cd", "main"]),
        dates
    );
    // Il commit non caricato è corretto, ma resta da caricare.
    assert_eq!(
        env.git(&dir, &["log", "--format=%s %ae", "origin/main..main"]),
        format!("da caricare {mine}")
    );
}

#[test]
fn a_refused_replacement_changes_nothing_here() {
    let env = TestEnv::new();
    let (dir, bare) = online(&env);
    env.git(&bare, &["config", "receive.denyNonFastForwards", "true"]);
    let refs = |d: &Path| env.git(d, &["for-each-ref"]);
    let before = (refs(&dir), refs(&bare));
    let e = fix_online(
        &dir,
        &store(),
        &right(),
        only(&["dev@studio.example".into()]),
    )
    .unwrap_err();
    assert!(e.to_string().contains("non è cambiato niente"), "{e}");
    assert_eq!((refs(&dir), refs(&bare)), before);
}

#[test]
fn the_history_of_the_original_project_is_left_alone() {
    let env = TestEnv::new();
    let (dir, _bare) = online(&env);
    env.git(
        &dir,
        &[
            "remote",
            "add",
            "upstream",
            "https://github.com/altri/p.git",
        ],
    );
    // `di Marta` viene dal progetto di altri, a cui nessun account può caricare.
    env.git(
        &dir,
        &["update-ref", "refs/remotes/upstream/main", "main~2"],
    );
    let found = list(&dir, &store(), &right(), true).unwrap();
    let seen: Vec<_> = found.emails.iter().map(|e| e.email.as_str()).collect();
    assert_eq!(seen, ["dev@studio.example"]);
}

#[test]
fn ai_signatures_leave_old_commits_here_and_online() {
    let env = TestEnv::new();
    let bare = env.home.join("server.git");
    env.git(&env.home, &["init", "-q", "--bare", bare.to_str().unwrap()]);
    let dir = env.repo("p", Some(bare.to_str().unwrap()));
    let me = right().commit_email;
    let sign = "\n\nCo-Authored-By: Claude <noreply@anthropic.com>";
    commit(&env, &dir, &me, &format!("caricato{sign}"));
    env.git(&dir, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    commit(
        &env,
        &dir,
        &me,
        &format!("qui{sign}\nCo-authored-by: Marta <m@altri.it>"),
    );
    commit(&env, &dir, &me, "senza firme");
    let kept = "%T|%s|%ad|%an|%ae";
    let before = log(&env, &dir, kept);

    let found = list(&dir, &store(), &right(), false).unwrap();
    assert_eq!((found.signed, found.published_signed), (1, 1));
    assert!(found.emails.is_empty());
    let strip = Change {
        emails: &[],
        signatures: true,
    };
    assert_eq!(fix(&dir, &store(), &right(), strip).unwrap().commits, 1);
    let bodies = env.git(&dir, &["log", "--format=%B"]);
    assert_eq!(bodies.matches("Claude").count(), 1, "{bodies}");
    assert!(bodies.contains("Marta"));

    assert_eq!(list(&dir, &store(), &right(), true).unwrap().signed, 1);
    assert_eq!(
        fix_online(&dir, &store(), &right(), strip).unwrap().commits,
        1
    );
    let bodies = env.git(&dir, &["log", "--format=%B", "HEAD", "origin/main"]);
    assert!(!bodies.contains("Claude"), "{bodies}");
    assert_eq!(
        env.git(&bare, &["log", "--format=%B", "main"]).trim(),
        "caricato"
    );
    assert_eq!(log(&env, &dir, kept), before);
    env.git(&dir, &["fsck", "--strict"]);
}
