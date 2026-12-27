//! `ghswitch doctor`: repo locali e config globale.
mod common;

use common::TestEnv;
use ghswitch::accounts::Account;
use ghswitch::hooks::{ALL_HOOKS, render_shim};
use std::path::{Path, PathBuf};

fn account(name: &str, login: &str, email: &str, owners: &[&str]) -> Account {
    Account {
        name: name.into(),
        login: login.into(),
        commit_name: format!("Nome {name}"),
        commit_email: email.into(),
        owners: owners.iter().map(|o| o.to_string()).collect(),
    }
}

/// dev → devstudio (predefinito), fm → fm-owner. `setup` non è ancora stato fatto.
fn seeded() -> TestEnv {
    let env = TestEnv::new();
    env.seed_accounts(
        &[
            account("dev", "devstudio", "dev@studio.example", &["devstudio"]),
            account("fm", "fm-login", "info@fm.example", &["fm-owner"]),
        ],
        Some("dev"),
    );
    env
}

fn setup(env: &TestEnv) {
    env.cmd().args(["setup", "--yes"]).assert().success();
}

fn commit_as(env: &TestEnv, dir: &Path, email: &str, message: &str) {
    env.git(
        dir,
        &[
            "-c",
            &format!("user.email={email}"),
            "-c",
            "user.name=T",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            message,
        ],
    );
}

struct Run {
    code: i32,
    stdout: String,
}

fn doctor(env: &TestEnv, args: &[&str]) -> Run {
    let out = env.cmd().arg("doctor").args(args).output().unwrap();
    Run {
        code: out.status.code().unwrap(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
    }
}

fn work(env: &TestEnv) -> String {
    env.work.display().to_string()
}

#[test]
fn reports_each_problem_ignores_node_modules_and_fix_corrects_only_the_identity() {
    let env = seeded();
    let good = env.repo("good", Some("https://github.com/devstudio/good.git"));
    commit_as(&env, &good, "dev@studio.example", "uno");

    let wrong = env.repo("wrong", Some("https://github.com/devstudio/wrong.git"));
    for i in 0..2 {
        commit_as(&env, &wrong, "old@example.com", &format!("vecchio {i}"));
    }
    commit_as(&env, &wrong, "info@fm.example", "da fm");
    commit_as(&env, &wrong, "dev@studio.example", "giusto");
    env.git(&wrong, &["config", "user.email", "old@example.com"]);

    env.repo("ssh", Some("git@github.com:devstudio/ssh.git"));

    let ignored = env.work.join("node_modules/x");
    std::fs::create_dir_all(&ignored).unwrap();
    env.git(&ignored, &["init", "-q", "-b", "main"]);
    env.git(
        &ignored,
        &["remote", "add", "origin", "git@github.com:devstudio/nm.git"],
    );
    setup(&env);

    let r = doctor(&env, &[&work(&env)]);
    assert_eq!(r.code, 1, "{}", r.stdout);
    assert!(
        r.stdout
            .contains(&format!("Cerco i progetti in {}…", env.work.display())),
        "{}",
        r.stdout
    );
    assert!(!r.stdout.contains("node_modules"), "{}", r.stdout);
    assert!(
        r.stdout
            .contains("identità: old@example.com, atteso dev@studio.example"),
        "{}",
        r.stdout
    );
    assert!(
        r.stdout
            .contains("2 con <old@example.com> (email sconosciuta)"),
        "{}",
        r.stdout
    );
    assert!(
        r.stdout.contains("1 con <info@fm.example> (account fm)"),
        "{}",
        r.stdout
    );
    assert!(
        r.stdout.contains("i commit già fatti non si riscrivono"),
        "{}",
        r.stdout
    );
    assert!(
        r.stdout
            .contains("git remote set-url origin https://github.com/devstudio/ssh.git"),
        "{}",
        r.stdout
    );
    // Ordine per percorso; il repo sano ha una riga sola con ✓.
    let pos = |name: &str| {
        r.stdout
            .find(&format!("/{name} →"))
            .unwrap_or_else(|| panic!("{name}: {}", r.stdout))
    };
    assert!(
        pos("good") < pos("ssh") && pos("ssh") < pos("wrong"),
        "{}",
        r.stdout
    );
    let good_line = r.stdout.lines().find(|l| l.contains("/good →")).unwrap();
    assert!(
        good_line.starts_with("✓") && good_line.contains("dev (proprietario devstudio)"),
        "{good_line}"
    );
    let after_good = r.stdout.split(good_line).nth(1).unwrap();
    assert!(
        !after_good.starts_with("\n    "),
        "il repo sano non ha righe sotto: {}",
        r.stdout
    );

    // Senza --fix non cambia niente.
    assert_eq!(
        env.git(&wrong, &["config", "user.email"]),
        "old@example.com"
    );

    let r = doctor(&env, &["--fix", &work(&env)]);
    assert_eq!(r.code, 1, "il remote SSH resta: {}", r.stdout);
    assert!(
        r.stdout
            .contains("corretto: identità locale impostata su dev@studio.example"),
        "{}",
        r.stdout
    );
    assert!(
        r.stdout.contains("2 con <old@example.com>"),
        "la storia resta segnalata: {}",
        r.stdout
    );
    assert_eq!(
        env.git(&wrong, &["config", "user.email"]),
        "dev@studio.example"
    );
    assert_eq!(env.git(&wrong, &["config", "user.name"]), "Nome dev");
    // L'account non si fissa sul repo: la regola resta automatica.
    assert!(
        env.git_at(&wrong)
            .config_get_local("ghswitch.account")
            .is_none()
    );
    // La storia è intatta.
    assert_eq!(env.git(&wrong, &["rev-list", "--count", "HEAD"]), "4");

    let r = doctor(&env, &[&work(&env)]);
    assert!(!r.stdout.contains("identità:"), "{}", r.stdout);
}

#[test]
fn history_warnings_alone_do_not_fail_and_are_not_fixable() {
    let env = seeded();
    let repo = env.repo("old", Some("https://github.com/devstudio/old.git"));
    commit_as(&env, &repo, "old@example.com", "vecchio");
    setup(&env);
    let r = doctor(&env, &[&work(&env)]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(
        r.stdout
            .contains("1 con <old@example.com> (email sconosciuta)"),
        "{}",
        r.stdout
    );
    assert!(
        r.stdout
            .lines()
            .any(|l| l.starts_with("!") && l.contains("/old →")),
        "{}",
        r.stdout
    );
    let r = doctor(&env, &["--fix", &work(&env)]);
    assert_eq!(r.code, 0);
    assert!(r.stdout.contains("1 con <old@example.com>"), "{}", r.stdout);
}

#[test]
fn healthy_tree_exits_zero() {
    let env = seeded();
    env.repo("good", Some("https://github.com/DevStudio/good.git"));
    env.repo("nogh", None);
    setup(&env);
    let r = doctor(&env, &[&work(&env)]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(r.stdout.contains("Nessun problema"), "{}", r.stdout);
    assert!(r.stdout.contains("✓ Config globale"), "{}", r.stdout);
    assert_eq!(r.stdout.matches("✓ ").count(), 3, "{}", r.stdout);
}

#[test]
fn repo_without_github_remote_keeps_its_own_local_identity() {
    let env = seeded();
    let gl = env.repo("gitlab", Some("https://gitlab.com/team/x.git"));
    env.git(&gl, &["config", "user.email", "me@corp.example"]);
    commit_as(&env, &gl, "me@corp.example", "lavoro");
    setup(&env);
    let r = doctor(&env, &["--fix", &work(&env)]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(
        !r.stdout.contains("identità:") && !r.stdout.contains("me@corp.example"),
        "{}",
        r.stdout
    );
    assert_eq!(env.git(&gl, &["config", "user.email"]), "me@corp.example");
}

#[test]
fn unknown_owner_is_reported() {
    let env = seeded();
    env.repo("x", Some("https://github.com/stranger/x.git"));
    setup(&env);
    let r = doctor(&env, &[&work(&env)]);
    assert_eq!(r.code, 1);
    assert!(
        r.stdout
            .contains("proprietario \"stranger\" non associato a nessun account"),
        "{}",
        r.stdout
    );
    assert!(
        r.stdout.contains("nessun account (proprietario stranger)"),
        "{}",
        r.stdout
    );
}

#[test]
fn setup_never_done_is_said_once_and_comparisons_are_skipped() {
    let env = seeded();
    env.repo("a", Some("https://github.com/devstudio/a.git"));
    let r = doctor(&env, &[&work(&env)]);
    assert_eq!(r.code, 1);
    assert_eq!(
        r.stdout.matches("ghswitch setup non è stato fatto").count(),
        1,
        "{}",
        r.stdout
    );
    assert!(!r.stdout.contains("script in"), "{}", r.stdout);
    assert!(!r.stdout.contains("blocco ghswitch"), "{}", r.stdout);
    // `--fix` non fa il setup al posto dell'utente.
    let r = doctor(&env, &["--fix", &work(&env)]);
    assert_eq!(r.code, 1);
    assert_eq!(std::fs::read_to_string(&env.gitconfig).unwrap(), "");
}

#[test]
fn no_accounts_is_a_problem() {
    let env = TestEnv::new();
    let r = doctor(&env, &[&work(&env)]);
    assert_eq!(r.code, 1);
    assert!(
        r.stdout.contains("Nessun account configurato"),
        "{}",
        r.stdout
    );
}

#[test]
fn altered_hook_script_is_reported_and_fix_restores_every_script_without_touching_gitconfig() {
    let env = seeded();
    setup(&env);
    let hooks_dir = env.config_dir.join("hooks");
    std::fs::write(
        hooks_dir.join("pre-push"),
        "#!/bin/sh\n# git-lfs\ngit lfs pre-push \"$@\"\n",
    )
    .unwrap();
    std::fs::remove_file(hooks_dir.join("post-merge")).unwrap();
    let gitconfig_before = std::fs::read(&env.gitconfig).unwrap();

    let r = doctor(&env, &[&work(&env)]);
    assert_eq!(r.code, 1, "{}", r.stdout);
    assert!(r.stdout.contains("rilancia ghswitch setup"), "{}", r.stdout);
    assert!(
        r.stdout.contains("2 script")
            && r.stdout.contains("pre-push")
            && r.stdout.contains("post-merge"),
        "{}",
        r.stdout
    );
    assert_ne!(
        std::fs::read_to_string(hooks_dir.join("pre-push")).unwrap(),
        render_shim("pre-push", Path::new(env!("CARGO_BIN_EXE_ghswitch")))
    );

    let r = doctor(&env, &["--fix", &work(&env)]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(
        r.stdout
            .contains("corretto: script degli hook ripristinati"),
        "{}",
        r.stdout
    );
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_ghswitch"));
    for name in ALL_HOOKS {
        assert_eq!(
            std::fs::read_to_string(hooks_dir.join(name)).unwrap(),
            render_shim(name, &bin),
            "{name}"
        );
    }
    assert_eq!(std::fs::read(&env.gitconfig).unwrap(), gitconfig_before);
    assert_eq!(doctor(&env, &[&work(&env)]).code, 0);
}

#[test]
fn stale_block_and_user_below_the_block_are_reported_and_fixed() {
    let env = seeded();
    std::fs::write(&env.gitconfig, "[alias]\n\tco = checkout\n").unwrap();
    setup(&env);
    let text = std::fs::read_to_string(&env.gitconfig).unwrap();
    assert!(text.contains("useHttpPath = true"));
    // Blocco vecchio + [user] sotto il blocco.
    let altered = format!(
        "{}[user]\n\temail = intruso@example.com\n",
        text.replace("useHttpPath = true", "useHttpPath = false")
    );
    std::fs::write(&env.gitconfig, altered).unwrap();

    let r = doctor(&env, &[&work(&env)]);
    assert_eq!(r.code, 1, "{}", r.stdout);
    assert!(r.stdout.contains("non è quello attuale"), "{}", r.stdout);
    assert!(
        r.stdout.contains("[user] sta sotto il blocco"),
        "{}",
        r.stdout
    );

    let r = doctor(&env, &["--fix", &work(&env)]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(
        r.stdout.contains("corretto: blocco ghswitch rigenerato"),
        "{}",
        r.stdout
    );
    assert!(
        r.stdout
            .contains("corretto: [user] rimesso sopra il blocco"),
        "{}",
        r.stdout
    );
    let fixed = std::fs::read_to_string(&env.gitconfig).unwrap();
    assert!(
        fixed.contains("useHttpPath = true") && !fixed.contains("useHttpPath = false"),
        "{fixed}"
    );
    assert!(fixed.contains("[alias]\n\tco = checkout"), "{fixed}");
    assert!(!fixed.contains("intruso"), "{fixed}");
    assert_eq!(fixed.matches("# >>> ghswitch").count(), 1);
    assert_eq!(
        env.git(&env.home, &["config", "--global", "user.email"]),
        "dev@studio.example"
    );
    // Il rimedio ha lasciato i backup di setup dove stavano.
    assert!(env.config_dir.join("backup").exists());
    assert_eq!(doctor(&env, &[&work(&env)]).code, 0);
}

#[test]
fn duplicated_block_is_reported() {
    let env = seeded();
    setup(&env);
    let text = std::fs::read_to_string(&env.gitconfig).unwrap();
    let start = text.find("# >>> ghswitch").unwrap();
    std::fs::write(&env.gitconfig, format!("{text}\n{}", &text[start..])).unwrap();
    let r = doctor(&env, &[&work(&env)]);
    assert_eq!(r.code, 1, "{}", r.stdout);
    assert!(r.stdout.contains("non è quello attuale"), "{}", r.stdout);
}

#[test]
fn local_hooks_path_without_the_chain_is_reported_until_hooks_install() {
    let env = seeded();
    let repo = env.repo("husky", Some("https://github.com/devstudio/husky.git"));
    let dir = repo.join(".husky/_");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("pre-commit"),
        "#!/bin/sh\n. \"$(dirname \"$0\")/h\"\n",
    )
    .unwrap();
    env.git(&repo, &["config", "core.hooksPath", ".husky/_"]);
    setup(&env);

    let r = doctor(&env, &[&work(&env)]);
    assert_eq!(r.code, 1, "{}", r.stdout);
    assert!(
        r.stdout.contains("core.hooksPath locale (.husky/_)"),
        "{}",
        r.stdout
    );
    assert!(
        r.stdout
            .contains("hook ghswitch saltati (pre-commit, pre-merge-commit, commit-msg, pre-push)"),
        "{}",
        r.stdout
    );
    assert!(r.stdout.contains("ghswitch hooks install"), "{}", r.stdout);
    // `--fix` non modifica gli script del repo: serve la conferma di `hooks install`.
    assert_eq!(doctor(&env, &["--fix", &work(&env)]).code, 1);

    env.cmd()
        .current_dir(&repo)
        .env("GHSWITCH_TEST_ANSWERS", "y")
        .args(["hooks", "install"])
        .assert()
        .success();
    let r = doctor(&env, &[&work(&env)]);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(!r.stdout.contains("core.hooksPath"), "{}", r.stdout);
}

#[test]
fn lfs_without_git_lfs_is_reported() {
    let env = seeded();
    let repo = env.repo("lfs", Some("https://github.com/devstudio/lfs.git"));
    std::fs::write(
        repo.join(".gitattributes"),
        "*.bin filter=lfs diff=lfs merge=lfs -text\n",
    )
    .unwrap();
    env.repo("plain", Some("https://github.com/devstudio/plain.git"));
    setup(&env);

    let only_git = env.work.parent().unwrap().join("only-git");
    std::fs::create_dir_all(&only_git).unwrap();
    let out = std::process::Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    let git = String::from_utf8(out.stdout).unwrap().trim().to_string();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&git, only_git.join("git")).unwrap();

    let out = env
        .cmd()
        .env("PATH", &only_git)
        .arg("doctor")
        .arg(&env.work)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains("git-lfs non è installato"), "{stdout}");
    assert_eq!(
        stdout.matches("git-lfs non è installato").count(),
        1,
        "solo il repo che usa LFS: {stdout}"
    );

    // Con git-lfs nel PATH il problema sparisce.
    let fake = env.work.parent().unwrap().join("fakebin");
    std::fs::create_dir_all(&fake).unwrap();
    let script = fake.join("git-lfs");
    std::fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!("{}:{}", fake.display(), only_git.display());
    let out = env
        .cmd()
        .env("PATH", path)
        .arg("doctor")
        .arg(&env.work)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
}

#[test]
fn default_root_is_home_and_odd_repos_do_not_panic() {
    let env = seeded();
    let repo = env.home.join("proj");
    std::fs::create_dir_all(&repo).unwrap();
    env.git(&repo, &["init", "-q", "-b", "main"]);
    env.git(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/devstudio/proj.git",
        ],
    );
    commit_as(&env, &repo, "dev@studio.example", "uno");
    let wt = env.home.join("proj-wt");
    env.git(
        &repo,
        &["worktree", "add", "-q", "-b", "side", wt.to_str().unwrap()],
    );
    // HEAD staccato.
    let detached = env.home.join("det");
    env.git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            detached.to_str().unwrap(),
        ],
    );
    env.repo("vuoto", None);
    setup(&env);

    let r = doctor(&env, &[]);
    assert!(
        r.stdout
            .contains(&format!("Cerco i progetti in {}…", env.home.display())),
        "{}",
        r.stdout
    );
    for name in ["proj", "proj-wt", "det"] {
        assert!(
            r.stdout.contains(&format!("/{name} →")),
            "{name}: {}",
            r.stdout
        );
    }
    assert_eq!(r.code, 0, "{}", r.stdout);
}

#[test]
fn missing_folder_is_an_error() {
    let env = seeded();
    env.cmd()
        .args(["doctor", "/non/esiste/proprio"])
        .assert()
        .failure()
        .code(1);
}

#[test]
fn reports_a_pinned_account_that_no_longer_exists() {
    let env = seeded();
    setup(&env);
    let repo = env.repo("p", Some("https://github.com/devstudio/p.git"));
    env.git(&repo, &["config", "ghswitch.account", "sparito"]);
    env.git(&repo, &["config", "user.email", "dev@studio.example"]);
    let run = doctor(&env, &[&work(&env)]);
    assert_eq!(run.code, 1, "{}", run.stdout);
    assert!(
        run.stdout
            .contains("ghswitch.account=sparito non esiste più: ghswitch use <account>"),
        "{}",
        run.stdout
    );
}
