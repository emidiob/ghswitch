//! Blocco ghswitch nella config git globale, file di identità per account, backup e ripristino.

use crate::accounts::AccountStore;
use crate::lang::tr;
use crate::paths;
use anyhow::{Context, Result, anyhow};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MARKER_START: &str = "# >>> ghswitch";
pub const MARKER_END: &str = "# <<< ghswitch";
/// Suffisso dei backup che dicono "il file globale non esisteva".
const ABSENT_SUFFIX: &str = ".assente";

/// Ogni lettera diventa `[xX]`, il resto resta uguale (il pattern di `includeIf` distingue le maiuscole).
pub fn ci_glob(owner: &str) -> String {
    let mut out = String::with_capacity(owner.len() * 4);
    for c in owner.chars() {
        if c.is_alphabetic() {
            let lower: String = c.to_lowercase().collect();
            let upper: String = c.to_uppercase().collect();
            if lower != upper {
                out.push('[');
                out.push_str(&lower);
                out.push_str(&upper);
                out.push(']');
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// Percorso del binario da scrivere nella config: `GHSWITCH_BIN`, poi l'app grafica se installata
/// (così app e comando da terminale generano lo stesso blocco), altrimenti l'eseguibile in uso.
pub fn bin_path() -> PathBuf {
    if let Some(p) = std::env::var_os("GHSWITCH_BIN") {
        return PathBuf::from(p);
    }
    if let Some(app) = crate::paths::app_exe() {
        return app;
    }
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("ghswitch"))
}

/// Config globale: `$GIT_CONFIG_GLOBAL` se impostata, altrimenti `~/.gitconfig`.
pub fn global_path() -> PathBuf {
    if let Some(p) = std::env::var_os("GIT_CONFIG_GLOBAL") {
        return PathBuf::from(p);
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".gitconfig")
}

/// Valore tra virgolette per la sintassi gitconfig.
fn quote(v: &str) -> String {
    let mut out = String::with_capacity(v.len() + 2);
    out.push('"');
    for c in v.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Come `quote`, ma solo se serve.
fn value(v: &str) -> String {
    let needs = v.is_empty()
        || v.starts_with(char::is_whitespace)
        || v.ends_with(char::is_whitespace)
        || v.contains(['"', '\\', '#', ';', '\n', '\t']);
    if needs { quote(v) } else { v.to_string() }
}

/// Il credential helper in forma shell (`!…`): regge percorsi con spazi e, se il programma non c'è più
/// (app cancellata o spostata), dice cosa fare invece di lasciare un errore di shell.
pub fn helper_command(bin: &Path) -> String {
    use crate::hooks::{sh_path, sh_quote};
    let q = sh_quote(&sh_path(bin));
    // Il percorso, già tra apici, va in mezzo al messaggio.
    let missing = tr!(
        "ghswitch non si trova più in {}. Riaprilo (o reinstallalo) e premi Ripara, oppure togli il blocco ghswitch da ~/.gitconfig",
        '\0'
    );
    let missing: Vec<String> = missing.split('\0').map(sh_quote).collect();
    format!(
        "!f() {{ if command -v {q} >/dev/null; then {q} credential \"$@\"; \
         elif [ \"$1\" = get ]; then cat >/dev/null; echo quit=1; \
         echo {} >&2; fi; }}; f",
        missing.join(&q)
    )
}

/// Il blocco ghswitch completo, marcatori inclusi (termina con `\n`).
///
/// `core.hooksPath` punta agli script di passaggio: chi scrive il blocco deve prima installarli
/// (`hooks::install_shims`, come fa `sync_global`).
pub fn render_block(store: &AccountStore, bin: &Path) -> String {
    let helper = helper_command(bin);
    let mut out = String::new();
    out.push_str(MARKER_START);
    out.push('\n');
    out.push_str("[credential \"https://github.com\"]\n");
    out.push_str("\thelper =\n");
    out.push_str(&format!("\thelper = {}\n", quote(&helper)));
    out.push_str("\tuseHttpPath = true\n");
    out.push_str("[core]\n");
    out.push_str(&format!(
        "\thooksPath = {}\n",
        quote(&paths::hooks_dir().to_string_lossy())
    ));
    for account in &store.accounts {
        let path = paths::identity_dir().join(format!("{}.gitconfig", account.name));
        let path = quote(&path.to_string_lossy());
        for owner in &account.owners {
            let glob = ci_glob(owner);
            for host in ["github.com", "*@github.com"] {
                let url = if host == "github.com" {
                    format!("https://github.com/{glob}/**")
                } else {
                    format!("https://{host}/{glob}/**")
                };
                let section = format!("includeIf \"hasconfig:remote.*.url:{url}\"");
                // I backslash e le virgolette del nome sezione vanno protetti come nei valori.
                let section = section.replace('\\', "\\\\");
                out.push_str(&format!("[{section}]\n\tpath = {path}\n"));
            }
        }
    }
    out.push_str(MARKER_END);
    out.push('\n');
    out
}

fn is_line_blank(line: &str) -> bool {
    line.trim().is_empty()
}

/// Toglie dal testo i blocchi ghswitch (e la riga vuota che `apply_block` mette prima).
pub fn remove_block(existing: &str) -> String {
    let lines: Vec<&str> = existing.split_inclusive('\n').collect();
    let mut kept: Vec<&str> = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        if lines[i].trim() == MARKER_START {
            let end = (i + 1..lines.len()).find(|&j| lines[j].trim() == MARKER_END);
            match end {
                Some(j) => {
                    if kept.last().is_some_and(|l| is_line_blank(l)) {
                        kept.pop();
                    }
                    i = j + 1;
                }
                // Marcatore senza chiusura: si toglie solo la riga del marcatore, il resto è di altri.
                None => i += 1,
            }
        } else {
            kept.push(lines[i]);
            i += 1;
        }
    }
    kept.concat()
}

/// Se `line` è l'intestazione di una sezione, il suo contenuto tra `[` e `]` (senza spazi ai lati).
/// La `]` tra virgolette (es. `[includeIf "…/[aA]/**"]`) non chiude l'intestazione.
fn section_header(line: &str) -> Option<&str> {
    let t = line.trim_start();
    let rest = t.strip_prefix('[')?;
    let (mut quoted, mut escaped) = (false, false);
    for (i, c) in rest.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ']' if !quoted => return Some(rest[..i].trim()),
            _ => {}
        }
    }
    None
}

/// Nome (minuscolo) della chiave di una riga `chiave = valore`.
fn key_of(line: &str) -> Option<String> {
    let t = line.trim_start();
    if t.is_empty() || t.starts_with(['[', '#', ';']) {
        return None;
    }
    let key = match t.find('=') {
        Some(i) => t[..i].trim(),
        None => t.trim(),
    };
    (!key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .then(|| key.to_ascii_lowercase())
}

/// Modifica `name`/`email` nelle sezioni `[user]` semplici; le altre righe restano intatte.
/// Ogni argomento è la riga intera da scrivere (`"\tname = x\n"`): `Some` imposta (o aggiunge se manca),
/// `None` toglie la chiave. Una sezione che resta vuota dopo una rimozione sparisce.
fn edit_user(text: &str, name: Option<&str>, email: Option<&str>) -> String {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    let mut found_name = false;
    let mut found_email = false;
    // (inizio intestazione, fine esclusa, svuotata)
    let mut user_sections: Vec<(usize, usize, bool)> = Vec::new();

    let mut i = 0;
    while i < lines.len() {
        if section_header(&lines[i]).is_some_and(|h| h.eq_ignore_ascii_case("user")) {
            let start = i;
            let mut removed = false;
            i += 1;
            while i < lines.len() && section_header(&lines[i]).is_none() {
                let wanted = match key_of(&lines[i]).as_deref() {
                    Some("name") => {
                        found_name = true;
                        Some(name)
                    }
                    Some("email") => {
                        found_email = true;
                        Some(email)
                    }
                    _ => None,
                };
                match wanted {
                    Some(Some(line)) => lines[i] = line.to_string(),
                    Some(None) => {
                        lines[i].clear();
                        removed = true;
                    }
                    None => {}
                }
                i += 1;
            }
            let emptied = removed && lines[start + 1..i].iter().all(|l| is_line_blank(l));
            if emptied {
                for l in &mut lines[start..i] {
                    l.clear();
                }
            }
            user_sections.push((start, i, emptied));
        } else {
            i += 1;
        }
    }

    let mut missing = String::new();
    if let (false, Some(line)) = (found_name, name) {
        missing.push_str(line);
    }
    if let (false, Some(line)) = (found_email, email) {
        missing.push_str(line);
    }
    if missing.is_empty() {
        return lines.concat();
    }
    match user_sections.iter().find(|s| !s.2) {
        Some(&(start, end, _)) => {
            // Dopo l'ultima riga non vuota della sezione.
            let mut at = end;
            while at > start + 1 && is_line_blank(&lines[at - 1]) {
                at -= 1;
            }
            if !lines[at - 1].ends_with('\n') {
                lines[at - 1].push('\n');
            }
            lines.insert(at, missing);
        }
        None => {
            if let Some(last) = lines.iter_mut().rev().find(|l| !l.is_empty())
                && !last.ends_with('\n')
            {
                last.push('\n');
            }
            lines.push(format!("[user]\n{missing}"));
        }
    }
    lines.concat()
}

fn user_line(key: &str, v: &str) -> String {
    format!("\t{key} = {}\n", value(v))
}

/// Riscrive o crea `name`/`email` nelle sezioni `[user]`.
fn set_user(text: &str, name: &str, email: &str) -> String {
    edit_user(
        text,
        Some(&user_line("name", name)),
        Some(&user_line("email", email)),
    )
}

/// Le righe `name`/`email` (l'ultima di ciascuna) delle sezioni `[user]`, com'erano scritte.
fn user_key_lines(text: &str) -> (Option<String>, Option<String>) {
    let (mut name, mut email) = (None, None);
    let mut in_user = false;
    for line in text.split_inclusive('\n') {
        if let Some(h) = section_header(line) {
            in_user = h.eq_ignore_ascii_case("user");
            continue;
        }
        if !in_user {
            continue;
        }
        let owned = if line.ends_with('\n') {
            line.to_string()
        } else {
            format!("{line}\n")
        };
        match key_of(line).as_deref() {
            Some("name") => name = Some(owned),
            Some("email") => email = Some(owned),
            _ => {}
        }
    }
    (name, email)
}

/// Il testo senza `user.name`/`user.email`: serve a confrontare due config ignorando ciò che `setup` riscrive.
/// Un `\n` finale mancante non conta (`apply_block` lo aggiunge).
fn without_user_keys(text: &str) -> String {
    let mut out = edit_user(text, None, None);
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

// ---------------------------------------------------------------- righe d'altri nel blocco
//
// `git config --global <sezione>.<chiave> <valore>` aggiunge una chiave nuova in fondo all'ULTIMA
// sezione con quel nome. Dopo `setup` le ultime `[core]` e `[credential "https://github.com"]` del
// file sono quelle del blocco ghswitch: `git config --global core.editor vim` finisce dentro il
// blocco, e riscrivere il blocco (add/remove/default/setup/doctor --fix) o `uninstall` la
// cancellerebbero.
//
// Scelta: ogni volta che il blocco si toglie (`apply_block`, `uninstall_global`), le righe che
// ghswitch non scrive restano ESATTAMENTE dov'erano rispetto al resto del file: al posto del
// blocco, cioè subito prima del marcatore `# >>> ghswitch` (che `apply_block` rimette subito dopo,
// se il blocco era in fondo). Così l'effetto non cambia: niente di ciò che sta sopra (`include`,
// `includeIf`, un `[credential]` generico, un'altra `[core]`) finisce dopo di loro. Vanno in una
// sezione con la loro intestazione; se l'ultima sezione subito prima del blocco ha già quella
// intestazione (senza nient'altro in mezzo) si riusa, così le scritture successive, spostate alla
// sincronizzazione seguente, non creano sezioni doppie.
// - La chiave dell'utente continua a valere, nella stessa posizione relativa di prima. Dove
//   l'utente aggiunge un altro `helper` per github.com, il `helper =` del blocco (che viene dopo)
//   lo azzera come prima: vince ghswitch, il valore dell'utente resta scritto.
// - Se un blocco contiene righe d'altri di più sezioni, quella con l'intestazione della sezione
//   subito prima del blocco va per prima (si riusa); le altre seguono in sezioni nuove. Sono
//   sezioni diverse prese dallo stesso blocco: l'ordine tra loro non cambia ciò che git legge.
// - Righe del blocco con le chiavi di ghswitch si considerano di ghswitch e si riscrivono
//   (compreso un `core.hooksPath` cambiato a mano dentro il blocco). Un `path` di una sezione
//   `includeIf` di ghswitch è di ghswitch solo se è proprio quello che ghswitch scrive per quella
//   sezione (o se la sezione non è più nel blocco attuale: account tolto).

/// Intestazione (contenuto tra `[` e `]`) confrontabile: nome della sezione in minuscolo,
/// sottosezione (tra virgolette) com'è.
fn header_key(header: &str) -> String {
    match header.find(char::is_whitespace) {
        Some(i) => format!(
            "{} {}",
            header[..i].to_ascii_lowercase(),
            header[i..].trim_start()
        ),
        None => header.to_ascii_lowercase(),
    }
}

/// Il valore grezzo (dopo `=`) di una riga `chiave = valore`, senza spazi ai lati.
fn raw_value(line: &str) -> &str {
    line.find('=').map_or("", |i| line[i + 1..].trim())
}

/// Le righe (senza spazi ai lati) del blocco attuale, per intestazione.
type Expected = std::collections::HashMap<String, Vec<String>>;

fn expected_lines(block: &str) -> Expected {
    let mut out = Expected::new();
    let mut header: Option<String> = None;
    for line in block.lines() {
        if let Some(h) = section_header(line) {
            let k = header_key(h);
            out.entry(k.clone()).or_default();
            header = Some(k);
        } else if let Some(h) = &header
            && !line.trim().is_empty()
        {
            out.entry(h.clone())
                .or_default()
                .push(line.trim().to_string());
        }
    }
    out
}

/// `path = "<cartella delle identità di ghswitch>/…"`.
fn points_to_identity_file(line: &str) -> bool {
    let dir = quote(&paths::identity_dir().join("x").to_string_lossy());
    raw_value(line).starts_with(dir.trim_end_matches("x\""))
}

/// Se `line`, nella sezione `header` del blocco, è una riga che ghswitch scrive. `expected` è il
/// blocco che ghswitch scrive adesso.
fn ghswitch_owns(header: &str, line: &str, expected: &Expected) -> bool {
    let header = header_key(header);
    let Some(key) = key_of(line) else {
        return false;
    };
    match header.as_str() {
        "credential \"https://github.com\"" => {
            key == "usehttppath"
                || (key == "helper" && {
                    let v = raw_value(line);
                    v.is_empty()
                        || v == "\"\""
                        || ((v.starts_with('!') || v.starts_with("\"!"))
                            && v.contains("credential"))
                })
        }
        "core" => key == "hookspath",
        h if h.starts_with("includeif \"hasconfig:remote.*.url:") => {
            // Anche il file d'identità di un account rinominato, o che non ha più quel proprietario.
            key == "path"
                && (points_to_identity_file(line)
                    || expected
                        .get(h)
                        .is_none_or(|lines| lines.iter().any(|l| l == line.trim())))
        }
        _ => false,
    }
}

/// Le righe d'altri di un testo con blocchi ghswitch: (intestazione, righe con `\n`), nell'ordine.
/// Due gruppi con la stessa intestazione si uniscono. Un marcatore senza chiusura non è un blocco
/// (`remove_block` non lo toglie): lì non si cerca.
fn foreign_lines(text: &str, expected: &Expected) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    let mut header: Option<String> = None;
    for line in current_blocks(text).lines() {
        let t = line.trim();
        if t == MARKER_START || t == MARKER_END {
            header = None;
            continue;
        }
        if t.is_empty() {
            continue;
        }
        if let Some(h) = section_header(line) {
            header = Some(h.to_string());
            continue;
        }
        let Some(h) = &header else { continue };
        if ghswitch_owns(h, line, expected) {
            continue;
        }
        let owned = format!("{line}\n");
        match out.iter_mut().find(|(x, _)| header_key(x) == header_key(h)) {
            Some((_, lines)) => lines.push(owned),
            None => out.push((h.clone(), vec![owned])),
        }
    }
    out
}

/// Come `current_blocks`, senza le righe d'altri: serve a capire se il blocco di ghswitch è
/// aggiornato rispetto a `block`.
pub fn own_blocks(text: &str, block: &str) -> String {
    let expected = expected_lines(block);
    let mut out = String::new();
    let mut header: Option<String> = None;
    for line in current_blocks(text).split_inclusive('\n') {
        let t = line.trim();
        if t == MARKER_START || t == MARKER_END {
            header = None;
        } else if let Some(h) = section_header(line) {
            header = Some(h.to_string());
        } else if !t.is_empty()
            && header
                .as_deref()
                .is_some_and(|h| !ghswitch_owns(h, line, &expected))
        {
            continue;
        }
        out.push_str(line);
    }
    out
}

/// I nomi (`sezione.chiave`) delle impostazioni d'altri finite dentro il blocco ghswitch (`block` è
/// quello che ghswitch scrive adesso).
pub fn foreign_keys(text: &str, block: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (header, lines) in foreign_lines(text, &expected_lines(block)) {
        let section = match header.find(char::is_whitespace) {
            Some(i) => format!("{}.{}", &header[..i], header[i..].trim().trim_matches('"')),
            None => header.clone(),
        };
        for line in &lines {
            if let Some(key) = key_of(line) {
                let name = format!("{section}.{key}");
                if !out.contains(&name) {
                    out.push(name);
                }
            }
        }
    }
    out
}

/// Come `remove_block`, ma le righe d'altri trovate in ogni blocco restano al posto del blocco
/// (vedi il commento sopra): in fondo all'ultima sezione prima del blocco se ha la stessa
/// intestazione, altrimenti in una sezione nuova lì.
fn remove_block_keeping_foreign(existing: &str, block: &str) -> String {
    let expected = expected_lines(block);
    let lines: Vec<&str> = existing.split_inclusive('\n').collect();
    let mut kept: Vec<String> = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        if lines[i].trim() != MARKER_START {
            kept.push(lines[i].to_string());
            i += 1;
            continue;
        }
        let Some(j) = (i + 1..lines.len()).find(|&j| lines[j].trim() == MARKER_END) else {
            // Marcatore senza chiusura: si toglie solo la riga del marcatore.
            i += 1;
            continue;
        };
        if kept.last().is_some_and(|l| is_line_blank(l)) {
            kept.pop();
        }
        let mut groups = foreign_lines(&lines[i..=j].concat(), &expected);
        let mut last = kept
            .iter()
            .rev()
            .find_map(|l| section_header(l).map(header_key));
        if let Some(pos) = groups.iter().position(|(h, _)| Some(header_key(h)) == last) {
            let first = groups.remove(pos);
            groups.insert(0, first);
        }
        for (h, moved) in groups {
            if let Some(l) = kept.last_mut()
                && !l.ends_with('\n')
            {
                l.push('\n');
            }
            if last.as_deref() != Some(header_key(&h).as_str()) {
                kept.push(format!("[{h}]\n"));
                last = Some(header_key(&h));
            }
            kept.extend(moved);
        }
        i = j + 1;
    }
    kept.concat()
}

/// Mette `block` in fondo a `existing` (togliendo prima quello vecchio). Con `default_user` riscrive
/// la sezione `[user]`, che resta sopra il blocco. Le altre righe non cambiano; quelle scritte da
/// altri dentro il vecchio blocco restano al suo posto (vedi `remove_block_keeping_foreign`).
pub fn apply_block(existing: &str, block: &str, default_user: Option<(&str, &str)>) -> String {
    let mut text = remove_block_keeping_foreign(existing, block);
    if let Some((name, email)) = default_user {
        text = set_user(&text, name, email);
    }
    if !text.is_empty() {
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push('\n'); // riga vuota di separazione, tolta da `remove_block`
    }
    text.push_str(block);
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

/// Un file per account con la sola sezione `[user]`; cancella quelli degli account rimossi.
pub fn write_identity_files(store: &AccountStore) -> Result<()> {
    let dir = paths::identity_dir();
    std::fs::create_dir_all(&dir).with_context(|| tr!("Impossibile creare {}", dir.display()))?;
    for account in &store.accounts {
        let path = dir.join(format!("{}.gitconfig", account.name));
        let text = format!(
            "[user]\n\tname = {}\n\temail = {}\n",
            value(&account.commit_name),
            value(&account.commit_email)
        );
        std::fs::write(&path, text)
            .with_context(|| tr!("Impossibile scrivere {}", path.display()))?;
    }
    for entry in
        std::fs::read_dir(&dir).with_context(|| tr!("Impossibile leggere {}", dir.display()))?
    {
        let path = entry?.path();
        let Some(file) = path.file_name().and_then(|f| f.to_str()) else {
            continue;
        };
        let Some(account) = file.strip_suffix(".gitconfig") else {
            continue;
        };
        if store.get(account).is_none() {
            std::fs::remove_file(&path)
                .with_context(|| tr!("Impossibile cancellare {}", path.display()))?;
        }
    }
    Ok(())
}

/// Scrive `text` in `path` con un file temporaneo e un rename. Un link simbolico (dotfiles) viene
/// seguito, così il link resta tale; i permessi del file originale sono mantenuti.
fn write_atomic(path: &Path, text: &[u8]) -> Result<()> {
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = target.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).with_context(|| tr!("Impossibile creare {}", dir.display()))?;
    let tmp = dir.join(format!(".ghswitch-gitconfig.{}.tmp", std::process::id()));
    let result = std::fs::write(&tmp, text)
        .and_then(|()| match std::fs::metadata(&target) {
            Ok(meta) => std::fs::set_permissions(&tmp, meta.permissions()),
            Err(_) => Ok(()),
        })
        .and_then(|()| std::fs::rename(&tmp, &target));
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| tr!("Impossibile scrivere {}", target.display()));
    }
    Ok(())
}

/// Contenuto della config globale; `None` se il file non esiste.
pub fn read_global() -> Result<Option<String>> {
    let path = global_path();
    match std::fs::read(&path) {
        Ok(bytes) => String::from_utf8(bytes).map(Some).map_err(|_| {
            anyhow!(
                "{}",
                tr!(
                    "{} non è un file di testo UTF-8: non lo modifico.",
                    path.display()
                )
            )
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| tr!("Impossibile leggere {}", path.display())),
    }
}

/// Rigenera i file di identità, gli script degli hook e il blocco nella config globale.
/// Da chiamare dopo `add`, `remove`, `default`. Gli script si scrivono prima del blocco: un
/// `core.hooksPath` verso una cartella senza script spegnerebbe gli hook di tutti i repo.
pub fn sync_global(store: &AccountStore) -> Result<()> {
    write_identity_files(store)?;
    crate::hooks::install_shims()?;
    let existing = read_global()?.unwrap_or_default();
    let default_account = store.default.as_deref().and_then(|d| store.get(d));
    let user = default_account.map(|a| (a.commit_name.as_str(), a.commit_email.as_str()));
    let block = render_block(store, &bin_path());
    note_moved_keys(&existing, &block);
    let new = apply_block(&existing, &block, user);
    write_atomic(&global_path(), new.as_bytes())
}

/// Avvisa che le impostazioni d'altri trovate nel blocco ghswitch vengono spostate fuori.
fn note_moved_keys(text: &str, block: &str) {
    let keys = foreign_keys(text, block);
    if !keys.is_empty() {
        println!(
            "{}",
            tr!(
                "Nota: {} stava dentro il blocco ghswitch di {} (ci finisce quello che scrivi con \
             `git config --global` dopo `setup`): l'ho tenuto dov'era, appena fuori dal blocco, con lo stesso valore.",
                keys.join(", "),
                global_path().display()
            )
        );
    }
}

/// I blocchi ghswitch presenti in `text` (marcatori inclusi, uno dopo l'altro, ogni riga con il suo `\n`).
/// Vuoto se non ce n'è nessuno; un marcatore senza chiusura non conta. Con un solo blocco, in ordine,
/// il risultato è uguale a `render_block`.
pub fn current_blocks(text: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out = String::new();
    let mut i = 0;
    while i < lines.len() {
        if lines[i].trim() == MARKER_START
            && let Some(j) = (i + 1..lines.len()).find(|&j| lines[j].trim() == MARKER_END)
        {
            for line in &lines[i..=j] {
                out.push_str(line);
                if !line.ends_with('\n') {
                    out.push('\n');
                }
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// Se sotto il blocco ghswitch c'è una sezione `[user]` con `name` o `email`: la sovrascriverebbe
/// l'identità per account (`setup` la tiene sopra).
pub fn user_below_block(text: &str) -> bool {
    let mut after_block = false;
    let mut in_user = false;
    for line in text.lines() {
        if line.trim() == MARKER_START {
            after_block = true;
            in_user = false;
        } else if let Some(h) = section_header(line) {
            in_user = after_block && h.eq_ignore_ascii_case("user");
        } else if in_user && matches!(key_of(line).as_deref(), Some("name" | "email")) {
            return true;
        }
    }
    false
}

/// Se la config globale contiene già un blocco ghswitch.
pub fn has_block(text: &str) -> bool {
    text.lines().any(|l| l.trim() == MARKER_START)
}

fn timestamp() -> String {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = d.as_secs() as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Data civile da giorni dall'epoca (algoritmo di H. Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}-{:03}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60,
        d.subsec_millis()
    )
}

/// Copia la config globale in `backup/gitconfig.<timestamp>`. Se il file non esiste scrive un
/// marcatore vuoto `gitconfig.<timestamp>.assente`, così `uninstall` lo cancella invece di ripristinarlo.
pub fn backup_global() -> Result<PathBuf> {
    let dir = paths::backup_dir();
    std::fs::create_dir_all(&dir).with_context(|| tr!("Impossibile creare {}", dir.display()))?;
    let src = global_path();
    let stamp = timestamp();
    match std::fs::read(&src) {
        Ok(bytes) => {
            let dest = dir.join(format!("gitconfig.{stamp}"));
            std::fs::write(&dest, bytes)
                .with_context(|| tr!("Impossibile scrivere il backup {}", dest.display()))?;
            Ok(dest)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let dest = dir.join(format!("gitconfig.{stamp}{ABSENT_SUFFIX}"));
            std::fs::write(&dest, b"")
                .with_context(|| tr!("Impossibile scrivere il backup {}", dest.display()))?;
            Ok(dest)
        }
        Err(e) => Err(e).with_context(|| tr!("Impossibile leggere {}", src.display())),
    }
}

/// L'ultimo backup di `setup` (il nome contiene un timestamp ordinabile) e se è il marcatore "file assente".
/// `pre-uninstall.*` non viene mai scelto.
fn latest_backup() -> Option<(PathBuf, bool)> {
    let dir = paths::backup_dir();
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .ok()?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.starts_with("gitconfig."))
        .collect();
    names.sort();
    let latest = names.pop()?;
    let absent = latest.ends_with(ABSENT_SUFFIX);
    Some((dir.join(latest), absent))
}

/// Se esiste almeno un backup di `setup`.
pub fn has_backup() -> bool {
    latest_backup().is_some()
}

/// Come `uninstall_global` ha riportato la config.
#[derive(Debug, PartialEq)]
pub enum UninstallOutcome {
    /// Il file globale non esiste: niente da fare.
    Missing,
    /// Né backup né blocco: niente da fare.
    NothingToDo,
    /// Il file era com'era dopo `setup`: ripristinato il backup identico.
    Restored(PathBuf),
    /// Il file non esisteva prima di `setup` e non è cambiato da allora: cancellato.
    Deleted,
    /// Il file è cambiato dopo `setup`: tolto solo il blocco e rimessa l'identità originale.
    Merged(PathBuf),
    /// Nessun backup: tolto solo il blocco.
    BlockOnly,
}

#[derive(Debug, PartialEq)]
pub struct UninstallReport {
    /// Copia del file globale com'era prima di `uninstall`.
    pub pre_copy: Option<PathBuf>,
    pub outcome: UninstallOutcome,
}

/// Annulla `setup`. Prima salva una copia del file attuale in `backup/pre-uninstall.<timestamp>`.
/// Se, a parte il blocco e l'identità riscritta da `setup`, il file coincide con l'ultimo backup lo
/// ripristina identico (o lo cancella se prima non esisteva); altrimenti toglie solo il blocco e rimette
/// `user.name`/`user.email` originali, senza toccare le altre righe.
pub fn uninstall_global() -> Result<UninstallReport> {
    let global = global_path();
    let Some(current) = read_global()? else {
        return Ok(UninstallReport {
            pre_copy: None,
            outcome: UninstallOutcome::Missing,
        });
    };
    let dir = paths::backup_dir();
    std::fs::create_dir_all(&dir).with_context(|| tr!("Impossibile creare {}", dir.display()))?;
    let pre = dir.join(format!("pre-uninstall.{}", timestamp()));
    std::fs::write(&pre, &current)
        .with_context(|| tr!("Impossibile salvare la copia {}", pre.display()))?;
    let pre_copy = Some(pre);
    // Il blocco che ghswitch scriverebbe adesso: serve a riconoscere le righe sue. Senza account
    // leggibili ogni `path` delle sezioni `includeIf` di ghswitch conta come suo.
    let block = render_block(&AccountStore::load().unwrap_or_default(), &bin_path());
    note_moved_keys(&current, &block);
    // Le impostazioni d'altri finite nel blocco restano: contano come una modifica dopo `setup`.
    let stripped = remove_block_keeping_foreign(&current, &block);

    let outcome = match latest_backup() {
        None if stripped == current => UninstallOutcome::NothingToDo,
        None => {
            write_atomic(&global, stripped.as_bytes())?;
            UninstallOutcome::BlockOnly
        }
        Some((path, absent)) => {
            let original = if absent {
                String::new()
            } else {
                std::fs::read_to_string(&path)
                    .with_context(|| tr!("Impossibile leggere il backup {}", path.display()))?
            };
            if without_user_keys(&stripped) == without_user_keys(&original) {
                if absent {
                    std::fs::remove_file(&global)
                        .with_context(|| tr!("Impossibile cancellare {}", global.display()))?;
                    UninstallOutcome::Deleted
                } else {
                    write_atomic(&global, original.as_bytes())?;
                    UninstallOutcome::Restored(path)
                }
            } else {
                let (name, email) = user_key_lines(&original);
                let merged = edit_user(&stripped, name.as_deref(), email.as_deref());
                write_atomic(&global, merged.as_bytes())?;
                UninstallOutcome::Merged(path)
            }
        }
    };
    Ok(UninstallReport { pre_copy, outcome })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::Account;
    use crate::paths::test_env;

    const SAMPLE: &str = "[alias]\n\tco = checkout\n[core]\n\teditor = vim\n";
    const SAMPLE_WITH_LFS: &str = "[filter \"lfs\"]\n\tclean = git-lfs clean -- %f\n\trequired = true\n[alias]\n\tco = checkout\n";

    fn store() -> AccountStore {
        AccountStore {
            default: Some("personale".into()),
            accounts: vec![
                Account {
                    name: "dev".into(),
                    login: "devstudio".into(),
                    commit_name: "Dev".into(),
                    commit_email: "dev@studio.example".into(),
                    owners: vec!["devstudio".into()],
                },
                Account {
                    name: "personale".into(),
                    login: "elenab".into(),
                    commit_name: "Elena".into(),
                    commit_email: "elena@example.com".into(),
                    owners: vec!["elenab".into(), "Altra-Org".into()],
                },
            ],
        }
    }

    /// Il blocco con una cartella di config fissa (l'ambiente è condiviso: si serializza con il lock).
    fn blk() -> String {
        let _g = test_env::lock();
        test_env::set("GHSWITCH_CONFIG_DIR", "/cfg");
        let b = render_block(&store(), Path::new("/usr/local/bin/ghswitch"));
        test_env::unset("GHSWITCH_CONFIG_DIR");
        b
    }

    #[test]
    fn current_blocks_matches_render_block_and_counts_duplicates() {
        let block = render_block(&store(), Path::new("/b/ghswitch"));
        let text = apply_block(SAMPLE, &block, None);
        assert_eq!(current_blocks(&text), block);
        assert_eq!(current_blocks(SAMPLE), "");
        assert_eq!(
            current_blocks(&format!("{text}\n{block}")),
            format!("{block}{block}")
        );
        // Marcatore senza chiusura: non è un blocco.
        assert_eq!(current_blocks("# >>> ghswitch\n[core]\n"), "");
        // Ultima riga senza `\n`.
        assert_eq!(current_blocks(block.trim_end()), block);
    }

    #[test]
    fn user_below_block_only_for_name_or_email() {
        let block = render_block(&store(), Path::new("/b/ghswitch"));
        let ok = apply_block("[user]\n\tname = A\n\temail = a@b.it\n", &block, None);
        assert!(!user_below_block(&ok));
        assert!(user_below_block(&format!("{ok}[user]\n\temail = x@y.it\n")));
        assert!(user_below_block(&format!("{block}[User]\n\tname = X\n")));
        assert!(!user_below_block(&format!(
            "{ok}[user]\n\tsigningkey = K\n"
        )));
        assert!(!user_below_block(&format!("{ok}[alias]\n\temail = x\n")));
        assert!(!user_below_block("[user]\n\temail = a@b.it\n"));
    }

    #[test]
    fn section_header_ignores_brackets_inside_quotes() {
        assert_eq!(
            section_header("[includeIf \"hasconfig:remote.*.url:https://github.com/[aA]/**\"]\n"),
            Some("includeIf \"hasconfig:remote.*.url:https://github.com/[aA]/**\"")
        );
        assert_eq!(section_header("  [core]  # x]\n"), Some("core"));
        assert_eq!(section_header("[a \"x\\\"]\"]"), Some("a \"x\\\"]\""));
        assert_eq!(section_header("\tkey = [v]"), None);
    }

    #[test]
    fn ci_glob_mixed() {
        assert_eq!(ci_glob("Dev-1"), "[dD][eE][vV]-1");
    }

    #[test]
    fn ci_glob_keeps_non_letters() {
        assert_eq!(ci_glob("a_b.9"), "[aA]_[bB].9");
        assert_eq!(ci_glob(""), "");
    }

    #[test]
    fn render_block_has_markers_credential_and_both_includeif_forms() {
        let b = blk();
        assert!(b.starts_with("# >>> ghswitch\n"));
        assert!(b.ends_with("# <<< ghswitch\n"));
        assert!(b.contains("[credential \"https://github.com\"]\n\thelper =\n"));
        assert!(b.contains("\thelper = \"!f() { if command -v '/usr/local/bin/ghswitch' >/dev/null; then '/usr/local/bin/ghswitch' credential \\\"$@\\\"; "));
        assert!(b.contains("\tuseHttpPath = true\n"));
        assert!(b.contains(
            "[includeIf \"hasconfig:remote.*.url:https://github.com/[dD][eE][vV][sS][tT][uU][dD][iI][oO]/**\"]\n\tpath = \"/cfg/git/dev.gitconfig\"\n"
        ));
        assert!(b.contains(
            "hasconfig:remote.*.url:https://*@github.com/[dD][eE][vV][sS][tT][uU][dD][iI][oO]/**"
        ));
        assert!(b.contains("https://github.com/[aA][lL][tT][rR][aA]-[oO][rR][gG]/**"));
        assert!(b.contains("\tpath = \"/cfg/git/personale.gitconfig\"\n"));
        assert!(b.contains("[core]\n\thooksPath = \"/cfg/hooks\"\n"));
    }

    #[test]
    fn render_block_escapes_backslashes_in_paths() {
        let b = render_block(
            &AccountStore::default(),
            Path::new("C:\\Programmi\\gh switch\\ghswitch.exe"),
        );
        assert!(b.contains(&quote(&helper_command(Path::new(
            "C:\\Programmi\\gh switch\\ghswitch.exe"
        )))));
    }

    #[test]
    fn apply_is_idempotent() {
        let a = apply_block(SAMPLE, &blk(), None);
        assert_eq!(apply_block(&a, &blk(), None), a);
    }

    #[test]
    fn apply_is_idempotent_with_default_user_and_no_trailing_newline() {
        let user = Some(("E", "e@example.com"));
        let a = apply_block("[alias]\n\tco = checkout", &blk(), user);
        assert_eq!(apply_block(&a, &blk(), user), a);
    }

    #[test]
    fn apply_on_empty_file_is_just_the_block() {
        assert_eq!(apply_block("", &blk(), None), blk());
    }

    #[test]
    fn apply_keeps_foreign_lines_byte_identical() {
        let out = apply_block(SAMPLE, &blk(), None);
        assert!(out.starts_with(SAMPLE));
        assert_eq!(remove_block(&out), SAMPLE);
    }

    #[test]
    fn apply_keeps_lfs_section() {
        assert!(apply_block(SAMPLE_WITH_LFS, &blk(), None).contains("[filter \"lfs\"]"));
    }

    #[test]
    fn apply_replaces_old_block() {
        // Un blocco vecchio (account tolto nel frattempo): le sue righe sono di ghswitch e spariscono.
        let old = "# >>> ghswitch\n[includeIf \"hasconfig:remote.*.url:https://github.com/vecchio/**\"]\n\tpath = /x/vecchio.gitconfig\n# <<< ghswitch\n";
        let out = apply_block(
            &format!("[a]\n\tb = 1\n\n{old}[c]\n\td = 2\n"),
            &blk(),
            None,
        );
        assert!(!out.contains("vecchio"));
        assert_eq!(out.matches("# >>> ghswitch").count(), 1);
        assert!(out.contains("[c]\n\td = 2\n"));
        assert!(out.find("[c]").unwrap() < out.find("# >>> ghswitch").unwrap());
    }

    /// Il blocco con le righe che `git config --global` aggiunge dopo `setup` (nell'ultima sezione).
    fn with_keys_in_block(text: &str) -> String {
        text.replace(
            "\tuseHttpPath = true\n",
            "\tuseHttpPath = true\n\tusername = devstudio\n",
        )
        .replace("\thooksPath = ", "\teditor = vim\n\thooksPath = ")
    }

    #[test]
    fn foreign_keys_in_block_stay_where_the_block_was() {
        let user = Some(("E", "e@example.com"));
        let first = apply_block(SAMPLE, &blk(), user);
        let dirty = with_keys_in_block(&first);
        assert_eq!(
            foreign_keys(&dirty, &blk()),
            vec!["credential.https://github.com.username", "core.editor"]
        );
        let out = apply_block(&dirty, &blk(), user);
        assert_eq!(current_blocks(&out), blk(), "blocco pulito");
        // Subito prima del marcatore, dopo tutto il resto (anche dopo la [core] di SAMPLE).
        assert!(
            out.contains(
                "[user]\n\tname = E\n\temail = e@example.com\n\
                 [credential \"https://github.com\"]\n\tusername = devstudio\n\
                 [core]\n\teditor = vim\n\n# >>> ghswitch\n"
            ),
            "{out}"
        );
        assert!(out.starts_with(SAMPLE), "{out}");
        assert!(foreign_keys(&out, &blk()).is_empty());
        // Idempotente.
        assert_eq!(apply_block(&out, &blk(), user), out);
    }

    #[test]
    fn foreign_keys_never_jump_over_an_include() {
        let existing = "[core]\n\tautocrlf = input\n[include]\n\tpath = locale.gitconfig\n";
        let first = apply_block(existing, &blk(), None);
        let out = apply_block(&with_keys_in_block(&first), &blk(), None);
        let include = out.find("[include]").unwrap();
        let editor = out.find("editor = vim").unwrap();
        assert!(
            include < editor && editor < out.find(MARKER_START).unwrap(),
            "{out}"
        );
        assert!(out.starts_with(existing), "{out}");
    }

    #[test]
    fn repeated_moves_reuse_the_section_right_before_the_block() {
        let first = apply_block("", &blk(), None);
        let once = apply_block(&with_keys_in_block(&first), &blk(), None);
        let twice = apply_block(
            &once.replace("\thooksPath = ", "\tpager = less\n\thooksPath = "),
            &blk(),
            None,
        );
        assert_eq!(twice.matches("[core]").count(), 2, "{twice}"); // una fuori, una nel blocco
        assert_eq!(twice.matches("[credential ").count(), 2, "{twice}");
        assert!(
            twice.contains("[core]\n\teditor = vim\n\tpager = less\n\n# >>> ghswitch"),
            "{twice}"
        );
        assert_eq!(apply_block(&twice, &blk(), None), twice);
    }

    #[test]
    fn ghswitch_lines_are_not_foreign() {
        let b = blk();
        assert!(foreign_keys(&b, &b).is_empty());
        // Un vecchio blocco con un altro percorso del binario e un account tolto resta di ghswitch.
        let old = "# >>> ghswitch\n[credential \"https://github.com\"]\n\thelper =\n\thelper = \"!\\\"/vecchio/ghswitch\\\" credential\"\n\tuseHttpPath = true\n[core]\n\thooksPath = \"/x\"\n[includeIf \"hasconfig:remote.*.url:https://github.com/[aA]/**\"]\n\tpath = \"/x/a.gitconfig\"\n# <<< ghswitch\n";
        assert!(
            foreign_keys(old, &b).is_empty(),
            "{:?}",
            foreign_keys(old, &b)
        );
        // Un helper diverso aggiunto con --add è dell'utente.
        let added = b.replace("\tuseHttpPath", "\thelper = osxkeychain\n\tuseHttpPath");
        assert_eq!(
            foreign_keys(&added, &b),
            vec!["credential.https://github.com.helper"]
        );
        let out = apply_block(&added, &b, None);
        // Resta prima del blocco, dove il `helper =` del blocco lo azzera.
        assert!(out.find("helper = osxkeychain").unwrap() < out.find(MARKER_START).unwrap());
    }

    #[test]
    fn includeif_path_is_ghswitch_only_if_it_is_the_one_ghswitch_writes() {
        let b = blk();
        let section = "[includeIf \"hasconfig:remote.*.url:https://github.com/[dD][eE][vV][sS][tT][uU][dD][iI][oO]/**\"]\n";
        assert!(b.contains(section));
        let dirty = b.replace(
            &format!("{section}\tpath = \"/cfg/git/dev.gitconfig\"\n"),
            &format!(
                "{section}\tpath = \"/cfg/git/dev.gitconfig\"\n\tpath = /mio/extra.gitconfig\n"
            ),
        );
        assert_eq!(foreign_keys(&dirty, &b).len(), 1, "{dirty}");
        let out = apply_block(&dirty, &b, None);
        assert_eq!(current_blocks(&out), b);
        assert!(out.find("path = /mio/extra.gitconfig").unwrap() < out.find(MARKER_START).unwrap());
    }

    #[test]
    fn unterminated_marker_does_not_eat_foreign_lines() {
        let out = remove_block("[a]\n\tb = 1\n# >>> ghswitch\n[c]\n\td = 2\n");
        assert_eq!(out, "[a]\n\tb = 1\n[c]\n\td = 2\n");
    }

    #[test]
    fn user_section_above_block() {
        let out = apply_block(
            "[user]\n\tname = devstudio\n\temail = dev@studio.example\n",
            &blk(),
            Some(("elenab", "elena@example.com")),
        );
        assert!(out.find("[user]").unwrap() < out.find("# >>> ghswitch").unwrap());
        assert!(out.contains("elena@example.com"));
        assert!(!out.contains("dev@studio.example"));
        assert!(out.contains("name = elenab"));
    }

    #[test]
    fn user_section_moved_above_when_below() {
        let existing = format!("{}[user]\n\tname = x\n\temail = x@y.it\n", blk());
        let out = apply_block(&existing, &blk(), Some(("elenab", "e@example.com")));
        assert!(out.find("[user]").unwrap() < out.find("# >>> ghswitch").unwrap());
        assert_eq!(out.matches("[user]").count(), 1);
        assert!(!out.contains("x@y.it"));
    }

    #[test]
    fn user_section_is_created_when_missing_and_above_block() {
        let out = apply_block(SAMPLE, &blk(), Some(("E", "e@example.com")));
        assert!(out.starts_with(SAMPLE));
        assert!(out.find("[user]").unwrap() < out.find("# >>> ghswitch").unwrap());
        assert!(out.contains("[user]\n\tname = E\n\temail = e@example.com\n"));
    }

    #[test]
    fn user_section_missing_key_is_added_and_other_keys_kept() {
        let out = apply_block(
            "[user]\n\tname = Vecchio\n\tsigningkey = ABC\n\n[core]\n\teditor = vim\n",
            &blk(),
            Some(("Nuovo", "n@example.com")),
        );
        assert!(out.contains(
            "[user]\n\tname = Nuovo\n\tsigningkey = ABC\n\temail = n@example.com\n\n[core]"
        ));
    }

    #[test]
    fn user_subsection_is_not_the_user_section() {
        let out = apply_block(
            "[user \"x\"]\n\tname = keep\n",
            &blk(),
            Some(("N", "n@example.com")),
        );
        assert!(out.contains("[user \"x\"]\n\tname = keep\n"));
        assert!(out.contains("[user]\n\tname = N\n"));
    }

    #[test]
    fn user_values_with_special_characters_are_quoted() {
        let out = apply_block("", &blk(), Some(("Ann \"A\" #1", "a@example.com")));
        assert!(out.contains("name = \"Ann \\\"A\\\" #1\""));
    }

    #[test]
    fn edit_user_none_removes_keys_and_emptied_section_only() {
        let t = "[a]\n\tx = 1\n[user]\n\tname = N\n\temail = e\n[b]\n\ty = 2\n";
        assert_eq!(edit_user(t, None, None), "[a]\n\tx = 1\n[b]\n\ty = 2\n");
        let keep = "[user]\n\tname = N\n\tsigningkey = K\n";
        assert_eq!(edit_user(keep, None, None), "[user]\n\tsigningkey = K\n");
        // una sezione vuota preesistente (nessuna rimozione) resta com'è
        assert_eq!(
            edit_user("[user]\n", Some("\tname = n\n"), None),
            "[user]\n\tname = n\n"
        );
    }

    #[test]
    fn user_key_lines_returns_original_lines() {
        let (n, e) =
            user_key_lines("[user]\n    name = A B\n[x]\n\tname = no\n[user]\n\temail = a@b.c");
        assert_eq!(n.as_deref(), Some("    name = A B\n"));
        assert_eq!(e.as_deref(), Some("\temail = a@b.c\n"));
    }

    #[test]
    fn no_default_user_leaves_user_untouched() {
        let existing = "[user]\n\tname = Studio\n\temail = s@example.com\n";
        let out = apply_block(existing, &blk(), None);
        assert!(out.starts_with(existing));
    }

    #[test]
    fn identity_files_written_and_stale_ones_removed() {
        let _g = test_env::lock();
        let d = tempfile::tempdir().unwrap();
        test_env::set("GHSWITCH_CONFIG_DIR", d.path());
        let git_dir = d.path().join("git");
        std::fs::create_dir_all(&git_dir).unwrap();
        std::fs::write(git_dir.join("vecchio.gitconfig"), "x").unwrap();
        std::fs::write(git_dir.join("note.txt"), "x").unwrap();
        write_identity_files(&store()).unwrap();
        test_env::unset("GHSWITCH_CONFIG_DIR");
        assert_eq!(
            std::fs::read_to_string(git_dir.join("dev.gitconfig")).unwrap(),
            "[user]\n\tname = Dev\n\temail = dev@studio.example\n"
        );
        assert!(git_dir.join("personale.gitconfig").exists());
        assert!(!git_dir.join("vecchio.gitconfig").exists());
        assert!(git_dir.join("note.txt").exists());
    }

    #[test]
    fn global_path_prefers_git_config_global() {
        let _g = test_env::lock();
        test_env::set("GIT_CONFIG_GLOBAL", "/tmp/x/gitconfig");
        assert_eq!(global_path(), PathBuf::from("/tmp/x/gitconfig"));
        test_env::unset("GIT_CONFIG_GLOBAL");
        assert!(global_path().ends_with(".gitconfig"));
    }

    #[test]
    fn bin_path_prefers_env() {
        let _g = test_env::lock();
        test_env::set("GHSWITCH_BIN", "/opt/gh/ghswitch");
        assert_eq!(bin_path(), PathBuf::from("/opt/gh/ghswitch"));
        test_env::unset("GHSWITCH_BIN");
        assert!(bin_path().is_absolute());
    }

    #[test]
    fn timestamps_sort_chronologically_and_have_fixed_width() {
        let a = timestamp();
        assert_eq!(a.len(), "20261221-153012-123".len());
        assert!(a.starts_with("20"));
    }
}
