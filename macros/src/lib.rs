//! I testi del programma sono scritti in italiano dove servono; le traduzioni stanno in
//! `lang/<codice>.json` (testo italiano → testo tradotto). Queste macro le leggono durante la
//! compilazione: se in una lingua manca un testo, o un `{valore}` non corrisponde, non si compila.

use proc_macro::{Literal, TokenStream, TokenTree};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

struct Catalog {
    code: String,
    path: PathBuf,
    words: HashMap<String, String>,
}

/// Le lingue diverse dall'italiano, in ordine alfabetico di codice.
fn catalogs() -> &'static [Catalog] {
    static ALL: OnceLock<Vec<Catalog>> = OnceLock::new();
    ALL.get_or_init(|| {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../lang");
        let mut all: Vec<Catalog> = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("cartella {}: {e}", dir.display()))
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .map(|path| {
                let text = std::fs::read_to_string(&path).expect("catalogo non leggibile");
                Catalog {
                    code: path.file_stem().unwrap().to_string_lossy().into_owned(),
                    words: parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display())),
                    path: path.canonicalize().unwrap_or(path),
                }
            })
            .collect();
        all.sort_by(|a, b| a.code.cmp(&b.code));
        all
    })
}

/// Un oggetto JSON con soli testi: qui non serve altro.
fn parse(text: &str) -> Result<HashMap<String, String>, String> {
    let mut chars = text.chars().peekable();
    let mut strings = Vec::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                let mut s = String::new();
                loop {
                    match chars.next().ok_or("virgolette non chiuse")? {
                        '"' => break,
                        '\\' => s.push(match chars.next().ok_or("fine inattesa")? {
                            'n' => '\n',
                            't' => '\t',
                            c @ ('"' | '\\' | '/') => c,
                            c => return Err(format!("\\{c} non previsto")),
                        }),
                        c => s.push(c),
                    }
                }
                strings.push(s);
            }
            '{' | '}' | ':' | ',' => {}
            c if c.is_whitespace() => {}
            c => return Err(format!("carattere inatteso: {c}")),
        }
    }
    let mut words = HashMap::new();
    let mut it = strings.into_iter();
    while let Some(key) = it.next() {
        let value = it.next().ok_or("testo senza traduzione")?;
        if words.insert(key.clone(), value).is_some() {
            return Err(format!("testo ripetuto: {key}"));
        }
    }
    Ok(words)
}

/// Il testo di un letterale come lo vede il programma (`\n`, `\"`, a capo con `\`).
fn unescape(lit: &str) -> Option<String> {
    let body = lit.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::new();
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            '\n' => {
                while chars.next_if(|c| c.is_whitespace()).is_some() {}
            }
            c @ ('"' | '\\' | '\'') => out.push(c),
            _ => return None,
        }
    }
    Some(out)
}

fn error(message: &str) -> TokenStream {
    format!("::std::compile_error!({message:?})")
        .parse()
        .unwrap()
}

/// `match` sulla lingua attuale; `arm` costruisce il ramo per un testo.
fn translate(input: TokenStream, arm: impl Fn(Literal, &TokenStream) -> TokenStream) -> TokenStream {
    let mut rest = input.into_iter();
    let first = match rest.next() {
        // Un letterale passato da un'altra macro arriva dentro un gruppo invisibile.
        Some(TokenTree::Group(g)) => g.stream().into_iter().next(),
        other => other,
    };
    let Some(TokenTree::Literal(source)) = first else {
        return error("serve un testo tra virgolette");
    };
    let Some(key) = unescape(&source.to_string()) else {
        return error("testo non leggibile");
    };
    let args: TokenStream = rest.collect();
    let mut arms = TokenStream::new();
    for (i, catalog) in catalogs().iter().enumerate() {
        let Some(text) = catalog.words.get(&key) else {
            return error(&format!("manca in lang/{}.json: {key}", catalog.code));
        };
        let mut lit = Literal::string(text);
        lit.set_span(source.span()); // così `{nome}` trova le variabili di chi chiama
        arms.extend(format!("{}usize =>", i + 1).parse::<TokenStream>());
        arms.extend(arm(lit, &args));
        arms.extend(",".parse::<TokenStream>());
    }
    arms.extend("_ =>".parse::<TokenStream>());
    arms.extend(arm(source, &args));
    let mut out: TokenStream = "match ::ghswitch::lang::index()".parse().unwrap();
    out.extend([TokenTree::Group(proc_macro::Group::new(
        proc_macro::Delimiter::Brace,
        arms,
    ))]);
    // Tra parentesi graffe: vale come espressione ovunque.
    TokenStream::from(TokenTree::Group(proc_macro::Group::new(
        proc_macro::Delimiter::Brace,
        out,
    )))
}

/// Come `format!`, nella lingua scelta.
#[proc_macro]
pub fn tr(input: TokenStream) -> TokenStream {
    translate(input, |lit, args| {
        let mut inner = TokenStream::from(TokenTree::Literal(lit));
        inner.extend(args.clone());
        let mut out: TokenStream = "::std::format!".parse().unwrap();
        out.extend([TokenTree::Group(proc_macro::Group::new(
            proc_macro::Delimiter::Parenthesis,
            inner,
        ))]);
        out
    })
}

/// Un testo fisso (`&'static str`) nella lingua scelta.
#[proc_macro]
pub fn ts(input: TokenStream) -> TokenStream {
    translate(input, |lit, _| TokenTree::Literal(lit).into())
}

/// `(codice, contenuto del catalogo)` di ogni lingua diversa dall'italiano.
#[proc_macro]
pub fn catalogs_table(_: TokenStream) -> TokenStream {
    let rows: String = catalogs()
        .iter()
        .map(|c| {
            format!(
                "({:?}, include_str!({:?})),",
                c.code,
                c.path.to_string_lossy()
            )
        })
        .collect();
    format!("&[{rows}]").parse().unwrap()
}
