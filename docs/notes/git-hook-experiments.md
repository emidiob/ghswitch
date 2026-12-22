# Esperimenti sugli hook di git (git 2.48.1)

Fatti il 2026-12-21 su macOS, git 2.48.1, con `HOME` temporanea, `GIT_CONFIG_NOSYSTEM=1`,
`GIT_CONFIG_GLOBAL=<tmp>/home/.gitconfig` (vuoto). Gli script sono qui sotto così come sono stati lanciati
(`sh run.sh` in una cartella temporanea).

## Domande e risposte in breve

| Domanda | Esito | Conseguenza |
|---|---|---|
| (a) Se il `pre-commit` cambia `user.email` nella config locale, il commit in corso usa la nuova email? | **No.** Autore e committente sono già fissati prima dell'hook. | L'hook di ghswitch corregge la config locale e **ferma** il commit: `Identità corretta in <account> (<email>): rilancia il commit.` (Task 10) |
| (b) Se il `pre-commit` fa `git rm --cached <file>`, il file manca dal commit? | **Sì**, con `git commit`, `git commit -a` e `git commit -i <path>`. Con `git commit <path>` (solo i percorsi indicati) il file manca dal commit ma **resta nell'indice vero** (vedi sotto). | Task 13 può togliere i file e far continuare il commit; per `git commit <path>` deve togliere il file anche dall'indice vero. |
| Le variabili `GIT_AUTHOR_*` nel `pre-commit` | git **le imposta sempre** (nome, email, data) con l'autore già deciso, anche senza `--author`. | "Impostate dall'utente" non si riconosce dalla loro presenza: si confronta con l'identità che git ricava dalla sola config (vedi sotto). |

## (a) e (b): commit normale

```sh
set -u
export HOME="$PWD/home" GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL="$PWD/home/.gitconfig"
unset GIT_AUTHOR_NAME GIT_AUTHOR_EMAIL GIT_COMMITTER_NAME GIT_COMMITTER_EMAIL
: > "$GIT_CONFIG_GLOBAL"
git --version
rm -rf r && git init -q -b main r && cd r
git config user.name Old && git config user.email old@example.com
cat > .git/hooks/pre-commit <<'H'
#!/bin/sh
git config user.email new@example.com
git config user.name New
git rm --cached -q secret.txt
H
chmod +x .git/hooks/pre-commit
echo a > keep.txt; echo s > secret.txt; git add keep.txt secret.txt
git commit -q -m one; echo "exit=$?"
echo "--- author/committer of commit:"; git log -1 --format='author=%an <%ae>  committer=%cn <%ce>'
echo "--- files in commit:"; git ls-tree -r --name-only HEAD
echo "--- index after commit:"; git ls-files
echo "--- status:"; git status --short
```

Esito:

```
git version 2.48.1
exit=0
--- author/committer of commit:
author=Old <old@example.com>  committer=Old <old@example.com>
--- files in commit:
keep.txt
--- index after commit:
keep.txt
--- status:
?? secret.txt
```

- (a) Il commit ha `old@example.com` come autore **e** come committente: la modifica della config fatta
  dall'hook non conta per il commit in corso (conta dal commit successivo).
- (b) `secret.txt` non è nel commit, non è nell'indice e resta sul disco come file non tracciato.

## (b) con `-a`, con i percorsi e con `-i`

Repo con un primo commit che contiene `keep.txt` e `secret.txt`; poi entrambi modificati e un `pre-commit`
che fa `git rm --cached -q secret.txt` (e stampa `GIT_INDEX_FILE` e `git var GIT_AUTHOR_IDENT`).

```sh
for mode in "-a" "--only-paths" "--include"; do
rm -rf r && git init -q -b main r && cd r
git config user.name Old && git config user.email old@example.com
echo a > keep.txt; echo s > secret.txt; git add . ; git commit -q -m base
cat > .git/hooks/pre-commit <<'H'
#!/bin/sh
echo "hook: GIT_INDEX_FILE=${GIT_INDEX_FILE:-unset}" >&2
echo "hook: ident=$(git var GIT_AUTHOR_IDENT)" >&2
git rm --cached -q secret.txt
H
chmod +x .git/hooks/pre-commit
echo a2 > keep.txt; echo s2 > secret.txt
case $mode in
 -a) git commit -q -a -m two ;;
 --only-paths) git commit -q -m two keep.txt secret.txt ;;
 --include) git add keep.txt; git commit -q -m two -i secret.txt ;;
esac
echo "mode=$mode exit=$?"
echo " files in HEAD:" $(git ls-tree -r --name-only HEAD); echo " HEAD~1..HEAD diff:" $(git diff --name-status HEAD~1 HEAD | tr '\t\n' ' ')
echo " index:" $(git ls-files); echo " status:" $(git status --short | tr '\n' ' ')
cd ..
done
```

Esito:

```
hook: GIT_INDEX_FILE=<tmp>/r/.git/index.lock
hook: ident=Old <old@example.com> 1797879483 +0100
mode=-a exit=0
 files in HEAD: keep.txt
 HEAD~1..HEAD diff: M keep.txt D secret.txt
 index: keep.txt
 status: ?? secret.txt
hook: GIT_INDEX_FILE=<tmp>/r/.git/next-index-1570.lock
hook: ident=Old <old@example.com> 1797879484 +0100
mode=--only-paths exit=0
 files in HEAD: keep.txt
 HEAD~1..HEAD diff: M keep.txt D secret.txt
 index: keep.txt secret.txt
 status: A secret.txt
hook: GIT_INDEX_FILE=<tmp>/r/.git/index.lock
hook: ident=Old <old@example.com> 1797879484 +0100
mode=--include exit=0
 files in HEAD: keep.txt
 HEAD~1..HEAD diff: M keep.txt D secret.txt
 index: keep.txt
 status: ?? secret.txt
```

- L'hook lavora sull'indice indicato da `GIT_INDEX_FILE` (git lo imposta): `git rm --cached` dentro l'hook
  tocca l'indice che git usa per il commit, e git lo rilegge dopo l'hook.
- Con `git commit <percorsi>` git usa un indice temporaneo (`next-index-*.lock`): il file manca dal
  commit, ma nell'indice vero resta (`A secret.txt` dopo il commit). Task 13, in questo caso, deve togliere
  il file anche dall'indice vero (`.git/index`), altrimenti rientra al commit successivo (il `.gitignore`
  non basta per un file già nell'indice).
- In tutti e tre i casi il file era già tracciato, quindi il commit registra la sua cancellazione
  (`D secret.txt`). È il comportamento voluto di "togli da git ma tieni sul disco".

## Variabili `GIT_AUTHOR_*` dentro il `pre-commit`

```sh
rm -rf r && git init -q -b main r && cd r
git config user.name Old && git config user.email old@example.com
printf '#!/bin/sh\necho "hook: name=${GIT_AUTHOR_NAME-unset} email=${GIT_AUTHOR_EMAIL-unset} date=${GIT_AUTHOR_DATE-unset}" >&2\necho "derived: $(env -u GIT_AUTHOR_NAME -u GIT_AUTHOR_EMAIL -u GIT_AUTHOR_DATE git var GIT_AUTHOR_IDENT)" >&2\n' > .git/hooks/pre-commit; chmod +x .git/hooks/pre-commit
echo "plain:"; git commit -q --allow-empty -m one
echo "-c user.email:"; git -c user.email=cli@example.com commit -q --allow-empty -m two
GIT_AUTHOR_EMAIL=env@example.com git commit -q --allow-empty -m e
git commit -q --allow-empty -m f --author="A <author@example.com>"
```

Esito (riassunto delle righe stampate dall'hook):

```
plain:          name=Old email=old@example.com date=@1797879518 +0100 ; derived: Old <old@example.com>
-c user.email:  name=Old email=cli@example.com ... ; derived: Old <cli@example.com>
GIT_AUTHOR_EMAIL=env@example.com:  ident = Old <env@example.com>
--author="A <author@example.com>": ident = A <author@example.com>, GIT_AUTHOR_EMAIL=author@example.com
```

E con `git commit --amend` l'hook riceve l'autore del commit originale (`GIT_AUTHOR_EMAIL=old@example.com`
anche dopo aver cambiato `user.email` in `new@example.com`).

Conseguenza per l'hook di ghswitch: l'identità "ricavata dalla config" si ottiene lanciando
`git var GIT_AUTHOR_IDENT` **senza** `GIT_AUTHOR_NAME`, `GIT_AUTHOR_EMAIL`, `GIT_AUTHOR_DATE`,
`GIT_CONFIG_PARAMETERS` e `GIT_CONFIG_COUNT`. Se l'autore che git ha passato all'hook è diverso da quella,
l'autore è stato scelto a mano (`--author`, variabili `GIT_AUTHOR_*`, `git -c user.email=…`, `--amend`):
ghswitch lo rispetta e avvisa soltanto. Altrimenti l'autore viene dalla config e ghswitch lo controlla.

## Altri fatti verificati

- Con `core.hooksPath` impostato, git non esegue gli hook di `.git/hooks` (prova:
  `git -c core.hooksPath=<dir> commit` esegue solo `<dir>/pre-commit`).
- In un worktree collegato, `git rev-parse --git-common-dir` dentro l'hook restituisce il percorso
  assoluto della `.git` del repo principale; nel repo principale restituisce `.git` (relativo alla
  cartella in cui gira l'hook, cioè la radice del working tree).

## `pre-merge-commit` e hook senza shebang (aggiunto dopo la revisione di Task 10)

```sh
rm -rf r && git init -q -b main r && cd r
git config user.name Old && git config user.email old@example.com
git commit -q --allow-empty -m base; git checkout -q -b side; git commit -q --allow-empty -m s; git checkout -q main; git commit -q --allow-empty -m m
printf '#!/bin/sh\necho "pmc: env=${GIT_AUTHOR_EMAIL-unset} ident=$(git var GIT_AUTHOR_IDENT)" >&2\ngit config user.email new@example.com\n' > .git/hooks/pre-merge-commit; chmod +x .git/hooks/pre-merge-commit
printf '#!/bin/sh\necho "pre-commit ran" >&2\n' > .git/hooks/pre-commit; chmod +x .git/hooks/pre-commit
git merge -q --no-edit side; git log -1 --format='merge author=%ae committer=%ce'
printf 'echo noshebang-ran >&2\n' > .git/hooks/post-commit; chmod +x .git/hooks/post-commit
git commit -q --allow-empty -m y
```

Esito:

```
pmc: env=unset ident=Old <old@example.com> 1797880617 +0100
merge author=old@example.com committer=old@example.com
pre-commit ran          <- dal commit `y`, non dal merge
noshebang-ran
```

- Un merge senza conflitti **non** esegue il `pre-commit`, solo il `pre-merge-commit`: la garanzia
  d'identità va fatta anche lì.
- Nel `pre-merge-commit` git **non** esporta `GIT_AUTHOR_*` (a differenza del `pre-commit`), ma l'autore
  è già fissato come nel `pre-commit`: cambiare `user.email` nell'hook non conta per il merge in corso.
  Quindi stesso comportamento: correggere e fermare.
- Un hook del repo eseguibile ma senza `#!` viene eseguito da git con `sh` (ENOEXEC → sh): ghswitch fa lo
  stesso.

## `git commit <percorsi>`: come togliere il file anche dall'indice vero (aggiunto in Task 13)

Stesso repo del caso `--only-paths` qui sopra; dopo il `git rm --cached` sull'indice temporaneo, l'hook
prova a toccare l'indice vero in due modi.

```sh
# variante "realindex"
GIT_INDEX_FILE=$PWD/.git/index git rm --cached -q secret.txt
# variante "lockfile"
GIT_INDEX_FILE=$PWD/.git/index.lock git rm --cached -q secret.txt
```

Esito (git 2.48.1; durante l'hook in `.git` ci sono sia `index.lock` sia `next-index-*.lock`):

```
realindex: fatal: Unable to create '.../.git/index.lock': File exists.   (rc=128)
           dopo il commit: index: keep.txt secret.txt   status: A secret.txt
lockfile:  rc=0
           dopo il commit: HEAD: keep.txt   index: keep.txt   status: ?? secret.txt
```

- Con `git commit <percorsi>` git tiene bloccato l'indice vero per tutto il commit: la sua versione nuova è
  in `.git/index.lock`, che git rinomina in `.git/index` a commit fatto. Scrivere su `.git/index` fallisce
  (lock già preso) e verrebbe comunque sovrascritto.
- Scrivere su `.git/index.lock` (con `GIT_INDEX_FILE`) funziona: il file tolto manca dal commit **e**
  dall'indice dopo il commit. Task 13 fa così; se `index.lock` non c'è, usa `index`.
