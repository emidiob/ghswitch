mod common;

use common::TestEnv;
use ghswitch::accounts::Account;
use predicates::prelude::*;

fn account(name: &str, email: &str, owners: &[&str]) -> Account {
    Account {
        name: name.into(),
        login: format!("{name}-login"),
        commit_name: format!("Nome {name}"),
        commit_email: email.into(),
        owners: owners.iter().map(|o| o.to_string()).collect(),
    }
}

/// dev → devstudio (predefinito), fm → fm-owner.
fn seeded() -> TestEnv {
    let env = TestEnv::new();
    env.seed_accounts(
        &[
            account("dev", "dev@studio.example", &["devstudio"]),
            account("fm", "info@fm.example", &["fm-owner"]),
        ],
        Some("dev"),
    );
    env
}

#[test]
fn use_name_sets_local_identity_and_status_says_chosen() {
    let env = seeded();
    let repo = env.repo("p", Some("https://github.com/devstudio/p.git"));
    env.cmd()
        .current_dir(&repo)
        .args(["use", "fm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("fm"));
    assert_eq!(env.git(&repo, &["config", "user.email"]), "info@fm.example");
    assert_eq!(env.git(&repo, &["config", "ghswitch.account"]), "fm");
    env.cmd()
        .current_dir(&repo)
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Questo progetto → fm (scelto da te) · Nome fm <info@fm.example>",
        ))
        .stdout(predicate::str::contains(
            "Remote: https://github.com/devstudio/p.git",
        ))
        .stdout(predicate::str::contains("⚠").not());
}

#[test]
fn use_auto_returns_to_owner_rule() {
    let env = seeded();
    let repo = env.repo("p", Some("https://github.com/devstudio/p.git"));
    env.cmd()
        .current_dir(&repo)
        .args(["use", "fm"])
        .assert()
        .success();
    env.cmd()
        .current_dir(&repo)
        .args(["use", "--auto"])
        .assert()
        .success();
    assert!(
        env.git_at(&repo)
            .config_get_local("ghswitch.account")
            .is_none()
    );
    assert!(env.git_at(&repo).config_get_local("user.email").is_none());
    env.cmd()
        .current_dir(&repo)
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains("dev (proprietario devstudio)"));
}

#[test]
fn use_without_name_asks_with_the_list() {
    let env = seeded();
    let repo = env.repo("p", None);
    env.cmd()
        .current_dir(&repo)
        .env("GHSWITCH_TEST_ANSWERS", "1")
        .arg("use")
        .assert()
        .success();
    assert_eq!(env.git(&repo, &["config", "ghswitch.account"]), "fm");
}

#[test]
fn use_without_name_and_cannot_ask_fails_telling_to_pass_the_name() {
    let env = seeded();
    let repo = env.repo("p", None);
    env.cmd()
        .current_dir(&repo)
        .arg("use")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("passa il nome").and(predicate::str::contains("dev, fm")));
    assert!(
        env.git_at(&repo)
            .config_get_local("ghswitch.account")
            .is_none()
    );
}

#[test]
fn use_unknown_name_lists_available_accounts() {
    let env = seeded();
    let repo = env.repo("p", None);
    env.cmd()
        .current_dir(&repo)
        .args(["use", "boh"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("\"boh\"").and(predicate::str::contains("dev, fm")));
}

#[test]
fn use_name_and_auto_together_are_rejected() {
    let env = seeded();
    let repo = env.repo("p", None);
    env.cmd()
        .current_dir(&repo)
        .args(["use", "fm", "--auto"])
        .assert()
        .failure();
}

#[test]
fn use_and_status_outside_a_repo_fail_in_italian() {
    let env = seeded();
    for args in [vec!["use", "fm"], vec!["use", "--auto"], vec!["status"]] {
        env.cmd()
            .current_dir(&env.work)
            .args(&args)
            .assert()
            .code(1)
            .stderr(predicate::str::contains("Non sei in un progetto git"));
    }
}

#[test]
fn status_works_in_an_empty_repo_without_remotes() {
    let env = seeded();
    let repo = env.repo("vuoto", None);
    env.cmd()
        .current_dir(&repo)
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Questo progetto → dev (predefinito) · Nome dev <dev@studio.example>",
        ))
        .stdout(predicate::str::contains("Remote: nessuno"));
}

#[test]
fn status_warns_when_effective_identity_differs() {
    let env = seeded();
    let repo = env.repo("p", Some("https://github.com/devstudio/p.git"));
    // Il proprietario dice dev, ma il repo ha un'email locale diversa.
    env.git(&repo, &["config", "user.name", "Altro"]);
    env.git(&repo, &["config", "user.email", "Altro@Esempio.it"]);
    env.cmd()
        .current_dir(&repo)
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "⚠ i commit userebbero Altro@Esempio.it",
        ));
}

#[test]
fn status_compares_emails_case_insensitively() {
    let env = seeded();
    let repo = env.repo("p", Some("https://github.com/devstudio/p.git"));
    env.git(&repo, &["config", "user.name", "X"]);
    env.git(&repo, &["config", "user.email", "DEV@Studio.EXAMPLE"]);
    env.cmd()
        .current_dir(&repo)
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains("⚠").not());
}

#[test]
fn status_unknown_owner_and_no_default_print_the_command_to_run() {
    let env = seeded();
    let repo = env.repo("p", Some("https://github.com/sconosciuto/p.git"));
    env.cmd()
        .current_dir(&repo)
        .arg("status")
        .assert()
        .success()
        .stdout(
            predicate::str::contains("sconosciuto")
                .and(predicate::str::contains("ghswitch use <nome>")),
        )
        .stdout(predicate::str::contains(
            "Remote: https://github.com/sconosciuto/p.git",
        ));

    let env = TestEnv::new();
    env.seed_accounts(
        &[account("dev", "dev@studio.example", &["devstudio"])],
        None,
    );
    let repo = env.repo("q", None);
    env.cmd()
        .current_dir(&repo)
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains("ghswitch default <nome>"));
}

#[test]
fn status_in_a_linked_worktree_works() {
    let env = seeded();
    let repo = env.repo("main", Some("https://github.com/devstudio/p.git"));
    env.commit_empty(&repo, "uno");
    let wt = env.work.join("wt");
    env.git(
        &repo,
        &["worktree", "add", "-q", wt.to_str().unwrap(), "-b", "altro"],
    );
    env.cmd()
        .current_dir(&wt)
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains("dev (proprietario devstudio)"));
}

#[test]
fn status_warns_when_no_identity_is_configured() {
    let env = seeded();
    let repo = env.repo("p", Some("https://github.com/devstudio/p.git"));
    // useConfigOnly: git non indovina l'identità da utente/host, quindi `git var` fallisce.
    env.git(&repo, &["config", "user.useConfigOnly", "true"]);
    env.cmd()
        .current_dir(&repo)
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "⚠ non c'è un'identità git configurata",
        ));
}

#[test]
fn status_leaves_a_local_identity_alone_without_a_github_remote() {
    let env = seeded();
    let repo = env.repo("p", Some("https://gitlab.example.com/lavoro/p.git"));
    env.git(&repo, &["config", "user.name", "Lavoro"]);
    env.git(&repo, &["config", "user.email", "io@lavoro.example"]);
    env.cmd()
        .current_dir(&repo)
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "identità locale lasciata com'è (nessun remote GitHub)",
        ))
        .stdout(predicate::str::contains("io@lavoro.example"))
        .stdout(predicate::str::contains("predefinito").not())
        .stdout(predicate::str::contains("⚠").not());
}

#[test]
fn status_reports_a_pinned_account_that_no_longer_exists() {
    let env = seeded();
    let repo = env.repo("p", Some("https://github.com/devstudio/p.git"));
    env.git(&repo, &["config", "ghswitch.account", "sparito"]);
    env.cmd()
        .current_dir(&repo)
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "ghswitch.account=sparito non esiste più: ghswitch use <account>",
        ));
}
