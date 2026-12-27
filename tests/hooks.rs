//! Hook globali: passaggio verso gli hook del repo, Git LFS, garanzia d'identità al commit.
mod common;

use common::TestEnv;
use ghswitch::accounts::Account;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn account(name: &str, login: &str, email: &str, owners: &[&str]) -> Account {
    Account {
        name: name.into(),
        login: login.into(),
        commit_name: format!("Nome {name}"),
        commit_email: email.into(),
        owners: owners.iter().map(|o| o.to_string()).collect(),
    }
}

/// dev → devstudio; personale → elenab (predefinito). `setup --yes` fatto.
fn installed() -> TestEnv {
    let env = TestEnv::new();
    env.seed_accounts(
        &[
            account("dev", "devstudio", "dev@studio.example", &["devstudio"]),
            account("personale", "elenab", "elena@example.com", &["elenab"]),
        ],
        Some("personale"),
    );
    env.cmd().args(["setup", "--yes"]).assert().success();
    env
}

/// `git -C dir args` nell'ambiente isolato, senza pretendere successo; `envs` in più.
fn git_out(env: &TestEnv, dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    env.git_stdin_env(dir, args, "", envs)
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// Scrive un hook del repo (`.git/hooks/<name>`) eseguibile.
fn repo_hook(repo: &Path, name: &str, body: &str) {
    let path = repo.join(".git").join("hooks").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    make_executable(&path);
}

fn make_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// Commit vuoto con l'identità della config (niente `-c`): passa dal `pre-commit` di ghswitch.
fn commit(env: &TestEnv, dir: &Path, msg: &str) -> Output {
    git_out(env, dir, &["commit", "-q", "--allow-empty", "-m", msg], &[])
}

fn assert_ok(o: &Output) {
    assert!(o.status.success(), "fallito: {}", stderr(o));
    assert!(!stderr(o).contains("panicked"), "{}", stderr(o));
}

fn sq(p: &Path) -> String {
    format!("'{}'", p.display())
}

#[test]
fn setup_installs_every_shim_and_points_hooks_path_to_them() {
    let env = installed();
    let dir = env.config_dir.join("hooks");
    for name in ghswitch::hooks::ALL_HOOKS {
        let p = dir.join(name);
        assert!(p.is_file(), "manca {name}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o755,
                "{name}"
            );
        }
    }
    let repo = env.repo("r", None);
    let hp = env.git(&repo, &["config", "core.hooksPath"]);
    assert_eq!(Path::new(&hp), dir);
}

#[test]
fn uninstall_removes_hooks_path_but_leaves_the_scripts() {
    let env = installed();
    env.cmd().arg("uninstall").assert().success();
    assert!(
        !std::fs::read_to_string(&env.gitconfig)
            .unwrap()
            .contains("hooksPath")
    );
    assert!(env.config_dir.join("hooks").join("pre-commit").is_file());
}

#[test]
fn repo_post_commit_hook_still_runs() {
    let env = installed();
    let repo = env.repo("r", None);
    let marker = env.work.join("post-commit-ran");
    repo_hook(&repo, "post-commit", &format!("touch {}", sq(&marker)));
    assert_ok(&commit(&env, &repo, "uno"));
    assert!(marker.exists());
}

#[test]
fn repo_pre_commit_can_block() {
    let env = installed();
    let repo = env.repo("r", None);
    repo_hook(&repo, "pre-commit", "echo bloccato-dal-repo >&2; exit 1");
    let o = commit(&env, &repo, "uno");
    assert!(!o.status.success());
    assert!(stderr(&o).contains("bloccato-dal-repo"));
    assert!(
        git_out(&env, &repo, &["rev-parse", "--verify", "-q", "HEAD"], &[])
            .stdout
            .is_empty()
    );
}

#[test]
fn repo_hook_receives_the_arguments() {
    let env = installed();
    let repo = env.repo("r", None);
    let log = env.work.join("args");
    repo_hook(
        &repo,
        "commit-msg",
        &format!("echo \"$#:$1\" > {}", sq(&log)),
    );
    assert_ok(&commit(&env, &repo, "uno"));
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(
        text.starts_with("1:") && text.trim_end().ends_with("COMMIT_EDITMSG"),
        "{text}"
    );
}

#[test]
fn worktree_uses_common_hooks() {
    let env = installed();
    let repo = env.repo("r", None);
    assert_ok(&commit(&env, &repo, "uno"));
    let marker = env.work.join("wt-post-commit");
    repo_hook(&repo, "post-commit", &format!("touch {}", sq(&marker)));
    let wt = env.work.join("wt");
    env.git(&repo, &["worktree", "add", "-q", wt.to_str().unwrap()]);
    let _ = std::fs::remove_file(&marker);
    assert_ok(&commit(&env, &wt, "nel worktree"));
    assert!(marker.exists());
}

fn bare_remote(env: &TestEnv) -> (PathBuf, String) {
    let bare = env.work.join("remote.git");
    env.git(
        &env.work,
        &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()],
    );
    let url = format!("file://{}", bare.display());
    (bare, url)
}

#[test]
fn pre_push_stdin_passed_to_repo_hook() {
    let env = installed();
    let repo = env.repo("r", None);
    let (_bare, url) = bare_remote(&env);
    env.git(&repo, &["remote", "add", "dest", &url]);
    assert_ok(&commit(&env, &repo, "uno"));
    let got = env.work.join("pre-push-stdin");
    let args = env.work.join("pre-push-args");
    repo_hook(
        &repo,
        "pre-push",
        &format!("echo \"$1 $2\" > {}; cat > {}", sq(&args), sq(&got)),
    );
    assert_ok(&git_out(&env, &repo, &["push", "-q", "dest", "main"], &[]));
    let text = std::fs::read_to_string(&got).unwrap();
    assert!(text.starts_with("refs/heads/main "), "{text}");
    assert_eq!(text.lines().count(), 1);
    assert_eq!(
        std::fs::read_to_string(&args).unwrap().trim_end(),
        format!("dest {url}")
    );
}

#[test]
fn repo_pre_push_can_block() {
    let env = installed();
    let repo = env.repo("r", None);
    let (_bare, url) = bare_remote(&env);
    env.git(&repo, &["remote", "add", "dest", &url]);
    assert_ok(&commit(&env, &repo, "uno"));
    repo_hook(&repo, "pre-push", "cat >/dev/null; exit 3");
    let o = git_out(&env, &repo, &["push", "-q", "dest", "main"], &[]);
    assert!(!o.status.success());
}

#[test]
fn push_to_checkout_default_still_updates_the_worktree() {
    let env = installed();
    let target = env.repo("target", None);
    assert_ok(&commit(&env, &target, "base"));
    env.git(
        &target,
        &["config", "receive.denyCurrentBranch", "updateInstead"],
    );
    let src = env.work.join("src");
    env.git(
        &env.work,
        &[
            "clone",
            "-q",
            target.to_str().unwrap(),
            src.to_str().unwrap(),
        ],
    );
    std::fs::write(src.join("nuovo.txt"), "ciao\n").unwrap();
    env.git(&src, &["add", "nuovo.txt"]);
    assert_ok(&commit(&env, &src, "aggiunge"));
    assert_ok(&git_out(&env, &src, &["push", "-q", "origin", "main"], &[]));
    assert_eq!(
        std::fs::read_to_string(target.join("nuovo.txt")).unwrap(),
        "ciao\n"
    );
}

#[test]
fn wrong_identity_never_committed_silently() {
    let env = installed();
    let repo = env.repo("r", Some("https://github.com/devstudio/x.git"));
    env.git(&repo, &["config", "user.email", "wrong@x"]);
    let o = commit(&env, &repo, "uno");
    if o.status.success() {
        assert_eq!(
            env.git(&repo, &["log", "-1", "--format=%ae"]),
            "dev@studio.example"
        );
    } else {
        assert!(stderr(&o).contains("rilancia il commit"), "{}", stderr(&o));
        assert!(
            stderr(&o).contains("Identità corretta in dev (dev@studio.example)"),
            "{}",
            stderr(&o)
        );
        assert_ok(&commit(&env, &repo, "uno"));
        assert_eq!(
            env.git(&repo, &["log", "-1", "--format=%ae"]),
            "dev@studio.example"
        );
    }
    // Correzione automatica: solo nome ed email, nessun account fissato sul repo.
    assert!(
        git_out(&env, &repo, &["config", "--local", "ghswitch.account"], &[])
            .stdout
            .is_empty()
    );
}

#[test]
fn explicit_author_is_respected_with_a_warning() {
    let env = installed();
    let repo = env.repo("r", Some("https://github.com/devstudio/x.git"));
    let o = git_out(
        &env,
        &repo,
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "a mano",
            "--author",
            "Altro <altro@example.com>",
        ],
        &[],
    );
    assert_ok(&o);
    assert_eq!(
        env.git(&repo, &["log", "-1", "--format=%ae"]),
        "altro@example.com"
    );
    assert!(stderr(&o).contains("dev@studio.example"), "{}", stderr(&o));

    let o = git_out(
        &env,
        &repo,
        &["commit", "-q", "--allow-empty", "-m", "env"],
        &[("GIT_AUTHOR_EMAIL", "env@example.com")],
    );
    assert_ok(&o);
    assert_eq!(
        env.git(&repo, &["log", "-1", "--format=%ae"]),
        "env@example.com"
    );
}

#[test]
fn unknown_owner_asks_like_the_credential_helper() {
    let env = installed();
    let repo = env.repo("r", Some("https://github.com/sconosciuto/x.git"));
    // Voce 0 = dev. L'identità globale (personale) è diversa: corretta e commit fermato.
    let o = git_out(
        &env,
        &repo,
        &["commit", "-q", "--allow-empty", "-m", "uno"],
        &[("GHSWITCH_TEST_ANSWERS", "0")],
    );
    assert!(!o.status.success());
    assert!(stderr(&o).contains("rilancia il commit"), "{}", stderr(&o));
    assert_eq!(
        env.git(&repo, &["config", "--local", "ghswitch.account"]),
        "dev"
    );
    assert_ok(&commit(&env, &repo, "uno"));
    assert_eq!(
        env.git(&repo, &["log", "-1", "--format=%ae"]),
        "dev@studio.example"
    );
}

#[test]
fn unknown_owner_without_answer_blocks() {
    let env = installed();
    let repo = env.repo("r", Some("https://github.com/sconosciuto/x.git"));
    let o = commit(&env, &repo, "uno");
    assert!(!o.status.success());
    assert!(stderr(&o).contains("ghswitch use"), "{}", stderr(&o));
}

#[test]
fn no_default_blocks_with_the_default_command() {
    let env = installed();
    // Toglie il predefinito dopo `setup`.
    let text = std::fs::read_to_string(env.config_dir.join("accounts.toml")).unwrap();
    let text: String = text
        .lines()
        .filter(|l| !l.starts_with("default"))
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(env.config_dir.join("accounts.toml"), text).unwrap();
    let repo = env.repo("r", None);
    let o = commit(&env, &repo, "uno");
    assert!(!o.status.success());
    assert!(stderr(&o).contains("ghswitch default"), "{}", stderr(&o));
}

#[test]
fn missing_binary_does_not_block() {
    let env = TestEnv::new();
    env.seed_accounts(
        &[account(
            "personale",
            "elenab",
            "elena@example.com",
            &["elenab"],
        )],
        Some("personale"),
    );
    env.cmd()
        .env("GHSWITCH_BIN", "/nonexistent/ghswitch")
        .args(["setup", "--yes"])
        .assert()
        .success();
    let repo = env.repo("r", None);
    let marker = env.work.join("repo-pre-commit");
    repo_hook(&repo, "pre-commit", &format!("touch {}", sq(&marker)));
    let o = commit(&env, &repo, "uno");
    assert_ok(&o);
    assert!(
        stderr(&o).contains("ghswitch non trovato"),
        "{}",
        stderr(&o)
    );
    assert!(marker.exists());

    // L'esito dell'hook del repo resta rispettato.
    repo_hook(&repo, "pre-commit", "exit 1");
    assert!(!commit(&env, &repo, "due").status.success());
}

/// Cartella con un finto `git-lfs` che scrive i suoi argomenti (e lo stdin) in `log`.
fn fake_lfs(env: &TestEnv) -> (PathBuf, PathBuf) {
    let bin = env.work.join("fakebin");
    std::fs::create_dir_all(&bin).unwrap();
    let log = env.work.join("lfs.log");
    let script = bin.join("git-lfs");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$@\" >> {}\nif [ \"$1\" = pre-push ]; then cat >> {}; fi\n",
            sq(&log),
            sq(&log)
        ),
    )
    .unwrap();
    make_executable(&script);
    (bin, log)
}

fn path_with(dir: &Path) -> String {
    format!(
        "{}:{}",
        dir.display(),
        std::env::var("PATH").unwrap_or_default()
    )
}

#[test]
fn lfs_called_when_repo_uses_lfs() {
    let env = installed();
    let (bin, log) = fake_lfs(&env);
    let path = path_with(&bin);
    let repo = env.repo("r", None);
    std::fs::write(
        repo.join(".gitattributes"),
        "*.bin filter=lfs diff=lfs merge=lfs -text\n",
    )
    .unwrap();
    assert_ok(&git_out(
        &env,
        &repo,
        &["commit", "-q", "--allow-empty", "-m", "uno"],
        &[("PATH", &path)],
    ));
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.lines().any(|l| l == "post-commit"), "{text}");

    let (_bare, url) = bare_remote(&env);
    env.git(&repo, &["remote", "add", "dest", &url]);
    assert_ok(&git_out(
        &env,
        &repo,
        &["push", "-q", "dest", "main"],
        &[("PATH", &path)],
    ));
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains(&format!("pre-push dest {url}")), "{text}");
    assert!(
        text.contains("refs/heads/main "),
        "lo stdin arriva anche a git lfs: {text}"
    );
}

#[test]
fn lfs_not_called_without_lfs() {
    let env = installed();
    let (bin, log) = fake_lfs(&env);
    let repo = env.repo("r", None);
    assert_ok(&git_out(
        &env,
        &repo,
        &["commit", "-q", "--allow-empty", "-m", "uno"],
        &[("PATH", &path_with(&bin))],
    ));
    assert!(!log.exists());
}

#[test]
fn missing_git_lfs_blocks_only_pre_push() {
    let env = installed();
    let repo = env.repo("r", None);
    std::fs::write(repo.join(".gitattributes"), "*.bin filter=lfs\n").unwrap();
    let path = isolated_path_with_only_git(&env);
    let o = git_out(
        &env,
        &repo,
        &["commit", "-q", "--allow-empty", "-m", "uno"],
        &[("PATH", &path)],
    );
    assert_ok(&o);
    assert!(
        stderr(&o).contains("'git-lfs' was not found"),
        "{}",
        stderr(&o)
    );

    let (_bare, url) = bare_remote(&env);
    env.git(&repo, &["remote", "add", "dest", &url]);
    let o = git_out(
        &env,
        &repo,
        &["push", "-q", "dest", "main"],
        &[("PATH", &path)],
    );
    assert!(!o.status.success());
    assert!(
        stderr(&o).contains("'git-lfs' was not found"),
        "{}",
        stderr(&o)
    );
}

/// Un PATH con una sola cartella che contiene solo un link a `git` (niente git-lfs del sistema).
fn isolated_path_with_only_git(env: &TestEnv) -> String {
    let out = Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    let git = String::from_utf8(out.stdout).unwrap().trim().to_string();
    let dir = env.work.join("only-git");
    std::fs::create_dir_all(&dir).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&git, dir.join("git")).unwrap();
    dir.display().to_string()
}

#[test]
fn no_crash_on_empty_repo_first_commit() {
    let env = installed();
    let repo = env.repo("r", Some("https://github.com/devstudio/x.git"));
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    env.git(&repo, &["add", "a.txt"]);
    let o = git_out(&env, &repo, &["commit", "-q", "-m", "primo"], &[]);
    assert!(!stderr(&o).contains("panicked"), "{}", stderr(&o));
    if !o.status.success() {
        assert!(stderr(&o).contains("rilancia il commit"), "{}", stderr(&o));
        assert_ok(&git_out(&env, &repo, &["commit", "-q", "-m", "primo"], &[]));
    }
    assert_eq!(
        env.git(&repo, &["log", "-1", "--format=%ae"]),
        "dev@studio.example"
    );
}

#[test]
fn shim_handles_spaces_and_quotes_in_the_binary_path() {
    let env = installed();
    let odd = env.work.join("cartella con spazi e l'apice");
    std::fs::create_dir_all(&odd).unwrap();
    let fake = odd.join("ghswitch");
    let log = env.work.join("fake-bin.log");
    std::fs::write(&fake, format!("#!/bin/sh\necho \"$@\" >> {}\n", sq(&log))).unwrap();
    make_executable(&fake);
    let shim = ghswitch::hooks::render_shim("post-commit", &fake);
    let shim_path = env.work.join("shim-post-commit");
    std::fs::write(&shim_path, shim).unwrap();
    let repo = env.repo("r", None);
    let o = Command::new("sh")
        .arg(&shim_path)
        .arg("a b")
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "hook post-commit a b\n"
    );
}

#[test]
fn hooks_install_chains_into_a_local_hooks_path() {
    let env = installed();
    let repo = env.repo("r", Some("https://github.com/devstudio/x.git"));
    env.git(&repo, &["config", "user.email", "wrong@x"]);
    let husky = repo.join(".husky");
    std::fs::create_dir_all(&husky).unwrap();
    let marker = env.work.join("husky-pre-commit");
    std::fs::write(
        husky.join("pre-commit"),
        format!("#!/bin/sh\ntouch {}\n", sq(&marker)),
    )
    .unwrap();
    make_executable(&husky.join("pre-commit"));
    env.git(&repo, &["config", "core.hooksPath", ".husky"]);
    // Senza ghswitch nel hooksPath locale l'identità sbagliata passerebbe.
    env.cmd()
        .current_dir(&repo)
        .env("GHSWITCH_TEST_ANSWERS", "y")
        .args(["hooks", "install"])
        .assert()
        .success();
    let text = std::fs::read_to_string(husky.join("pre-commit")).unwrap();
    assert!(text.starts_with("#!/bin/sh\n"), "{text}");
    assert!(text.contains("hook pre-commit \"$@\" || exit $?"), "{text}");
    assert!(husky.join("pre-push").is_file());
    // Idempotente.
    env.cmd()
        .current_dir(&repo)
        .env("GHSWITCH_TEST_ANSWERS", "y")
        .args(["hooks", "install"])
        .assert()
        .success();
    assert_eq!(
        std::fs::read_to_string(husky.join("pre-commit")).unwrap(),
        text
    );

    // `.git/hooks` non deve partire quando git usa la cartella locale.
    let stale = env.work.join("stale-git-hook");
    repo_hook(&repo, "pre-commit", &format!("touch {}", sq(&stale)));
    let o = commit(&env, &repo, "uno");
    assert!(stderr(&o).contains("rilancia il commit"), "{}", stderr(&o));
    assert_ok(&commit(&env, &repo, "uno"));
    assert!(marker.exists());
    assert!(!stale.exists());
    assert_eq!(
        env.git(&repo, &["log", "-1", "--format=%ae"]),
        "dev@studio.example"
    );
}

#[test]
fn hooks_install_without_confirmation_changes_nothing() {
    let env = installed();
    let repo = env.repo("r", None);
    std::fs::create_dir_all(repo.join(".husky")).unwrap();
    env.git(&repo, &["config", "core.hooksPath", ".husky"]);
    env.cmd()
        .current_dir(&repo)
        .args(["hooks", "install"])
        .assert()
        .failure();
    assert!(!repo.join(".husky").join("pre-commit").exists());
}

#[test]
fn setup_warns_about_an_existing_global_hooks_path() {
    let env = TestEnv::new();
    env.seed_accounts(
        &[account(
            "personale",
            "elenab",
            "elena@example.com",
            &["elenab"],
        )],
        Some("personale"),
    );
    std::fs::write(&env.gitconfig, "[core]\n\thooksPath = /altri/hook\n").unwrap();
    env.cmd()
        .args(["setup", "--yes"])
        .assert()
        .success()
        .stdout(predicates::str::contains("core.hooksPath = /altri/hook"));
    // Un secondo setup non avvisa per la cartella di ghswitch stessa.
    let out = env.cmd().args(["setup", "--yes"]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(text.matches("Attenzione").count(), 1, "{text}");
}

#[test]
fn setup_restores_scripts_overwritten_by_someone_else() {
    let env = installed();
    let shim = env.config_dir.join("hooks").join("pre-push");
    let original = std::fs::read_to_string(&shim).unwrap();
    std::fs::write(&shim, "#!/bin/sh\ngit lfs pre-push \"$@\"\n").unwrap();
    env.cmd().args(["setup", "--yes"]).assert().success();
    assert_eq!(std::fs::read_to_string(&shim).unwrap(), original);
}

#[test]
fn automatic_fix_follows_the_remote_later() {
    let env = installed();
    // Identità globale diversa da quella del predefinito (personale).
    env.git(
        &env.work,
        &["config", "--global", "user.email", "altro@example.com"],
    );
    let repo = env.repo("r", None);
    let o = commit(&env, &repo, "uno");
    assert!(
        stderr(&o).contains("Identità corretta in personale (elena@example.com)"),
        "{}",
        stderr(&o)
    );
    assert_eq!(
        env.git(&repo, &["config", "--local", "user.email"]),
        "elena@example.com"
    );
    assert!(
        git_out(&env, &repo, &["config", "--local", "ghswitch.account"], &[])
            .stdout
            .is_empty()
    );
    assert_ok(&commit(&env, &repo, "uno"));
    assert_eq!(
        env.git(&repo, &["log", "-1", "--format=%ae"]),
        "elena@example.com"
    );

    // Poi il repo va su GitHub sotto devstudio: la regola segue il proprietario.
    env.git(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/devstudio/x.git",
        ],
    );
    let o = commit(&env, &repo, "due");
    assert!(
        stderr(&o).contains("Identità corretta in dev (dev@studio.example)"),
        "{}",
        stderr(&o)
    );
    assert_ok(&commit(&env, &repo, "due"));
    assert_eq!(
        env.git(&repo, &["log", "-1", "--format=%ae"]),
        "dev@studio.example"
    );
    assert!(
        git_out(&env, &repo, &["config", "--local", "ghswitch.account"], &[])
            .stdout
            .is_empty()
    );
}

#[test]
fn non_github_repo_with_its_own_local_identity_is_left_alone() {
    let env = installed();
    let repo = env.repo("r", Some("https://gitlab.com/lavoro/x.git"));
    env.git(&repo, &["config", "user.email", "io@lavoro.it"]);
    let o = commit(&env, &repo, "uno");
    assert_ok(&o);
    assert_eq!(stderr(&o), "");
    assert_eq!(
        env.git(&repo, &["log", "-1", "--format=%ae"]),
        "io@lavoro.it"
    );
    assert_eq!(
        env.git(&repo, &["config", "--local", "user.email"]),
        "io@lavoro.it"
    );
}

#[test]
fn merge_commit_with_wrong_identity_is_fixed_too() {
    let env = installed();
    let repo = env.repo("r", Some("https://github.com/devstudio/x.git"));
    env.git(&repo, &["config", "user.email", "dev@studio.example"]);
    assert_ok(&commit(&env, &repo, "base"));
    env.git(&repo, &["checkout", "-q", "-b", "lato"]);
    assert_ok(&commit(&env, &repo, "lato"));
    env.git(&repo, &["checkout", "-q", "main"]);
    assert_ok(&commit(&env, &repo, "main"));
    env.git(&repo, &["config", "user.email", "wrong@x"]);

    let o = git_out(&env, &repo, &["merge", "-q", "--no-edit", "lato"], &[]);
    assert!(
        !o.status.success(),
        "il merge con l'identità sbagliata non deve passare"
    );
    assert!(
        stderr(&o).contains("Identità corretta in dev (dev@studio.example)"),
        "{}",
        stderr(&o)
    );
    assert_eq!(
        env.git(&repo, &["config", "--local", "user.email"]),
        "dev@studio.example"
    );
    // Si conclude il merge (o lo si rifà) con l'identità corretta.
    let merging = repo.join(".git").join("MERGE_HEAD").exists();
    let o = if merging {
        git_out(&env, &repo, &["commit", "-q", "--no-edit"], &[])
    } else {
        git_out(&env, &repo, &["merge", "-q", "--no-edit", "lato"], &[])
    };
    assert_ok(&o);
    assert_eq!(
        env.git(&repo, &["log", "-1", "--format=%ae %p"])
            .split(' ')
            .count(),
        3,
        "è un merge"
    );
    assert_eq!(
        env.git(&repo, &["log", "-1", "--format=%ae"]),
        "dev@studio.example"
    );
}

#[test]
fn repo_hooks_without_shebang_still_run() {
    let env = installed();
    let repo = env.repo("r", None);
    let handled = env.work.join("post-commit-no-shebang");
    let plain = env.work.join("commit-msg-no-shebang");
    for (name, marker) in [("post-commit", &handled), ("commit-msg", &plain)] {
        let path = repo.join(".git").join("hooks").join(name);
        std::fs::write(&path, format!("touch {}\n", sq(marker))).unwrap();
        make_executable(&path);
    }
    assert_ok(&commit(&env, &repo, "uno"));
    assert!(handled.exists(), "post-commit (via ghswitch hook)");
    assert!(plain.exists(), "commit-msg (solo sh)");
}

#[test]
fn missing_binary_still_runs_git_lfs() {
    let env = TestEnv::new();
    env.seed_accounts(
        &[account(
            "personale",
            "elenab",
            "elena@example.com",
            &["elenab"],
        )],
        Some("personale"),
    );
    env.cmd()
        .env("GHSWITCH_BIN", "/nonexistent/ghswitch")
        .args(["setup", "--yes"])
        .assert()
        .success();
    let (bin, log) = fake_lfs(&env);
    let path = path_with(&bin);
    let repo = env.repo("r", None);
    std::fs::write(repo.join(".gitattributes"), "*.bin filter=lfs\n").unwrap();
    let got = env.work.join("repo-pre-push-stdin");
    repo_hook(&repo, "pre-push", &format!("cat > {}", sq(&got)));
    assert_ok(&git_out(
        &env,
        &repo,
        &["commit", "-q", "--allow-empty", "-m", "uno"],
        &[("PATH", &path)],
    ));
    let (_bare, url) = bare_remote(&env);
    env.git(&repo, &["remote", "add", "dest", &url]);
    assert_ok(&git_out(
        &env,
        &repo,
        &["push", "-q", "dest", "main"],
        &[("PATH", &path)],
    ));
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.lines().any(|l| l == "post-commit"), "{text}");
    assert!(text.contains(&format!("pre-push dest {url}")), "{text}");
    assert!(
        text.contains("refs/heads/main "),
        "lo stdin arriva a git lfs: {text}"
    );
    assert!(
        std::fs::read_to_string(&got)
            .unwrap()
            .starts_with("refs/heads/main "),
        "e all'hook del repo"
    );
}

#[test]
fn missing_binary_without_git_lfs_blocks_push_of_an_lfs_repo() {
    let env = TestEnv::new();
    env.seed_accounts(
        &[account(
            "personale",
            "elenab",
            "elena@example.com",
            &["elenab"],
        )],
        Some("personale"),
    );
    env.cmd()
        .env("GHSWITCH_BIN", "/nonexistent/ghswitch")
        .args(["setup", "--yes"])
        .assert()
        .success();
    let repo = env.repo("r", None);
    std::fs::write(repo.join(".gitattributes"), "*.bin filter=lfs\n").unwrap();
    let path = format!("{}:/usr/bin:/bin", isolated_path_with_only_git(&env));
    assert_ok(&git_out(
        &env,
        &repo,
        &["commit", "-q", "--allow-empty", "-m", "uno"],
        &[("PATH", &path)],
    ));
    let (_bare, url) = bare_remote(&env);
    env.git(&repo, &["remote", "add", "dest", &url]);
    let o = git_out(
        &env,
        &repo,
        &["push", "-q", "dest", "main"],
        &[("PATH", &path)],
    );
    assert!(!o.status.success());
    assert!(
        stderr(&o).contains("'git-lfs' was not found"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn hook_errors_block_with_a_hint() {
    let env = installed();
    std::fs::write(
        env.config_dir.join("accounts.toml"),
        "questo non è toml [[[",
    )
    .unwrap();
    let repo = env.repo("r", None);
    let o = commit(&env, &repo, "uno");
    assert!(!o.status.success());
    assert!(
        stderr(&o)
            .contains("Per passare comunque: git commit --no-verify; per capire: ghswitch doctor"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn chained_pre_push_still_passes_stdin_to_the_rest_of_the_script() {
    let env = installed();
    let repo = env.repo("r", None);
    let husky = repo.join(".husky");
    std::fs::create_dir_all(&husky).unwrap();
    let got = env.work.join("husky-pre-push-stdin");
    std::fs::write(
        husky.join("pre-push"),
        format!("#!/bin/sh\ncat > {}\n", sq(&got)),
    )
    .unwrap();
    make_executable(&husky.join("pre-push"));
    env.git(&repo, &["config", "core.hooksPath", ".husky"]);
    env.cmd()
        .current_dir(&repo)
        .env("GHSWITCH_TEST_ANSWERS", "y")
        .args(["hooks", "install"])
        .assert()
        .success();
    assert_ok(&commit(&env, &repo, "uno"));
    let (_bare, url) = bare_remote(&env);
    env.git(&repo, &["remote", "add", "dest", &url]);
    assert_ok(&git_out(&env, &repo, &["push", "-q", "dest", "main"], &[]));
    let text = std::fs::read_to_string(&got).unwrap();
    assert!(text.starts_with("refs/heads/main "), "{text}");
}

#[test]
fn chained_hooks_with_a_missing_binary_do_not_block() {
    let env = installed();
    let repo = env.repo("r", None);
    std::fs::create_dir_all(repo.join(".husky")).unwrap();
    env.git(&repo, &["config", "core.hooksPath", ".husky"]);
    env.cmd()
        .current_dir(&repo)
        .env("GHSWITCH_BIN", "/nonexistent/ghswitch")
        .env("GHSWITCH_TEST_ANSWERS", "y")
        .args(["hooks", "install"])
        .assert()
        .success();
    let o = commit(&env, &repo, "uno");
    assert_ok(&o);
    assert!(
        stderr(&o).contains("ghswitch non trovato in /nonexistent/ghswitch"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn hooks_install_asks_again_when_the_folder_is_tracked() {
    let env = installed();
    let repo = env.repo("r", None);
    let husky = repo.join(".husky");
    std::fs::create_dir_all(&husky).unwrap();
    std::fs::write(husky.join("pre-commit"), "#!/bin/sh\nnpm test\n").unwrap();
    env.git(&repo, &["add", ".husky"]);
    env.git(&repo, &["config", "core.hooksPath", ".husky"]);
    // Seconda risposta "no": niente cambia.
    env.cmd()
        .current_dir(&repo)
        .env("GHSWITCH_TEST_ANSWERS", "y;n")
        .args(["hooks", "install"])
        .assert()
        .success()
        .stdout(predicates::str::contains("Annullato"));
    assert_eq!(
        std::fs::read_to_string(husky.join("pre-commit")).unwrap(),
        "#!/bin/sh\nnpm test\n"
    );
    // Una sola risposta: la seconda conferma non si può chiedere → errore, niente cambia.
    env.cmd()
        .current_dir(&repo)
        .env("GHSWITCH_TEST_ANSWERS", "y")
        .args(["hooks", "install"])
        .assert()
        .failure();
    assert_eq!(
        std::fs::read_to_string(husky.join("pre-commit")).unwrap(),
        "#!/bin/sh\nnpm test\n"
    );
    env.cmd()
        .current_dir(&repo)
        .env("GHSWITCH_TEST_ANSWERS", "y;y")
        .args(["hooks", "install"])
        .assert()
        .success();
    assert!(
        std::fs::read_to_string(husky.join("pre-commit"))
            .unwrap()
            .contains("hook pre-commit")
    );
}

// ------------------------------------------- quando un repo "usa LFS"

/// Il filtro di `git lfs install` nella config globale, che c'è anche nei repo senza LFS.
fn global_lfs_filter(env: &TestEnv) {
    env.git(
        &env.work,
        &[
            "config",
            "--global",
            "filter.lfs.process",
            "git-lfs filter-process",
        ],
    );
}

/// `setup` con un binario che non esiste: gli script usano il ripiego in sh.
fn installed_without_binary() -> TestEnv {
    let env = TestEnv::new();
    env.seed_accounts(
        &[account(
            "personale",
            "elenab",
            "elena@example.com",
            &["elenab"],
        )],
        Some("personale"),
    );
    env.cmd()
        .env("GHSWITCH_BIN", "/nonexistent/ghswitch")
        .args(["setup", "--yes"])
        .assert()
        .success();
    env
}

#[test]
fn global_lfs_filter_alone_does_not_make_a_repo_use_lfs() {
    for env in [installed(), installed_without_binary()] {
        global_lfs_filter(&env);
        let (bin, log) = fake_lfs(&env);
        let repo = env.repo("r", None);
        assert_ok(&git_out(
            &env,
            &repo,
            &["commit", "-q", "--allow-empty", "-m", "uno"],
            &[("PATH", &path_with(&bin))],
        ));
        assert!(
            !log.exists(),
            "{}",
            std::fs::read_to_string(&log).unwrap_or_default()
        );
    }
}

#[test]
fn lfs_folder_in_the_git_dir_makes_a_repo_use_lfs() {
    for env in [installed(), installed_without_binary()] {
        let (bin, log) = fake_lfs(&env);
        let repo = env.repo("r", None);
        std::fs::create_dir_all(repo.join(".git/lfs")).unwrap();
        assert_ok(&git_out(
            &env,
            &repo,
            &["commit", "-q", "--allow-empty", "-m", "uno"],
            &[("PATH", &path_with(&bin))],
        ));
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        assert!(text.lines().any(|l| l == "post-commit"), "{text}");
    }
}

#[test]
fn ai_signatures_leave_new_commits_only_if_chosen() {
    let env = installed();
    let repo = env.repo("r", None);
    let log = env.work.join("msg");
    repo_hook(&repo, "commit-msg", &format!("cat \"$1\" > {}", sq(&log)));
    let message = "uno\n\nCo-Authored-By: Claude <noreply@anthropic.com>";
    assert_ok(&commit(&env, &repo, message));
    assert!(std::fs::read_to_string(&log).unwrap().contains("Claude"));
    std::fs::write(env.config_dir.join("no-ai-signatures"), "").unwrap();
    assert_ok(&commit(&env, &repo, message));
    // Anche l'hook del progetto vede il messaggio già pulito.
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "uno\n");
}
