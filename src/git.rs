//! Wrapper del processo `git`: ogni comando gira con `git -C <dir>`.

use crate::lang::tr;
use anyhow::{Context, Result};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// Su Windows l'app non ha una console: senza questo ogni programma lanciato ne aprirebbe una.
/// Solo per processi di cui si cattura l'output.
pub fn no_console(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// Un comando git uscito con errore.
#[derive(Debug)]
pub struct GitError {
    command: String,
    /// Quello che ha detto git, senza spazi intorno.
    pub said: String,
}

impl GitError {
    fn new(args: &[&str], stderr: &str) -> Self {
        Self {
            command: args.join(" "),
            said: stderr.trim().to_string(),
        }
    }
}

impl std::error::Error for GitError {}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&tr!("`git {}` non è riuscito: {}", self.command, self.said))
    }
}

/// Un repository (o una cartella dentro un repository) su cui lanciare git.
#[derive(Debug, Clone)]
pub struct Git {
    pub dir: PathBuf,
    /// Variabili d'ambiente aggiunte a ogni processo git (usate dai test per isolare HOME e config globale).
    envs: Vec<(OsString, OsString)>,
    /// Variabili d'ambiente tolte a ogni processo git lanciato da questo wrapper.
    removed: Vec<OsString>,
}

impl Git {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            envs: Vec::new(),
            removed: Vec::new(),
        }
    }

    /// Aggiunge una variabile d'ambiente a ogni processo git lanciato da questo wrapper.
    pub fn with_env(mut self, key: impl Into<OsString>, val: impl Into<OsString>) -> Self {
        self.envs.push((key.into(), val.into()));
        self
    }

    /// Toglie una variabile d'ambiente a ogni processo git lanciato da questo wrapper.
    pub fn without_env(mut self, key: impl Into<OsString>) -> Self {
        self.removed.push(key.into());
        self
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new("git");
        no_console(&mut cmd);
        for key in &self.removed {
            cmd.env_remove(key);
        }
        cmd.arg("-C")
            .arg(&self.dir)
            .args(args)
            .envs(self.envs.iter().map(|(k, v)| (k, v)));
        // Il motivo dato da un agente è del thread che lavora per lui: arriva agli hook da qui.
        if let Some(why) = crate::actor::why() {
            cmd.env(crate::actor::WHY_VAR, why);
        }
        cmd
    }

    fn check(&self, args: &[&str], out: Output) -> Result<String> {
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(GitError::new(args, &stderr).into());
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Lancia `git -C <dir> <args>` e restituisce lo stdout **così com'è** (anche l'`\n` finale).
    /// Se git esce con errore, il messaggio contiene stderr.
    pub fn run(&self, args: &[&str]) -> Result<String> {
        let out = self
            .command(args)
            .stdin(Stdio::null())
            .output()
            .with_context(|| tr!("impossibile lanciare git"))?;
        self.check(args, out)
    }

    /// Come `run`, ma passa `input` allo stdin di git.
    pub fn run_stdin(&self, args: &[&str], input: &[u8]) -> Result<String> {
        let out = self.output_with_input(args, input)?;
        self.check(args, out)
    }

    /// Come `run_stdin`, ma restituisce lo stdout come byte grezzi (contenuti di blob, output `-z`
    /// con percorsi non UTF-8): nessuna decodifica, nessuna perdita.
    pub fn run_bytes(&self, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
        let out = self.output_with_input(args, input)?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(GitError::new(args, &stderr).into());
        }
        Ok(out.stdout)
    }

    /// Lancia git con `input` sullo stdin e passa lo stdout a `read` man mano che arriva (senza
    /// tenerlo tutto in memoria). Se `read` fallisce git viene fermato e l'errore è quello di `read`;
    /// altrimenti, se git esce con errore, il messaggio contiene stderr.
    pub fn stream_bytes<T>(
        &self,
        args: &[&str],
        input: &[u8],
        read: impl FnOnce(&mut dyn BufRead) -> Result<T>,
    ) -> Result<T> {
        let mut child = self
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| tr!("impossibile lanciare git"))?;
        let mut stdin = child.stdin.take().expect("stdin è piped");
        let mut stderr = child.stderr.take().expect("stderr è piped");
        let stdout = child.stdout.take().expect("stdout è piped");
        let data = input.to_vec();
        // Scrittura e lettura di stderr su thread a parte: nessuno stallo se git riempie una pipe.
        let writer = std::thread::spawn(move || {
            // BrokenPipe: git ha chiuso lo stdin prima del tempo; l'esito vero lo dà lo stato di uscita.
            let _ = stdin.write_all(&data);
        });
        let errors = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            text
        });
        let mut reader = BufReader::new(stdout);
        let result = read(&mut reader);
        if result.is_err() {
            let _ = child.kill();
        } else {
            // Se `read` non ha letto tutto, svuotiamo la pipe: git non deve restare bloccato in scrittura.
            let _ = std::io::copy(&mut reader, &mut std::io::sink());
        }
        drop(reader);
        let status = child.wait().with_context(|| tr!("git non ha terminato"))?;
        let _ = writer.join();
        let stderr_text = errors.join().unwrap_or_default();
        let value = result?;
        if !status.success() {
            return Err(GitError::new(args, &stderr_text).into());
        }
        Ok(value)
    }

    fn output_with_input(&self, args: &[&str], input: &[u8]) -> Result<Output> {
        let mut child = self
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| tr!("impossibile lanciare git"))?;
        // Scrittura su un thread: evita lo stallo se git riempie lo stdout prima di aver letto tutto l'input.
        let mut stdin = child.stdin.take().expect("stdin è piped");
        let data = input.to_vec();
        let writer = std::thread::spawn(move || {
            // BrokenPipe: git ha chiuso lo stdin prima del tempo; l'esito vero lo dà lo stato di uscita.
            let _ = stdin.write_all(&data);
        });
        let out = child
            .wait_with_output()
            .with_context(|| tr!("git non ha terminato"))?;
        let _ = writer.join();
        Ok(out)
    }

    /// Valore di `key` nella config locale del repo. `None` se assente o se non è un repo.
    pub fn config_get_local(&self, key: &str) -> Option<String> {
        let out = self.run(&["config", "--local", "--get", key]).ok()?;
        let value = out.trim_end_matches(['\n', '\r']);
        Some(value.to_string())
    }

    pub fn config_set_local(&self, key: &str, val: &str) -> Result<()> {
        self.run(&["config", "--local", key, val]).map(|_| ())
    }

    /// Idempotente: togliere una chiave assente non è un errore (git esce con 5).
    pub fn config_unset_local(&self, key: &str) -> Result<()> {
        let args = ["config", "--local", "--unset-all", key];
        let out = self
            .command(&args)
            .stdin(Stdio::null())
            .output()
            .with_context(|| tr!("impossibile lanciare git"))?;
        if out.status.code() == Some(5) {
            return Ok(());
        }
        self.check(&args, out).map(|_| ())
    }

    /// Coppie (nome, URL di fetch). Vuoto se non ci sono remote o se non è un repo.
    pub fn remotes(&self) -> Vec<(String, String)> {
        let Ok(out) = self.run(&["remote", "-v"]) else {
            return Vec::new();
        };
        out.lines()
            .filter_map(|line| {
                let (name, rest) = line.split_once('\t')?;
                let url = rest.strip_suffix(" (fetch)")?;
                Some((name.to_string(), url.to_string()))
            })
            .collect()
    }

    pub fn is_repo(&self) -> bool {
        self.run(&["rev-parse", "--git-dir"]).is_ok()
    }

    /// Cartella `.git` comune (per un worktree collegato è quella del repo principale), assoluta.
    pub fn common_dir(&self) -> Result<PathBuf> {
        self.path_output(&["rev-parse", "--path-format=absolute", "--git-common-dir"])
    }

    /// Radice del working tree (per un worktree collegato è la radice del worktree).
    pub fn toplevel(&self) -> Result<PathBuf> {
        self.path_output(&["rev-parse", "--show-toplevel"])
    }

    fn path_output(&self, args: &[&str]) -> Result<PathBuf> {
        let out = self.run(args)?;
        Ok(Path::new(out.trim_end_matches(['\n', '\r'])).to_path_buf())
    }
}
