mod common;

use common::TestEnv;
use ghswitch::accounts::Account;
use ghswitch::resolve::{clear_repo_account, repo_facts, set_repo_account};

fn account(name: &str) -> Account {
    Account {
        name: name.into(),
        login: format!("{name}-login"),
        commit_name: "Nome Cognome".into(),
        commit_email: format!("{name}@example.com"),
        owners: vec![],
    }
}

#[test]
fn empty_repo_without_commits_or_remote() {
    let env = TestEnv::new();
    let dir = env.repo("vuoto", None);
    let facts = repo_facts(&env.git_at(&dir));
    assert_eq!(facts.explicit, None);
    assert!(facts.remotes.is_empty());
}

#[test]
fn empty_repo_with_remote_reads_it() {
    let env = TestEnv::new();
    let dir = env.repo("r", Some("https://github.com/devstudio/x.git"));
    let facts = repo_facts(&env.git_at(&dir));
    assert_eq!(
        facts.remotes,
        vec![(
            "origin".to_string(),
            "https://github.com/devstudio/x.git".to_string()
        )]
    );
}

#[test]
fn reads_explicit_account_and_all_remotes() {
    let env = TestEnv::new();
    let dir = env.repo("r", Some("https://github.com/devstudio/x"));
    env.git(
        &dir,
        &["remote", "add", "upstream", "git@github.com:elenab/x.git"],
    );
    env.git(&dir, &["config", "ghswitch.account", "personale"]);
    let facts = repo_facts(&env.git_at(&dir));
    assert_eq!(facts.explicit.as_deref(), Some("personale"));
    assert_eq!(facts.remotes.len(), 2);
    assert!(
        facts
            .remotes
            .contains(&("upstream".into(), "git@github.com:elenab/x.git".into()))
    );
}

#[test]
fn detached_head() {
    let env = TestEnv::new();
    let dir = env.repo("r", Some("https://github.com/devstudio/x"));
    env.commit_empty(&dir, "uno");
    env.git(&dir, &["checkout", "-q", "--detach"]);
    let facts = repo_facts(&env.git_at(&dir));
    assert_eq!(facts.remotes.len(), 1);
    assert_eq!(facts.explicit, None);
}

#[test]
fn linked_worktree_where_dot_git_is_a_file() {
    let env = TestEnv::new();
    let dir = env.repo("r", Some("https://github.com/devstudio/x"));
    env.git(&dir, &["config", "ghswitch.account", "dev"]);
    env.commit_empty(&dir, "uno");
    let wt = env.work.join("wt");
    env.git(
        &dir,
        &["worktree", "add", "-q", wt.to_str().unwrap(), "-b", "altro"],
    );
    assert!(wt.join(".git").is_file());

    let git = env.git_at(&wt);
    let facts = repo_facts(&git);
    assert_eq!(facts.explicit.as_deref(), Some("dev"));
    assert_eq!(facts.remotes.len(), 1);
    assert!(git.is_repo());
    assert_eq!(git.toplevel().unwrap(), wt);
    assert_eq!(git.common_dir().unwrap(), dir.join(".git"));
}

#[test]
fn outside_a_repo_nothing_panics() {
    let env = TestEnv::new();
    let git = env.git_at(&env.work);
    assert!(!git.is_repo());
    let facts = repo_facts(&git);
    assert_eq!(facts.explicit, None);
    assert!(facts.remotes.is_empty());
    assert!(git.toplevel().is_err());
    assert!(git.common_dir().is_err());
}

#[test]
fn config_get_set_unset_local() {
    let env = TestEnv::new();
    let dir = env.repo("r", None);
    let git = env.git_at(&dir);
    assert_eq!(git.config_get_local("ghswitch.account"), None);
    git.config_set_local("ghswitch.account", "dev").unwrap();
    assert_eq!(
        git.config_get_local("ghswitch.account").as_deref(),
        Some("dev")
    );
    git.config_unset_local("ghswitch.account").unwrap();
    assert_eq!(git.config_get_local("ghswitch.account"), None);
    // togliere una chiave assente non è un errore
    git.config_unset_local("ghswitch.account").unwrap();
}

#[test]
fn config_get_local_ignores_global_config() {
    let env = TestEnv::new();
    std::fs::write(&env.gitconfig, "[ghswitch]\n\taccount = globale\n").unwrap();
    let dir = env.repo("r", None);
    assert_eq!(env.git_at(&dir).config_get_local("ghswitch.account"), None);
}

#[test]
fn run_stdin_feeds_git() {
    let env = TestEnv::new();
    let dir = env.repo("r", None);
    std::fs::write(dir.join("f.txt"), "ciao\n").unwrap();
    let expected = env.git(&dir, &["hash-object", "f.txt"]);
    let out = env
        .git_at(&dir)
        .run_stdin(&["hash-object", "--stdin"], b"ciao\n")
        .unwrap();
    assert_eq!(out.trim(), expected);
}

#[test]
fn run_reports_stderr_on_failure() {
    let env = TestEnv::new();
    let dir = env.repo("r", None);
    let e = env
        .git_at(&dir)
        .run(&["rev-parse", "--verify", "refs/heads/inesistente"])
        .unwrap_err();
    assert!(e.to_string().contains("rev-parse"), "{e}");
}

#[test]
fn set_and_clear_repo_account() {
    let env = TestEnv::new();
    let dir = env.repo("r", Some("https://github.com/devstudio/x"));
    let git = env.git_at(&dir);
    set_repo_account(&git, &account("dev")).unwrap();
    assert_eq!(
        env.git(&dir, &["config", "--local", "ghswitch.account"]),
        "dev"
    );
    assert_eq!(
        env.git(&dir, &["config", "--local", "user.name"]),
        "Nome Cognome"
    );
    assert_eq!(
        env.git(&dir, &["config", "--local", "user.email"]),
        "dev@example.com"
    );
    assert_eq!(repo_facts(&git).explicit.as_deref(), Some("dev"));

    clear_repo_account(&git).unwrap();
    assert_eq!(repo_facts(&git).explicit, None);
    assert_eq!(git.config_get_local("user.name"), None);
    assert_eq!(git.config_get_local("user.email"), None);
    // idempotente, e il remote resta
    clear_repo_account(&git).unwrap();
    assert_eq!(git.remotes().len(), 1);
}

#[test]
fn seed_helpers_write_where_the_binary_looks() {
    let env = TestEnv::new();
    env.seed_accounts(&[account("dev")], Some("dev"));
    env.seed_token("dev", "ghp_finto");
    let accounts = std::fs::read_to_string(env.config_dir.join("accounts.toml")).unwrap();
    assert!(accounts.contains("default = \"dev\""));
    assert!(!accounts.contains("ghp_finto"));
    assert!(
        std::fs::read_to_string(&env.token_file)
            .unwrap()
            .contains("ghp_finto")
    );
    // il binario parte con l'ambiente isolato
    env.cmd().arg("--version").assert().success();
}
