//! Domande all'utente: terminale, finestra nativa, risposte di test o niente.
//!
//! `prompter()` va chiamata **una sola volta per processo** e il risultato passato in giù a chi deve
//! fare domande: le risposte di test (`GHSWITCH_TEST_ANSWERS`) sono consumate in ordine attraverso
//! tutta l'esecuzione, e il cursore vive nell'istanza di `ScriptedPrompter`.

use crate::lang::{tr, ts};
use anyhow::{Context, Result, bail};
use dialoguer::console::Term;
use dialoguer::theme::ColorfulTheme;
use dialoguer::{Confirm, Input, MultiSelect, Password, Select};
use std::cell::Cell;
use std::process::{Command, Stdio};

/// Qualcuno a cui fare domande. `None` = nessuna risposta: non è possibile chiedere
/// (niente terminale né finestre) oppure l'utente ha annullato; `can_ask` distingue i due casi.
pub trait Prompter {
    /// Se una domanda adesso può arrivare a qualcuno. Con `true`, un `None` vuol dire che l'utente
    /// ha annullato (Esc, finestra chiusa); con `false` che non c'era modo di chiedere.
    fn can_ask(&self) -> bool {
        true
    }
    /// Sceglie una voce; restituisce il suo indice.
    fn choose(&self, title: &str, items: &[String]) -> Result<Option<usize>>;
    /// Sceglie zero o più voci (`preselected[i]` = già spuntata); restituisce gli indici scelti, in ordine.
    fn choose_many(
        &self,
        title: &str,
        items: &[String],
        preselected: &[bool],
    ) -> Result<Option<Vec<usize>>>;
    /// Sì/no.
    fn confirm(&self, question: &str, default: bool) -> Result<Option<bool>>;
    /// Testo libero. Con `secret` mai in chiaro e mai in una finestra nativa: senza terminale è `None`.
    fn input(&self, label: &str, secret: bool) -> Result<Option<String>>;
}

/// Nome mostrato nel titolo delle finestre.
const APP: &str = "ghswitch";

/// Il `Prompter` giusto per questo ambiente, in ordine:
/// 1. `ScriptedPrompter` se c'è `GHSWITCH_TEST_ANSWERS` (anche vuota: nessuna risposta);
/// 2. `WindowPrompter` se `GHSWITCH_ASK=window` o se lavora un agente e l'app è installata;
/// 3. `TtyPrompter`, per una persona, se si apre il terminale di controllo (non conta lo stdin: hook e credential
///    helper hanno stdin in pipe ma possono avere comunque un terminale);
/// 4. `WindowPrompter` se l'app è installata, altrimenti `NativePrompter` su macOS e Windows;
/// 5. `NullPrompter`: non si può chiedere.
///
/// Da chiamare una volta per processo (vedi la documentazione del modulo).
pub fn prompter() -> Box<dyn Prompter> {
    if let Some(raw) = std::env::var_os("GHSWITCH_TEST_ANSWERS") {
        // Fuori dai test vale solo vuota, «nessuna risposta»: nessuno risponde al posto dell'utente.
        let raw = if cfg!(debug_assertions) {
            raw
        } else {
            Default::default()
        };
        return Box::new(ScriptedPrompter::new(&raw.to_string_lossy()));
    }
    let app = crate::paths::app_exe();
    // Il terminale di un agente è dell'agente: risponderebbe lui al posto dell'utente.
    let forced = std::env::var_os("GHSWITCH_ASK").is_some_and(|v| v == "window")
        || crate::actor::agent().is_some();
    if !forced && open_term().is_ok() {
        return Box::new(TtyPrompter);
    }
    if let Some(bin) = app {
        return Box::new(WindowPrompter {
            bin,
            cancel_stops: forced,
        });
    }
    if cfg!(any(target_os = "macos", windows)) {
        return Box::new(NativePrompter);
    }
    Box::new(NullPrompter)
}

// ---------------------------------------------------------------- Null

/// Non si può chiedere niente: sempre `None`.
pub struct NullPrompter;

impl Prompter for NullPrompter {
    fn can_ask(&self) -> bool {
        false
    }
    fn choose(&self, _: &str, _: &[String]) -> Result<Option<usize>> {
        Ok(None)
    }
    fn choose_many(&self, _: &str, _: &[String], _: &[bool]) -> Result<Option<Vec<usize>>> {
        Ok(None)
    }
    fn confirm(&self, _: &str, _: bool) -> Result<Option<bool>> {
        Ok(None)
    }
    fn input(&self, _: &str, _: bool) -> Result<Option<String>> {
        Ok(None)
    }
}

// ------------------------------------------------------------ Scripted

/// Risposte preparate (`GHSWITCH_TEST_ANSWERS`, separate da `;`), consumate in ordine.
///
/// Forme: `choose` → indice (`1`); `confirm` → `y`/`n`; `input` → il testo; `choose_many` → `all`,
/// indici separati da virgola (`0,2`) oppure vuoto (nessuna voce). Per `choose`, `choose_many` e
/// `confirm`, `esc` simula l'annullamento dell'utente (`None` con `can_ask` vero). Risposte finite →
/// `None` e `can_ask` falso.
/// Una risposta nella forma sbagliata è un errore che dice quale forma serviva.
pub struct ScriptedPrompter {
    answers: Vec<String>,
    next: Cell<usize>,
}

impl ScriptedPrompter {
    pub fn new(answers: &str) -> Self {
        let answers = if answers.is_empty() {
            Vec::new()
        } else {
            answers.split(';').map(str::to_string).collect()
        };
        Self {
            answers,
            next: Cell::new(0),
        }
    }

    fn take(&self) -> Option<&str> {
        let i = self.next.get();
        let a = self.answers.get(i)?;
        self.next.set(i + 1);
        Some(a)
    }
}

/// `"0,2"` → `[0, 2]` (ordinati, senza doppioni); vuoto → nessuna voce. Ogni indice deve essere `< len`.
fn parse_indices(text: &str, len: usize) -> Result<Vec<usize>> {
    let mut out = Vec::new();
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let i: usize = part
            .parse()
            .with_context(|| tr!("\"{part}\" non è un indice"))?;
        if i >= len {
            bail!(
                "{}",
                tr!("indice {i} fuori intervallo (le voci sono {len})")
            );
        }
        out.push(i);
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// La risposta di test che simula l'annullamento (Esc).
fn is_cancel(answer: &str) -> bool {
    answer.trim().eq_ignore_ascii_case("esc")
}

impl Prompter for ScriptedPrompter {
    fn can_ask(&self) -> bool {
        self.next.get() < self.answers.len()
    }

    fn choose(&self, _title: &str, items: &[String]) -> Result<Option<usize>> {
        let Some(a) = self.take() else {
            return Ok(None);
        };
        if is_cancel(a) {
            return Ok(None);
        }
        let i: usize = a.trim().parse().map_err(|_| {
            anyhow::anyhow!(
                "{}",
                tr!(
                    "risposta di test \"{a}\" per `choose`: serve un indice da 0 a {}",
                    items.len().saturating_sub(1)
                )
            )
        })?;
        if i >= items.len() {
            bail!(
                "{}",
                tr!(
                    "risposta di test \"{a}\" per `choose`: indice fuori intervallo (le voci sono {})",
                    items.len()
                )
            );
        }
        Ok(Some(i))
    }

    fn choose_many(
        &self,
        _title: &str,
        items: &[String],
        _pre: &[bool],
    ) -> Result<Option<Vec<usize>>> {
        let Some(a) = self.take() else {
            return Ok(None);
        };
        if is_cancel(a) {
            return Ok(None);
        }
        if a.trim().eq_ignore_ascii_case("all") {
            return Ok(Some((0..items.len()).collect()));
        }
        let picked = parse_indices(a, items.len()).map_err(|e| {
            anyhow::anyhow!("{}", tr!("risposta di test \"{a}\" per `choose_many`: serve `all`, indici separati da virgola (es. `0,2`) o vuoto ({e})"))
        })?;
        Ok(Some(picked))
    }

    fn confirm(&self, _question: &str, _default: bool) -> Result<Option<bool>> {
        let Some(a) = self.take() else {
            return Ok(None);
        };
        match a.trim().to_ascii_lowercase().as_str() {
            "esc" => Ok(None),
            "y" | "yes" => Ok(Some(true)),
            "n" | "no" => Ok(Some(false)),
            _ => bail!(
                "{}",
                tr!("risposta di test \"{a}\" per `confirm`: serve `y` oppure `n`")
            ),
        }
    }

    fn input(&self, _label: &str, _secret: bool) -> Result<Option<String>> {
        Ok(self.take().map(str::to_string))
    }
}

// ----------------------------------------------------------------- Tty

/// Domande sul terminale di controllo, con `dialoguer`.
pub struct TtyPrompter;

/// Apre il terminale di controllo (`/dev/tty`; su Windows `CONIN$`/`CONOUT$`). Se non si apre, non c'è.
#[cfg(unix)]
fn open_term() -> std::io::Result<Term> {
    let read = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")?;
    let write = read.try_clone()?;
    Ok(Term::read_write_pair(read, write))
}

#[cfg(windows)]
fn open_term() -> std::io::Result<Term> {
    let open = |name: &str| {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(name)
    };
    open("CONIN$")?;
    open("CONOUT$")?;
    Ok(Term::stderr())
}

#[cfg(not(any(unix, windows)))]
fn open_term() -> std::io::Result<Term> {
    Err(std::io::Error::other(ts!("nessun terminale")))
}

fn require_items(items: &[String]) -> Result<()> {
    if items.is_empty() {
        bail!("{}", tr!("Nessuna voce tra cui scegliere."));
    }
    Ok(())
}

impl Prompter for TtyPrompter {
    fn choose(&self, title: &str, items: &[String]) -> Result<Option<usize>> {
        require_items(items)?;
        let term = open_term()?;
        Ok(Select::with_theme(&ColorfulTheme::default())
            .with_prompt(title)
            .items(items)
            .default(0)
            .interact_on_opt(&term)?)
    }

    fn choose_many(
        &self,
        title: &str,
        items: &[String],
        preselected: &[bool],
    ) -> Result<Option<Vec<usize>>> {
        require_items(items)?;
        let term = open_term()?;
        let defaults: Vec<bool> = (0..items.len())
            .map(|i| preselected.get(i).copied().unwrap_or(false))
            .collect();
        Ok(MultiSelect::with_theme(&ColorfulTheme::default())
            .with_prompt(tr!("{title} (spazio per spuntare, invio per confermare)"))
            .items(items)
            .defaults(&defaults)
            .interact_on_opt(&term)?)
    }

    fn confirm(&self, question: &str, default: bool) -> Result<Option<bool>> {
        let term = open_term()?;
        Ok(Confirm::with_theme(&ColorfulTheme::default())
            .with_prompt(question)
            .default(default)
            .interact_on_opt(&term)?)
    }

    fn input(&self, label: &str, secret: bool) -> Result<Option<String>> {
        let term = open_term()?;
        let theme = ColorfulTheme::default();
        let text = if secret {
            Password::with_theme(&theme)
                .with_prompt(label)
                .allow_empty_password(true)
                .interact_on(&term)?
        } else {
            Input::<String>::with_theme(&theme)
                .with_prompt(label)
                .allow_empty(true)
                .interact_text_on(&term)?
        };
        Ok(Some(text))
    }
}

// -------------------------------------------------------------- Window

/// Domande in una finestra dell'app grafica: lancia `<app> --ask`, manda un `AskRequest` JSON sullo
/// stdin e legge un `AskReply` JSON dallo stdout. Se la finestra non si apre: `NativePrompter`.
pub struct WindowPrompter {
    pub bin: std::path::PathBuf,
    /// Comandi lanciati dall'app: chiudere una domanda ferma il comando con l'errore `cancelled()`
    /// (prima di qualunque scrittura), invece del messaggio per chi non può rispondere.
    pub cancel_stops: bool,
}

pub fn cancelled() -> &'static str {
    ts!("Annullato")
}

/// L'argomento con cui l'app mostra una sola domanda ed esce.
pub const ASK_FLAG: &str = "--ask";

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AskRequest {
    Choose {
        title: String,
        items: Vec<String>,
    },
    ChooseMany {
        title: String,
        items: Vec<String>,
        preselected: Vec<bool>,
    },
    Confirm {
        title: String,
        default: bool,
    },
    Input {
        title: String,
    },
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum AskReply {
    Cancelled,
    Index(usize),
    Indices(Vec<usize>),
    Bool(bool),
    Text(String),
}

impl WindowPrompter {
    /// `None` se la finestra non si è aperta o ha risposto male: si passa alle finestre di sistema.
    fn ask(&self, req: &AskRequest) -> Option<AskReply> {
        use std::io::Write;
        let mark = crate::waiting::Mark::new();
        let mut cmd = Command::new(&self.bin);
        if let Some(m) = &mark {
            cmd.env(crate::waiting::MARK_VAR, m.file());
        }
        let mut child = cmd
            .arg(ASK_FLAG)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let body = serde_json::to_vec(req).ok()?;
        let sent = child.stdin.take()?.write_all(&body);
        let out = child.wait_with_output().ok()?;
        if sent.is_err() || !out.status.success() {
            return None;
        }
        serde_json::from_slice(&out.stdout).ok()
    }

    fn cancelled<T>(&self) -> Result<Option<T>> {
        if self.cancel_stops {
            bail!(cancelled());
        }
        Ok(None)
    }
}

impl Prompter for WindowPrompter {
    fn choose(&self, title: &str, items: &[String]) -> Result<Option<usize>> {
        require_items(items)?;
        match self.ask(&AskRequest::Choose {
            title: title.into(),
            items: items.to_vec(),
        }) {
            Some(AskReply::Index(i)) if i < items.len() => Ok(Some(i)),
            Some(AskReply::Cancelled) => self.cancelled(),
            _ => NativePrompter.choose(title, items),
        }
    }

    fn choose_many(
        &self,
        title: &str,
        items: &[String],
        preselected: &[bool],
    ) -> Result<Option<Vec<usize>>> {
        require_items(items)?;
        match self.ask(&AskRequest::ChooseMany {
            title: title.into(),
            items: items.to_vec(),
            preselected: preselected.to_vec(),
        }) {
            Some(AskReply::Indices(mut v)) if v.iter().all(|i| *i < items.len()) => {
                v.sort_unstable();
                v.dedup();
                Ok(Some(v))
            }
            Some(AskReply::Cancelled) => self.cancelled(),
            _ => NativePrompter.choose_many(title, items, preselected),
        }
    }

    fn confirm(&self, question: &str, default: bool) -> Result<Option<bool>> {
        match self.ask(&AskRequest::Confirm {
            title: question.into(),
            default,
        }) {
            Some(AskReply::Bool(b)) => Ok(Some(b)),
            Some(AskReply::Cancelled) => self.cancelled(),
            _ => NativePrompter.confirm(question, default),
        }
    }

    fn input(&self, label: &str, secret: bool) -> Result<Option<String>> {
        if secret {
            return Ok(None); // un segreto si inserisce solo nel terminale o nella schermata Account
        }
        match self.ask(&AskRequest::Input {
            title: label.into(),
        }) {
            Some(AskReply::Text(t)) => Ok(Some(t)),
            Some(AskReply::Cancelled) => self.cancelled(),
            _ => NativePrompter.input(label, secret),
        }
    }
}

// -------------------------------------------------------------- Native

/// Finestre di sistema: `osascript` su macOS, PowerShell + Windows Forms su Windows.
/// Se la finestra non si può aprire (nessuna sessione grafica) o l'utente annulla: `None`.
pub struct NativePrompter;

/// Testo tra virgolette per AppleScript: `\` e `"` preceduti da `\`.
pub fn applescript_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        if c == '\\' || c == '"' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// Testo tra apici per PowerShell: ogni carattere che PowerShell tratta come apice singolo
/// (`'` e i tipografici U+2018 ‘, U+2019 ’, U+201A ‚, U+201B ‛) è raddoppiato.
pub fn ps_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        out.push(c);
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

/// Etichette per le liste native: a capo → spazio, doppioni distinti con " (2)", " (3)"…
/// così dal testo scelto si risale in modo univoco all'indice.
fn unique_labels(items: &[String]) -> Vec<String> {
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    items
        .iter()
        .map(|it| {
            let base: String = it
                .chars()
                .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
                .collect();
            let mut label = base.clone();
            let mut n = 1;
            while !used.insert(label.clone()) {
                n += 1;
                label = format!("{base} ({n})");
            }
            label
        })
        .collect()
}

fn applescript_list(labels: &[String]) -> String {
    let q: Vec<String> = labels.iter().map(|l| applescript_quote(l)).collect();
    format!("{{{}}}", q.join(", "))
}

/// Script AppleScript per `choose from list`. Stampa una voce per riga; l'annullamento esce con errore.
fn macos_list_script(
    title: &str,
    labels: &[String],
    preselected: &[bool],
    multiple: bool,
) -> String {
    let defaults: Vec<String> = labels
        .iter()
        .zip(preselected)
        .filter(|(_, p)| **p)
        .map(|(l, _)| l.clone())
        .collect();
    let mut s = format!(
        "set r to choose from list {} with title {} with prompt {} OK button name \"OK\" cancel button name {}",
        applescript_list(labels),
        applescript_quote(APP),
        applescript_quote(title),
        applescript_quote(ts!("Annulla"))
    );
    if !defaults.is_empty() {
        s.push_str(&format!(" default items {}", applescript_list(&defaults)));
    }
    if multiple {
        s.push_str(" with multiple selections allowed and empty selection allowed");
    }
    s.push_str(
        "\nif r is false then error number -128\nset AppleScript's text item delimiters to linefeed\nreturn r as text",
    );
    s
}

fn macos_confirm_script(question: &str, default: bool) -> String {
    format!(
        "display dialog {} with title {} buttons {{{}, {}}} default button {} with icon note",
        applescript_quote(question),
        applescript_quote(APP),
        applescript_quote(ts!("No")),
        applescript_quote(ts!("Sì")),
        applescript_quote(if default { ts!("Sì") } else { ts!("No") })
    )
}

/// Parte dopo `button returned:` dell'output di `display dialog` → sì/no.
fn parse_macos_confirm(out: &str) -> Option<bool> {
    let button = out.trim().strip_prefix("button returned:")?;
    if button == ts!("Sì") {
        Some(true)
    } else {
        (button == ts!("No")).then_some(false)
    }
}

fn macos_input_script(label: &str) -> String {
    format!(
        "text returned of (display dialog {} with title {} default answer \"\" buttons {{{cancel}, \"OK\"}} default button \"OK\" cancel button {cancel})",
        applescript_quote(label),
        applescript_quote(APP),
        cancel = applescript_quote(ts!("Annulla"))
    )
}

/// Dalle righe stampate da `choose from list` agli indici delle etichette.
fn parse_macos_selection(out: &str, labels: &[String]) -> Option<Vec<usize>> {
    if out.is_empty() {
        return Some(Vec::new());
    }
    let mut idx: Vec<usize> = out
        .split('\n')
        .map(|line| labels.iter().position(|l| l == line))
        .collect::<Option<_>>()?;
    idx.sort_unstable();
    idx.dedup();
    Some(idx)
}

/// Script PowerShell per una finestra con lista (selezione singola o caselle da spuntare).
/// Stampa gli indici scelti separati da virgola; l'annullamento esce con codice 1.
fn windows_list_script(
    title: &str,
    items: &[String],
    preselected: &[bool],
    multiple: bool,
) -> String {
    let list: Vec<String> = items.iter().map(|i| ps_quote(i)).collect();
    let pre: Vec<String> = (0..items.len())
        .map(|i| {
            if preselected.get(i).copied().unwrap_or(false) {
                "1"
            } else {
                "0"
            }
            .to_string()
        })
        .collect();
    let (control, fill, output) = if multiple {
        (
            "CheckedListBox",
            "$lb.CheckOnClick = $true\nfor ($i = 0; $i -lt $items.Count; $i++) { [void]$lb.Items.Add($items[$i]); if ($pre[$i] -eq 1) { $lb.SetItemChecked($i, $true) } }",
            "($lb.CheckedIndices | ForEach-Object { $_ }) -join ','",
        )
    } else {
        (
            "ListBox",
            "foreach ($it in $items) { [void]$lb.Items.Add($it) }\nif ($items.Count -gt 0) { $lb.SelectedIndex = 0 }",
            "$lb.SelectedIndex",
        )
    };
    format!(
        "Add-Type -AssemblyName System.Windows.Forms\n\
         $items = @({items})\n\
         $pre = @({pre})\n\
         $f = New-Object System.Windows.Forms.Form\n\
         $f.Text = {app}; $f.StartPosition = 'CenterScreen'; $f.Width = 520; $f.Height = 420; $f.TopMost = $true\n\
         $f.MinimizeBox = $false; $f.MaximizeBox = $false\n\
         $lb = New-Object System.Windows.Forms.{control}\n\
         $lb.Dock = 'Fill'\n\
         {fill}\n\
         $l = New-Object System.Windows.Forms.Label\n\
         $l.Text = {title}; $l.Dock = 'Top'; $l.Height = 60; $l.Padding = New-Object System.Windows.Forms.Padding(6)\n\
         $p = New-Object System.Windows.Forms.Panel\n\
         $p.Dock = 'Bottom'; $p.Height = 44\n\
         $ok = New-Object System.Windows.Forms.Button\n\
         $ok.Text = 'OK'; $ok.DialogResult = 'OK'; $ok.Left = 300; $ok.Top = 8\n\
         $c = New-Object System.Windows.Forms.Button\n\
         $c.Text = {cancel}; $c.DialogResult = 'Cancel'; $c.Left = 390; $c.Top = 8\n\
         $p.Controls.Add($ok); $p.Controls.Add($c)\n\
         $f.AcceptButton = $ok; $f.CancelButton = $c\n\
         $f.Controls.Add($lb); $f.Controls.Add($l); $f.Controls.Add($p)\n\
         if ($f.ShowDialog() -eq 'OK') {{ [Console]::OutputEncoding = [Text.Encoding]::UTF8; {output} }} else {{ exit 1 }}",
        items = list.join(", "),
        pre = pre.join(", "),
        app = ps_quote(APP),
        title = ps_quote(title),
        cancel = ps_quote(ts!("Annulla")),
    )
}

fn windows_confirm_script(question: &str, default: bool) -> String {
    format!(
        "Add-Type -AssemblyName System.Windows.Forms\n\
         $r = [System.Windows.Forms.MessageBox]::Show({}, {}, 'YesNo', 'Question', {})\n\
         if ($r -eq 'Yes') {{ 'y' }} else {{ 'n' }}",
        ps_quote(question),
        ps_quote(APP),
        if default { "'Button1'" } else { "'Button2'" }
    )
}

fn windows_input_script(label: &str) -> String {
    format!(
        "Add-Type -AssemblyName Microsoft.VisualBasic\n\
         [Console]::OutputEncoding = [Text.Encoding]::UTF8\n\
         [Microsoft.VisualBasic.Interaction]::InputBox({}, {}, '')",
        ps_quote(label),
        ps_quote(APP)
    )
}

/// Lancia un programma e ne restituisce lo stdout senza l'ultimo a capo.
/// Programma assente, uscita con errore (annullato, nessuna sessione grafica) → `None`.
fn run_for_output(mut cmd: Command) -> Result<Option<String>> {
    let out = match cmd.stdin(Stdio::null()).stderr(Stdio::null()).output() {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| tr!("Impossibile aprire la finestra di dialogo")),
    };
    if !out.status.success() {
        return Ok(None);
    }
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    if text.ends_with('\n') {
        text.pop();
        if text.ends_with('\r') {
            text.pop();
        }
    }
    Ok(Some(text))
}

fn run_osascript(script: &str) -> Result<Option<String>> {
    let mut c = Command::new("osascript");
    c.arg("-e").arg(script);
    run_for_output(c)
}

fn run_powershell(script: &str) -> Result<Option<String>> {
    let mut c = Command::new("powershell.exe");
    crate::git::no_console(&mut c);
    c.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", script]);
    run_for_output(c)
}

impl NativePrompter {
    fn list(
        &self,
        title: &str,
        items: &[String],
        preselected: &[bool],
        multiple: bool,
    ) -> Result<Option<Vec<usize>>> {
        require_items(items)?;
        if cfg!(target_os = "macos") {
            let labels = unique_labels(items);
            let Some(out) =
                run_osascript(&macos_list_script(title, &labels, preselected, multiple))?
            else {
                return Ok(None);
            };
            Ok(parse_macos_selection(&out, &labels))
        } else if cfg!(windows) {
            let Some(out) =
                run_powershell(&windows_list_script(title, items, preselected, multiple))?
            else {
                return Ok(None);
            };
            Ok(parse_indices(&out, items.len()).ok())
        } else {
            Ok(None)
        }
    }
}

impl Prompter for NativePrompter {
    fn choose(&self, title: &str, items: &[String]) -> Result<Option<usize>> {
        Ok(self
            .list(title, items, &[], false)?
            .and_then(|v| if v.len() == 1 { Some(v[0]) } else { None }))
    }

    fn choose_many(
        &self,
        title: &str,
        items: &[String],
        preselected: &[bool],
    ) -> Result<Option<Vec<usize>>> {
        self.list(title, items, preselected, true)
    }

    fn confirm(&self, question: &str, default: bool) -> Result<Option<bool>> {
        if cfg!(target_os = "macos") {
            Ok(run_osascript(&macos_confirm_script(question, default))?
                .and_then(|o| parse_macos_confirm(&o)))
        } else if cfg!(windows) {
            Ok(
                run_powershell(&windows_confirm_script(question, default))?.and_then(|o| {
                    match o.trim() {
                        "y" => Some(true),
                        "n" => Some(false),
                        _ => None,
                    }
                }),
            )
        } else {
            Ok(None)
        }
    }

    fn input(&self, label: &str, secret: bool) -> Result<Option<String>> {
        if secret {
            return Ok(None); // un segreto non passa mai da una finestra nativa
        }
        if cfg!(target_os = "macos") {
            run_osascript(&macos_input_script(label))
        } else if cfg!(windows) {
            // InputBox restituisce "" sia per l'annullamento sia per un campo vuoto: "" = annullato.
            Ok(run_powershell(&windows_input_script(label))?.filter(|t| !t.is_empty()))
        } else {
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn scripted_answers_are_consumed_in_order_then_none() {
        let p = ScriptedPrompter::new("1;y;ciao;0,2;n");
        let it = items(&["a", "b", "c"]);
        assert_eq!(p.choose("t", &it).unwrap(), Some(1));
        assert_eq!(p.confirm("q", false).unwrap(), Some(true));
        assert_eq!(p.input("l", false).unwrap(), Some("ciao".to_string()));
        assert_eq!(
            p.choose_many("t", &it, &[false; 3]).unwrap(),
            Some(vec![0, 2])
        );
        assert_eq!(p.confirm("q", true).unwrap(), Some(false));
        assert_eq!(p.choose("t", &it).unwrap(), None);
        assert_eq!(p.confirm("q", true).unwrap(), None);
        assert_eq!(p.input("l", true).unwrap(), None);
        assert_eq!(p.choose_many("t", &it, &[]).unwrap(), None);
    }

    #[test]
    fn scripted_esc_is_a_cancel_and_can_ask_tells_it_from_no_answers() {
        let p = ScriptedPrompter::new("esc;ESC;esc");
        let it = items(&["a", "b"]);
        assert!(p.can_ask());
        assert_eq!(p.choose("t", &it).unwrap(), None);
        assert!(p.can_ask());
        assert_eq!(p.confirm("q", true).unwrap(), None);
        assert!(p.can_ask());
        assert_eq!(p.choose_many("t", &it, &[]).unwrap(), None);
        assert!(!p.can_ask(), "risposte finite: non si può chiedere");
        assert!(!ScriptedPrompter::new("").can_ask());
        assert!(!NullPrompter.can_ask());
    }

    #[test]
    fn scripted_choose_many_forms() {
        let it = items(&["a", "b", "c"]);
        let p = ScriptedPrompter::new("all;;2, 0 ;1,1");
        assert_eq!(p.choose_many("t", &it, &[]).unwrap(), Some(vec![0, 1, 2]));
        assert_eq!(p.choose_many("t", &it, &[]).unwrap(), Some(vec![]));
        assert_eq!(p.choose_many("t", &it, &[]).unwrap(), Some(vec![0, 2]));
        assert_eq!(p.choose_many("t", &it, &[]).unwrap(), Some(vec![1]));
    }

    #[test]
    fn scripted_wrong_form_is_an_error_naming_the_expected_form() {
        let it = items(&["a", "b"]);
        let e = ScriptedPrompter::new("y")
            .choose("t", &it)
            .unwrap_err()
            .to_string();
        assert!(e.contains("choose") && e.contains("indice"), "{e}");
        let e = ScriptedPrompter::new("5")
            .choose("t", &it)
            .unwrap_err()
            .to_string();
        assert!(e.contains("fuori intervallo"), "{e}");
        let e = ScriptedPrompter::new("0")
            .confirm("q", true)
            .unwrap_err()
            .to_string();
        assert!(e.contains("confirm") && e.contains("`y`"), "{e}");
        let e = ScriptedPrompter::new("x")
            .choose_many("t", &it, &[])
            .unwrap_err()
            .to_string();
        assert!(e.contains("choose_many") && e.contains("all"), "{e}");
        let e = ScriptedPrompter::new("0,7")
            .choose_many("t", &it, &[])
            .unwrap_err()
            .to_string();
        assert!(e.contains("fuori intervallo"), "{e}");
    }

    #[test]
    fn scripted_error_still_consumes_the_answer() {
        let p = ScriptedPrompter::new("zzz;y");
        assert!(p.confirm("q", true).is_err());
        assert_eq!(p.confirm("q", true).unwrap(), Some(true));
    }

    #[test]
    fn scripted_with_no_answers_is_always_none() {
        let p = ScriptedPrompter::new("");
        assert_eq!(p.confirm("q", true).unwrap(), None);
        assert_eq!(p.input("l", false).unwrap(), None);
    }

    #[test]
    fn prompter_reads_the_env_var_once_and_keeps_the_cursor() {
        let _g = crate::paths::test_env::lock();
        crate::paths::test_env::set("GHSWITCH_TEST_ANSWERS", "y;n");
        let p = prompter();
        crate::paths::test_env::unset("GHSWITCH_TEST_ANSWERS");
        assert_eq!(p.confirm("q", false).unwrap(), Some(true));
        assert_eq!(p.confirm("q", false).unwrap(), Some(false));
        assert_eq!(p.confirm("q", false).unwrap(), None);
    }

    #[test]
    fn null_prompter_never_answers() {
        let p = NullPrompter;
        let it = items(&["a"]);
        assert_eq!(p.choose("t", &it).unwrap(), None);
        assert_eq!(p.choose_many("t", &it, &[true]).unwrap(), None);
        assert_eq!(p.confirm("q", true).unwrap(), None);
        assert_eq!(p.input("l", false).unwrap(), None);
    }

    #[test]
    fn native_prompter_never_takes_a_secret() {
        assert_eq!(NativePrompter.input("token", true).unwrap(), None);
    }

    #[test]
    fn unique_labels_keeps_the_mapping_unambiguous() {
        let l = unique_labels(&items(&["a", "b", "a", "a\nx"]));
        assert_eq!(l, vec!["a", "b", "a (2)", "a x"]);
        let l = unique_labels(&items(&["a", "a", "a (2)"]));
        assert_eq!(l, vec!["a", "a (2)", "a (2) (2)"]);
        let l = unique_labels(&items(&["a (2)", "a", "a"]));
        assert_eq!(l, vec!["a (2)", "a", "a (3)"]);
        let set: std::collections::HashSet<_> = l.iter().collect();
        assert_eq!(set.len(), l.len());
    }

    #[test]
    fn macos_scripts_quote_user_text() {
        let labels = vec!["x\"y".to_string(), "z".to_string()];
        let s = macos_list_script("Ti\"tolo\\", &labels, &[false, true], true);
        assert!(s.contains("{\"x\\\"y\", \"z\"}"), "{s}");
        assert!(s.contains("with prompt \"Ti\\\"tolo\\\\\""), "{s}");
        assert!(s.contains("default items {\"z\"}"), "{s}");
        assert!(s.contains("multiple selections allowed"), "{s}");
        assert!(!macos_list_script("t", &labels, &[], false).contains("multiple"));
        assert!(macos_confirm_script("a\"b", true).contains("\"a\\\"b\""));
        assert!(macos_confirm_script("q", false).contains("default button \"No\""));
        assert!(macos_input_script("l\"").contains("\"l\\\"\""));
    }

    /// I tre script devono almeno compilare (nessuna finestra: `osacompile` non esegue).
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_scripts_compile() {
        let labels = vec!["uno \"x\"".to_string(), "due \\ ì".to_string()];
        let scripts = [
            macos_list_script("Titolo \"q\"", &labels, &[true, false], true),
            macos_list_script("Titolo", &labels, &[], false),
            macos_confirm_script("Procedo?\nSì \"no\"", true),
            macos_input_script("Nome"),
        ];
        let dir = tempfile::tempdir().unwrap();
        for (n, s) in scripts.iter().enumerate() {
            let out = Command::new("osacompile")
                .arg("-o")
                .arg(dir.path().join(format!("s{n}.scpt")))
                .arg("-e")
                .arg(s)
                .output()
                .expect("osacompile");
            assert!(
                out.status.success(),
                "{s}\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    #[test]
    fn macos_output_parsing() {
        let labels = items(&["uno", "due, tre", "quattro"]);
        assert_eq!(
            parse_macos_selection("due, tre\nuno", &labels),
            Some(vec![0, 1])
        );
        assert_eq!(parse_macos_selection("", &labels), Some(vec![]));
        assert_eq!(parse_macos_selection("boh", &labels), None);
        assert_eq!(parse_macos_confirm("button returned:Sì"), Some(true));
        assert_eq!(parse_macos_confirm("button returned:No\n"), Some(false));
        assert_eq!(parse_macos_confirm("altro"), None);
    }

    #[test]
    fn windows_scripts_quote_user_text() {
        let it = items(&["it's", "b"]);
        let s = windows_list_script("l'ora", &it, &[true, false], true);
        assert!(s.contains("@('it''s', 'b')"), "{s}");
        assert!(s.contains("$l.Text = 'l''ora'"), "{s}");
        assert!(s.contains("CheckedListBox") && s.contains("@(1, 0)"), "{s}");
        assert!(
            windows_list_script("t", &it, &[], false)
                .contains("New-Object System.Windows.Forms.ListBox")
        );
        let s = windows_list_script("l’ora", &items(&["x’y"]), &[], false);
        assert!(s.contains("'l’’ora'") && s.contains("@('x’’y')"), "{s}");
        assert!(
            windows_confirm_script("l'ora", false).contains("'l''ora'")
                && windows_confirm_script("q", false).contains("'Button2'")
        );
        assert!(windows_input_script("l'ora").contains("'l''ora'"));
    }

    #[test]
    fn indices_parsing() {
        assert_eq!(parse_indices("2,0", 3).unwrap(), vec![0, 2]);
        assert_eq!(parse_indices("", 3).unwrap(), Vec::<usize>::new());
        assert!(parse_indices("3", 3).is_err());
        assert!(parse_indices("a", 3).is_err());
    }

    #[test]
    fn applescript_quote_escapes_backslash_and_quote() {
        assert_eq!(applescript_quote("a\"b\\c"), "\"a\\\"b\\\\c\"");
    }

    #[test]
    fn ps_quote_doubles_single_quotes() {
        assert_eq!(ps_quote("it's"), "'it''s'");
    }

    #[test]
    fn ps_quote_doubles_typographic_single_quotes_too() {
        for q in ['\u{2018}', '\u{2019}', '\u{201A}', '\u{201B}'] {
            assert_eq!(ps_quote(&format!("a{q}b")), format!("'a{q}{q}b'"), "{q:?}");
        }
        // niente può chiudere la stringa: dentro gli apici ogni apice è in coppia
        let quoted = ps_quote("x’; calc; ‘y‚‛'");
        let inner = &quoted[1..quoted.len() - 1];
        let mut chars = inner.chars().peekable();
        while let Some(c) = chars.next() {
            if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
                assert_eq!(chars.next(), Some(c), "{quoted}");
            }
        }
    }
}
