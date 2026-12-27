//! Ambiente isolato per i test d'integrazione.
//!
//! `TestEnv` non tocca l'ambiente del processo di test: le variabili (HOME, config git, cartella
//! di ghswitch, archivio token) sono impostate su ogni processo figlio (git e ghswitch).
//! Nessun test legge o scrive il vero `~/.gitconfig` o il Portachiavi.
#![allow(dead_code)] // ogni file in tests/ usa solo una parte degli helper

use ghswitch::accounts::{Account, AccountStore};
use ghswitch::git::Git;
use ghswitch::tokens::{FileStore, TokenStore};
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct TestEnv {
    _tmp: tempfile::TempDir,
    pub home: PathBuf,
    pub gitconfig: PathBuf,
    pub config_dir: PathBuf,
    pub token_file: PathBuf,
    pub work: PathBuf,
}

impl TestEnv {
    pub fn new() -> Self {
        let tmp = tempfile::tempdir().expect("cartella temporanea");
        let root = tmp.path().canonicalize().expect("percorso canonico");
        let home = root.join("home");
        let work = root.join("work");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        let gitconfig = home.join(".gitconfig");
        std::fs::write(&gitconfig, "").unwrap();
        Self {
            config_dir: root.join("config"),
            token_file: root.join("tokens.json"),
            home,
            gitconfig,
            work,
            _tmp: tmp,
        }
    }

    /// Applica a `cmd` l'ambiente isolato.
    fn apply_env<'a>(&self, cmd: &'a mut Command) -> &'a mut Command {
        cmd.env("HOME", &self.home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", &self.gitconfig)
            .env("GHSWITCH_CONFIG_DIR", &self.config_dir)
            .env("GHSWITCH_TOKEN_FILE", &self.token_file)
            .env("GHSWITCH_BIN", env!("CARGO_BIN_EXE_ghswitch"))
            // Vuota = "nessuna risposta, non si può chiedere": nessun ghswitch lanciato dai test può
            // raggiungere il vero /dev/tty o una finestra nativa. I test che servono risposte la sovrascrivono.
            .env("GHSWITCH_TEST_ANSWERS", "")
            // I test possono girare dentro un agente: qui lavora una persona, se non si dice altro.
            .env("GHSWITCH_TEST_ACTOR", "")
            .env_remove("GHSWITCH_AGENT")
    }

    /// Il binario `ghswitch` con l'ambiente isolato.
    pub fn cmd(&self) -> assert_cmd::Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_ghswitch"));
        self.apply_env(&mut c);
        assert_cmd::Command::from_std(c)
    }

    /// Un `Git` della libreria con l'ambiente isolato.
    pub fn git_at(&self, dir: impl Into<PathBuf>) -> Git {
        Git::new(dir)
            .with_env("HOME", &self.home)
            .with_env("GIT_CONFIG_NOSYSTEM", "1")
            .with_env("GIT_CONFIG_GLOBAL", &self.gitconfig)
    }

    /// Lancia `git -C <dir> <args>` nell'ambiente isolato; fallisce il test se git esce con errore.
    /// Restituisce lo stdout senza `\n` finale.
    pub fn git(&self, dir: &Path, args: &[&str]) -> String {
        let mut c = Command::new("git");
        c.arg("-C").arg(dir).args(args);
        self.apply_env(&mut c);
        let out = c.output().expect("git non lanciabile");
        assert!(
            out.status.success(),
            "git {args:?} fallito: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string()
    }

    /// Come `git`, ma con `input` sullo stdin; non richiede che git abbia successo e restituisce lo stdout.
    pub fn git_stdin(&self, dir: &Path, args: &[&str], input: &str) -> std::process::Output {
        self.git_stdin_env(dir, args, input, &[])
    }

    /// Come `git_stdin`, con variabili d'ambiente in più (es. `GHSWITCH_TEST_ANSWERS`).
    pub fn git_stdin_env(
        &self,
        dir: &Path,
        args: &[&str],
        input: &str,
        envs: &[(&str, &str)],
    ) -> std::process::Output {
        use std::io::Write;
        use std::process::Stdio;
        let mut c = Command::new("git");
        c.arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0");
        self.apply_env(&mut c);
        c.envs(envs.iter().copied());
        let mut child = c
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("git non lanciabile");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    /// Crea `work/<name>` con `git init` (branch `main`) e, se dato, il remote `origin`. Senza commit.
    pub fn repo(&self, name: &str, remote: Option<&str>) -> PathBuf {
        let dir = self.work.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        self.git(&dir, &["init", "-q", "-b", "main"]);
        if let Some(url) = remote {
            self.git(&dir, &["remote", "add", "origin", url]);
        }
        dir
    }

    /// Commit vuoto. L'identità è passata con `-c`: la config globale di test resta vuota.
    pub fn commit_empty(&self, dir: &Path, message: &str) {
        self.git(
            dir,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                message,
            ],
        );
    }

    /// Scrive `accounts.toml` nella cartella di configurazione di test (senza toccare l'ambiente del processo).
    pub fn seed_accounts(&self, accounts: &[Account], default: Option<&str>) {
        let store = AccountStore {
            default: default.map(str::to_string),
            accounts: accounts.to_vec(),
        };
        std::fs::create_dir_all(&self.config_dir).unwrap();
        let text = toml::to_string_pretty(&store).expect("serializzazione account");
        std::fs::write(self.config_dir.join("accounts.toml"), text).unwrap();
    }

    /// Salva un token nel file di test `GHSWITCH_TOKEN_FILE`.
    pub fn seed_token(&self, account: &str, token: &str) {
        FileStore::new(&self.token_file)
            .set(account, token)
            .expect("scrittura token di test");
    }
}
