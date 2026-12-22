"use strict";
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const main = document.getElementById("main");

/* I testi (nomi di repo, cartelle, errori) entrano sempre come testo, mai come HTML. */
function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === "class") node.className = v;
    else if (/^(aria|data)-/.test(k) || k === "role" || k === "inert") { if (v !== false) node.setAttribute(k, v === true ? "" : v); }
    else if (k === "key") node.dataset.key = v;
    else node[k] = v;
  }
  node.append(...children.flat().filter((c) => c !== null && c !== undefined && c !== false));
  return node;
}
const btn = (text, onclick, kind = "") => el("button", { type: "button", class: `btn ${kind}`, textContent: text, onclick });
const p = (text, cls = "") => el("p", { class: cls, textContent: text });
/* La finestra si sposta trascinando le zone vuote in alto. */
const DRAG = { "data-tauri-drag-region": true };
if (/Mac/.test(navigator.platform)) document.documentElement.classList.add("mac");

/* Icone nitide, griglia 16: tutto ciò che si preme. */
const ICONS = {
  plus: "M8 3v10M3 8h10",
  refresh: "M13 6.5A5.25 5.25 0 1 0 13.2 9M13.25 3.25V6.5H10",
  search: "M7 11.75a4.75 4.75 0 1 0 0-9.5 4.75 4.75 0 0 0 0 9.5M10.5 10.5 14 14",
  chevron: "M6 4l4 4-4 4",
  down: "M4 6l4 4 4-4",
  warning: "M8 2.5 14.25 13.5H1.75zM8 6.75v3M8 11.6v.1",
  check: "M3 8.5l3.25 3.25L13 5",
  lock: "M5.25 7V5.25a2.75 2.75 0 0 1 5.5 0V7M3.75 7h8.5v6.25h-8.5z",
  branch: "M5 5.25v5.5M5 5.25a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3M5 13.75a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3M11 6.75a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3M11 6.75c0 2.5-6 1.25-6 4",
};
/* Icone a pixel: i luoghi (griglia 12) e il ramo che dice a che punto è un progetto (griglia 16). */
const PLACES = {
  folder: "M1 1h4v1h-4zM1 2h1v1h-1zM5 2h1v1h-1zM1 3h1v1h-1zM6 3h5v1h-5zM1 4h1v1h-1zM10 4h1v1h-1zM1 5h1v1h-1zM10 5h1v1h-1zM1 6h1v1h-1zM10 6h1v1h-1zM1 7h1v1h-1zM10 7h1v1h-1zM1 8h1v1h-1zM10 8h1v1h-1zM1 9h10v1h-10z",
  cloud: "M5 1h3v1h-3zM4 2h1v1h-1zM8 2h1v1h-1zM2 3h2v1h-2zM9 3h1v1h-1zM1 4h1v1h-1zM10 4h1v1h-1zM1 5h1v1h-1zM10 5h1v1h-1zM1 6h1v1h-1zM5 6h2v1h-2zM10 6h1v1h-1zM2 7h2v1h-2zM5 7h2v1h-2zM8 7h2v1h-2zM5 8h2v1h-2zM3 9h6v1h-6zM4 10h4v1h-4zM5 11h2v1h-2z",
  person: "M4 1h4v1h-4zM3 2h6v1h-6zM3 3h6v1h-6zM4 4h4v1h-4zM2 6h8v1h-8zM1 7h10v1h-10zM1 8h10v1h-10zM1 9h10v1h-10z",
  sliders: "M3 1h2v1h-2zM3 2h2v1h-2zM1 3h10v1h-10zM3 4h2v1h-2zM7 6h2v1h-2zM1 7h10v1h-10zM7 8h2v1h-2zM7 9h2v1h-2z",
};
const STAGES = {
  local: "M3 3h2v1h-2zM3 4h2v1h-2zM3 7h2v1h-2zM3 8h2v1h-2zM2 11h4v1h-4zM2 12h1v1h-1zM5 12h1v1h-1zM2 13h1v1h-1zM5 13h1v1h-1zM2 14h4v1h-4z",
  changed: "M2 1h4v1h-4zM2 2h1v1h-1zM5 2h1v1h-1zM11 2h2v1h-2zM2 3h1v1h-1zM5 3h1v1h-1zM11 3h2v1h-2zM2 4h4v1h-4zM3 5h2v1h-2zM3 6h2v1h-2zM11 6h2v1h-2zM3 7h2v1h-2zM11 7h2v1h-2zM3 8h2v1h-2zM7 8h2v1h-2zM3 9h2v1h-2zM7 9h2v1h-2zM3 10h2v1h-2zM2 11h4v1h-4zM2 12h1v1h-1zM5 12h1v1h-1zM2 13h1v1h-1zM5 13h1v1h-1zM2 14h4v1h-4z",
  ahead: "M2 1h4v1h-4zM11 1h2v1h-2zM2 2h1v1h-1zM5 2h1v1h-1zM10 2h4v1h-4zM2 3h1v1h-1zM5 3h1v1h-1zM9 3h6v1h-6zM2 4h4v1h-4zM11 4h2v1h-2zM3 5h2v1h-2zM11 5h2v1h-2zM3 6h2v1h-2zM11 6h2v1h-2zM3 7h2v1h-2zM10 7h3v1h-3zM3 8h9v1h-9zM3 9h8v1h-8zM3 10h2v1h-2zM2 11h4v1h-4zM2 12h1v1h-1zM5 12h1v1h-1zM2 13h1v1h-1zM5 13h1v1h-1zM2 14h4v1h-4z",
  synced: "M2 1h4v1h-4zM10 1h4v1h-4zM2 2h4v1h-4zM10 2h4v1h-4zM2 3h4v1h-4zM10 3h4v1h-4zM2 4h4v1h-4zM10 4h4v1h-4zM3 5h2v1h-2zM11 5h2v1h-2zM3 6h2v1h-2zM11 6h2v1h-2zM3 7h2v1h-2zM10 7h3v1h-3zM3 8h9v1h-9zM3 9h8v1h-8zM3 10h2v1h-2zM2 11h4v1h-4zM2 12h4v1h-4zM2 13h4v1h-4zM2 14h4v1h-4z",
  broken: "M2 1h4v1h-4zM9 1h2v1h-2zM13 1h2v1h-2zM2 2h1v1h-1zM5 2h1v1h-1zM10 2h4v1h-4zM2 3h1v1h-1zM5 3h1v1h-1zM11 3h2v1h-2zM2 4h4v1h-4zM10 4h4v1h-4zM3 5h2v1h-2zM9 5h2v1h-2zM13 5h2v1h-2zM3 6h2v1h-2zM3 7h2v1h-2zM3 8h6v1h-6zM3 9h6v1h-6zM3 10h2v1h-2zM2 11h4v1h-4zM2 12h1v1h-1zM5 12h1v1h-1zM2 13h1v1h-1zM5 13h1v1h-1zM2 14h4v1h-4z",
  logo: "M2 1h4v1h-4zM10 1h4v1h-4zM2 2h1v1h-1zM5 2h1v1h-1zM10 2h1v1h-1zM13 2h1v1h-1zM2 3h1v1h-1zM5 3h1v1h-1zM10 3h1v1h-1zM13 3h1v1h-1zM2 4h4v1h-4zM10 4h4v1h-4zM3 5h2v1h-2zM11 5h2v1h-2zM3 6h2v1h-2zM11 6h2v1h-2zM3 7h2v1h-2zM10 7h3v1h-3zM3 8h9v1h-9zM3 9h8v1h-8zM3 10h2v1h-2zM2 11h4v1h-4zM2 12h1v1h-1zM5 12h1v1h-1zM2 13h1v1h-1zM5 13h1v1h-1zM2 14h4v1h-4z",
};
/** Icone decorative: il significato è sempre anche nel testo accanto o nell'etichetta. */
function svg(d, grid, cls) {
  const ns = "http://www.w3.org/2000/svg";
  const node = document.createElementNS(ns, "svg");
  const path = document.createElementNS(ns, "path");
  node.setAttribute("viewBox", `0 0 ${grid} ${grid}`);
  node.setAttribute("class", cls);
  node.setAttribute("aria-hidden", "true");
  path.setAttribute("d", d);
  node.append(path);
  return node;
}
const icon = (name, cls = "") => svg(ICONS[name], 16, `icon ${cls}`);
const place = (name) => svg(PLACES[name], 12, "pixel");
const branch = (name, cls = "") => svg(STAGES[name], 16, `pixel stage ${cls}`);
/** Una pagina senza niente da mostrare: cosa succede e cosa fare. */
const empty = (picture, title, text, ...buttons) => el("div", { class: "empty" }, picture, el("h2", { textContent: title }), text && p(text), buttons.length > 0 && el("div", { class: "row" }, buttons));
const popup = (select) => el("span", { class: "popup" }, select, icon("down"));
const field = (label, input) => el("label", { class: "field" }, el("span", { textContent: label }), input.tagName === "SELECT" ? popup(input) : input);
const searchField = (input) => el("div", { class: "search" }, icon("search"), input);
const isMain = (name) => state.overview.accounts.some((a) => a.name === name && a.is_default);
const avatar = (name, big = "") => el("span", { class: `avatar ${big} ${isMain(name) ? "main" : ""}`, "aria-hidden": "true", textContent: [...(name || "?")][0] });
const refreshButton = (id, busy, onclick) => el("button", { type: "button", class: `btn square ${busy ? "busy" : ""}`, id, title: t("Aggiorna"), "aria-label": t("Aggiorna"), disabled: busy, onclick }, icon("refresh"));
const pageHead = (title, ...tools) => el("div", { class: "head", ...DRAG }, el("h1", { textContent: title, ...DRAG }), tools);

const state = {
  page: "projects",
  overview: { accounts: [], active: false, repairs: [] },
  projects: null, projectsError: null, scanning: false,
  repos: null, reposLoading: false,
  access: new Map(), // "proprietario/nome" → un account può caricarci? (assente: non ancora chiesto)
  tokens: {}, // account → { ok, warnings } | { error }
  open: new Set(), query: "", onlyTrouble: false, repoQuery: "", repoAccount: "",
  adding: false, busy: new Set(),
};

// ------------------------------------------------------------ messaggi

let toastTimer;
function toast(text) {
  const t = document.getElementById("toast");
  t.textContent = text;
  t.classList.add("on");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => t.classList.remove("on"), 4000);
}

const dialog = document.getElementById("dialog");
/** Finestra di dialogo. `submit` può essere async: se fallisce l'errore resta nella finestra. */
let lastDialog = Promise.resolve();
function ask(options) {
  lastDialog = lastDialog.then(() => openDialog(options)); // una alla volta
  return lastDialog;
}
function openDialog({ title, body = [], action, danger = false, notice = false, submit }) {
  return new Promise((resolve) => {
    const error = p("", "bad text");
    const ok = el("button", { class: `btn primary ${danger ? "danger" : ""}`, textContent: action });
    const cancel = btn(t("Annulla"), () => dialog.close());
    const form = el("form", {
      onsubmit: async (e) => {
        e.preventDefault();
        if (ok.disabled) return;
        ok.disabled = cancel.disabled = true; // da qui non si può più tornare indietro
        error.textContent = "";
        try {
          const result = submit ? await submit() : true;
          dialog.onclose = null;
          dialog.close();
          resolve(result);
        } catch (err) {
          error.textContent = String(err);
          ok.disabled = cancel.disabled = false;
        }
      },
    }, el("h2", { textContent: title }), ...body, error, el("footer", {}, notice ? null : cancel, ok));
    dialog.oncancel = (e) => { if (cancel.disabled) e.preventDefault(); };
    dialog.onclose = () => resolve(null);
    dialog.replaceChildren(form);
    dialog.showModal();
  });
}
const showError = (err) => ask({ title: t("Non è andata a buon fine"), body: [p(String(err), "text")], action: "OK", notice: true });

/** Esegue un'azione una volta sola per chiave, mostrando l'errore se fallisce. */
async function run(key, work) {
  if (state.busy.has(key)) return undefined;
  state.busy.add(key);
  render();
  try {
    return await work();
  } catch (err) {
    showError(err);
    return undefined;
  } finally {
    state.busy.delete(key);
    render();
  }
}

// ------------------------------------------------------------ dati

async function loadOverview() {
  try { state.overview = await invoke("overview"); } catch (err) { showError(err); }
}

/* Una ricerca iniziata prima di un cambiamento porta dati vecchi: si rifà e quelli si buttano. */
let scanStale = false;
const projectsTouched = () => { if (state.scanning) scanStale = true; };
async function scan() {
  if (state.scanning) { scanStale = true; return; }
  state.scanning = true;
  render();
  do {
    scanStale = false;
    try {
      const list = await invoke("projects");
      if (!scanStale) { state.projects = list; state.projectsError = null; }
    } catch (err) {
      if (!scanStale) state.projectsError = String(err);
    }
  } while (scanStale);
  state.scanning = false;
  render();
  checkAccess();
}

/** Per i progetti di proprietari sconosciuti: sono di altri, o manca solo l'account? Lo sa GitHub. */
async function checkAccess() {
  const todo = [...new Set((state.projects || []).filter((x) => x.foreign).map((x) => x.repo.toLowerCase()))].filter((r) => !state.access.has(r));
  if (!todo.length) return;
  await Promise.all(todo.map(async (repo) => {
    try { state.access.set(repo, await invoke("can_push", { repo })); } catch { /* si richiede alla prossima lettura */ }
  }));
  render();
}
/** Il progetto è collegato al repo di qualcun altro, dove non si può caricare. */
const isOthers = (x) => x.foreign && state.access.get(x.repo.toLowerCase()) === false;

let reposStale = false;
async function loadRepos() {
  if (state.reposLoading) { reposStale = true; return; }
  state.reposLoading = true;
  render();
  do {
    reposStale = false;
    let list;
    try { list = await invoke("github_repos"); } catch (err) { list = { repos: [], errors: [["", String(err)]] }; }
    if (!reposStale) state.repos = list;
  } while (reposStale);
  state.reposLoading = false;
  render();
}

/** Controlla solo i token non ancora controllati: ogni lettura può far chiedere la password al Mac. */
const checking = new Set();
async function checkTokens() {
  const todo = state.overview.accounts.filter(({ name }) => !state.tokens[name] && !checking.has(name));
  await Promise.all(todo.map(async ({ name }) => {
    checking.add(name);
    try { state.tokens[name] = { warnings: await invoke("token_status", { name }) }; }
    catch (err) { state.tokens[name] = { error: String(err) }; }
    checking.delete(name);
    if (state.page === "accounts") render();
  }));
}

/** Rilegge un solo progetto dopo una correzione. */
async function reread(path) {
  projectsTouched();
  const fresh = await invoke("project", { path });
  state.projects = (state.projects || []).map((x) => (x.path === path ? fresh : x));
}

/** Gli account sono cambiati: cambiano anche i progetti. */
async function accountsChanged() {
  await loadOverview();
  state.access.clear();
  state.repos = null;
  if (state.reposLoading || state.page === "github") loadRepos();
  render();
  if (state.overview.accounts.length) scan(); else state.projects = null;
}

// ------------------------------------------------------------ progetti

let day; // «ieri», «2 settimane fa»: dipende dalla lingua
function ago(seconds) {
  if (!seconds) return "";
  const days = Math.round((new Date().setHours(0, 0, 0, 0) - new Date(seconds * 1000).setHours(0, 0, 0, 0)) / 864e5);
  if (days < 7) return day.format(-days, "day");
  if (days < 31) return day.format(-Math.round(days / 7), "week");
  if (days < 365) return day.format(-Math.round(days / 30.4), "month");
  return day.format(-Math.round(days / 365), "year");
}

/* Finché ghswitch è spento le email sbagliate sono normali: lo dice già l'avviso «non è attivo». */
const findingsOf = (x) => (isOthers(x) ? [] : x.findings.filter((f) => state.overview.active || f.code !== "identity"));
const inTrouble = (x) => findingsOf(x).some((f) => f.severity === "problem");
const ownerOf = (x) => (x.repo ? x.repo.split("/")[0] : null);

/* Con un menu aperto non si ridisegna: sparirebbe da sotto il cursore. */
let choosing = false, renderLater = false;
function chosen() {
  choosing = false;
  if (renderLater) setTimeout(render);
}

function accountSelect(value, label, onchange, extra = []) {
  const select = el("select", { "aria-label": label, onchange: () => { choosing = false; onchange(select.value); },
    onmousedown: () => { choosing = true; }, onblur: chosen, onkeydown: chosen },
    extra.map(([v, t]) => el("option", { value: v, textContent: t })),
    state.overview.accounts.map((a) => el("option", { value: a.name, textContent: a.name })));
  select.value = value;
  return select;
}

const projectAction = (x, work, done) => run(x.path, async () => {
  const result = await work();
  if (result === false) { toast(t("Annullato, non è cambiato niente")); return; }
  await reread(x.path);
  toast(done);
});

function useAccount(x, name) {
  projectAction(x, () => invoke("set_project_account", { path: x.path, account: name || null }),
    name ? t("{project} ora usa {name}", { project: x.name, name }) : t("{project} torna alla scelta automatica", { project: x.name }));
}

async function assignOwner(owner) {
  const select = accountSelect(state.overview.accounts[0].name, t("Account"), () => {});
  const done = await ask({
    title: t("A quale account vanno i progetti di {owner}?", { owner }),
    body: [p(t("Varrà per tutti i progetti di {owner}, anche quelli futuri.", { owner }), "soft"), field(t("Account"), select)],
    action: t("Assegna"),
    submit: () => invoke("assign_owner", { account: select.value, owner }).then(() => true).finally(accountsChanged),
  });
  if (done) { toast(t("I progetti di {owner} ora usano {account}", { owner, account: select.value })); }
}

async function changeOwner(x) {
  const owners = state.overview.accounts.flatMap((a) => a.owners.map((o) => [o, a.name]));
  if (!owners.length) { showError(t("Nessun account ha dei proprietari GitHub. Aggiungi un account e scegli i suoi proprietari.")); return; }
  const select = el("select", {}, owners.map(([o, a]) => el("option", { value: o, textContent: t("{owner} (account {account})", { owner: o, account: a }) })));
  const current = owners.find(([o]) => o.toLowerCase() === (ownerOf(x) || "").toLowerCase());
  if (current) select.value = current[0];
  const repo = el("input", { type: "text", value: x.repo.split("/")[1], spellcheck: false, required: true });
  const done = await ask({
    title: t("Dove va pubblicato {project}?", { project: x.name }),
    body: [
      p(t("Adesso: {repo}", { repo: x.repo }), "soft text"),
      field(t("Proprietario"), select), field(t("Nome su GitHub"), repo),
      p(t("Se su GitHub non esiste ancora ti chiedo se crearlo, privato. I file e i commit non cambiano."), "soft"),
    ],
    action: t("Cambia proprietario"),
    submit: async () => [await invoke("change_owner", { path: x.path, target: `${select.value}/${repo.value.trim()}` })],
  });
  if (!done) return;
  await reread(x.path);
  render();
  toast(done[0] ? t("{project} ora è di {account}", { project: x.name, account: select.value }) : t("Annullato, non è cambiato niente"));
}

const canRename = (r) => state.overview.accounts.some((a) => a.owners.some((o) => o.toLowerCase() === r.full_name.split("/")[0].toLowerCase()));

/** Cambia nome a un repo su GitHub; `x` è il suo progetto su questo computer, se c'è. */
async function renameRepo(repo, x) {
  const [owner, old] = repo.split("/");
  const name = el("input", { type: "text", value: old, autocomplete: "off", spellcheck: false, required: true, pattern: "[A-Za-z0-9._\\-]+", title: t("Solo lettere, numeri, trattini e punti, senza spazi") });
  const folder = el("input", { type: "checkbox" });
  const address = p("", "soft text");
  const show = () => { address.textContent = t("Indirizzo: github.com/{owner}/{name}", { owner, name: name.value.trim() || "…" }); };
  name.oninput = show;
  show();
  const done = await ask({
    title: t("Cambia nome a {repo}", { repo: old }),
    body: [
      field(t("Nome nuovo"), name), address,
      p(t("I vecchi link portano da soli al nome nuovo, finché non crei un altro repo con il nome di prima."), "soft"),
      x && el("label", { class: "check" }, folder, el("span", { textContent: t("Cambia nome anche alla cartella «{folder}» su questo computer. Prima chiudi i programmi che la usano.", { folder: x.name }) })),
    ].filter(Boolean),
    action: t("Cambia nome"),
    submit: async () => ({ full: await invoke("rename_repo", { repo, name: name.value.trim() }) }),
  });
  if (!done) return;
  const short = done.full.split("/")[1];
  if (x && folder.checked) {
    try { await invoke("rename_folder", { path: x.path, name: short }); }
    catch (err) { showError(t("Il repo ha il nome nuovo, ma la cartella no. {error}", { error: err })); }
  }
  toast(t("{old} ora si chiama {name}", { old, name: short }));
  projectsTouched();
  if (state.repos) loadRepos();
  scan();
}

/** I campi per un repo nuovo: di chi è, come si chiama, chi lo vede. */
function repoFields(account, name) {
  const owners = state.overview.accounts.flatMap((a) => a.owners.map((o) => ({ owner: o, account: a.name, own: o.toLowerCase() === a.login.toLowerCase() })));
  if (!owners.length) { showError(t("Nessun account ha dei proprietari GitHub. Aggiungi un account e scegli i suoi proprietari.")); return null; }
  const owner = el("select", {}, owners.map((o) => el("option", { value: o.owner, textContent: o.owner === o.account ? o.owner : t("{owner} (account {account})", { owner: o.owner, account: o.account }) })));
  const mine = owners.filter((o) => o.account === account);
  owner.value = (mine.find((o) => o.own) || mine[0] || owners[0]).owner;
  const repo = el("input", { type: "text", value: name, placeholder: t("es. sito-cliente"), autocomplete: "off", spellcheck: false, required: true, pattern: "[A-Za-z0-9._\\-]+", title: t("Solo lettere, numeri, trattini e punti, senza spazi") });
  const who = el("select", {}, el("option", { value: "private", textContent: t("Privato: solo tu e chi inviti") }), el("option", { value: "public", textContent: t("Pubblico: lo vedono tutti") }));
  const address = p("", "soft text");
  const show = () => { address.textContent = t("Indirizzo: github.com/{owner}/{name}", { owner: owner.value, name: repo.value.trim() || "…" }); };
  owner.onchange = repo.oninput = show;
  show();
  return {
    rows: [field(t("Di chi è"), owner), field(t("Nome del repo"), repo), address, field(t("Chi lo vede"), who)],
    get: () => ({ owner: owner.value, name: repo.value.trim(), private: who.value === "private" }),
  };
}

/** Un progetto che non è ancora su GitHub: crea il repo, lo collega e carica i commit. */
async function publish(x) {
  const fields = repoFields(x.account, x.name.replace(/[^\w.-]+/g, "-"));
  if (!fields) return;
  const w = x.work;
  const canPush = state.overview.active && w?.branch && w.ahead > 0;
  const upload = el("input", { type: "checkbox", checked: true });
  const files = w?.changes.filter((c) => c.kind !== "nested").length || 0;
  const done = await ask({
    title: t("Metti {project} su GitHub", { project: x.name }),
    body: [
      ...fields.rows,
      canPush && el("label", { class: "check" }, upload, el("span", { textContent: w.ahead === 1 ? t("Carica subito il commit già fatto") : t("Carica subito i {n} commit già fatti", { n: w.ahead }) })),
      files > 0 && p(count(files, t("file modificato non è ancora in un commit. Subito dopo ti faccio scrivere il commit."), t("file modificati non sono ancora in un commit. Subito dopo ti faccio scrivere il commit.")), "soft"),
    ].filter(Boolean),
    action: canPush ? t("Crea e carica") : t("Crea repo"),
    submit: async () => {
      const r = fields.get();
      return { created: await invoke("create_repo", { path: x.path, target: `${r.owner}/${r.name}`, private: r.private }) };
    },
  });
  if (!done) return;
  if (!done.created) { toast(t("Annullato, non è cambiato niente")); return; }
  if (state.repos) loadRepos();
  let sent = false;
  await gitWork(x, async () => {
    if (!canPush || !upload.checked) return;
    try { await send(x); sent = true; }
    catch (err) { throw t("Il progetto è collegato a GitHub, ma i commit non sono stati caricati. Quando vuoi riprova con «Push». {error}", { error: err }); }
  });
  toast(sent ? t("{project} è su GitHub", { project: x.name }) : t("{project} è collegato a GitHub", { project: x.name }));
  if (files && state.overview.active && w.branch) {
    state.open.add(x.path);
    render();
    draftOf(x).box.focus();
  }
}

/** Un progetto collegato al repo di altri: ne crea uno tuo e ci carica tutto. */
async function makeMine(x) {
  const fields = repoFields(x.account, x.repo.split("/")[1]);
  if (!fields) return;
  const full = await ask({
    title: t("Crea un repo tuo per {project}", { project: x.name }),
    body: [
      p(t("Adesso il progetto è collegato a {repo}, che non è di un tuo account. Lo collego a un repo nuovo e ci carico tutto, con le tue modifiche.", { repo: x.repo }), "text"),
      ...fields.rows,
      p(t("Il lavoro degli altri resta firmato da loro. Se il progetto ha una licenza, lascia il suo file dov'è."), "soft"),
    ],
    action: t("Crea e carica"),
    submit: () => { const r = fields.get(); return invoke("make_mine", { path: x.path, owner: r.owner, name: r.name, private: r.private }); },
  });
  if (!full) return;
  if (state.repos) loadRepos();
  let sent = false;
  await gitWork(x, async () => {
    if (!state.overview.active || !x.work?.branch) return;
    try { await send(x); sent = true; }
    catch (err) { throw t("Il progetto ora è collegato a {repo}, ma i commit non sono stati caricati. Quando vuoi riprova con «Push». {error}", { repo: full, error: err }); }
  });
  toast(sent ? t("{project} ora è su {repo}", { project: x.name, repo: full }) : t("{project} è collegato a {repo}", { project: x.name, repo: full }));
}

/** Mette l'email giusta nei commit già fatti che non sono ancora su GitHub. */
async function fixHistory(x, online = false) {
  let found = null;
  await run(x.path, async () => { found = await invoke("old_emails", { path: x.path, online }); });
  if (!found) return;
  const more = !online && (found.published > 0 || found.published_signed > 0);
  const published = more && p([
    found.published > 0 && count(found.published, t("commit con un'altra email è già su GitHub."), t("commit con un'altra email sono già su GitHub.")),
    found.published_signed > 0 && count(found.published_signed, t("commit firmato anche da un'AI è già su GitHub."), t("commit firmati anche da un'AI sono già su GitHub.")),
  ].filter(Boolean).join(" "), "soft");
  if (!found.emails.length && !found.signed) {
    const go = await ask({ title: more ? t("I commit da correggere sono già su GitHub") : t("Niente da correggere"),
      body: [more ? p(`${published.textContent} ${t("Si possono correggere, ma bisogna sostituire la storia online: nel prossimo passo ti spiego cosa comporta e scegli tu.")}`)
        : p(t("Tutti i commit hanno già l'email giusta e nessuna firma di AI."))],
      action: more ? t("Continua") : "OK", notice: !more });
    if (go && more) fixHistory(x, true);
    return;
  }
  const rows = found.emails.map((e) => {
    const box = el("input", { type: "checkbox", checked: e.mine });
    return { box, email: e.email, row: el("label", { class: "check" }, box, el("span", { class: "text", textContent: `${e.name} <${e.email}>, ${e.count === 1 ? t("1 commit") : t("{n} commit", { n: e.count })}` })) };
  });
  const sign = el("input", { type: "checkbox", checked: found.signed > 0 });
  const done = await ask({
    title: online ? t("Sostituisci i commit di {project} su GitHub", { project: x.name }) : t("Correggi i commit di {project}", { project: x.name }),
    body: [
      p(online ? t("Le correzioni valgono qui e su GitHub. File e date non cambiano.") : t("File e date non cambiano."), "text"),
      online && p(t("Chi ha già una copia del progetto dovrà riscaricarla, anche tu sugli altri computer. Se ci lavori con altre persone, avvisale prima."), "warn"),
      rows.length > 0 && el("fieldset", {}, el("legend", { class: "text", textContent: t("Quali email sostituisco con {email}?", { email: found.expected }) }), rows.map((r) => r.row)),
      rows.length > 0 && p(t("Lascia fuori quelle di altre persone."), "soft"),
      found.signed > 0 && el("label", { class: "check" }, sign, el("span", { textContent: `${t("Togli le firme di Claude, Codex e altre AI")} (${found.signed === 1 ? t("1 commit") : t("{n} commit", { n: found.signed })})` })),
      published,
      more && btn(t("Correggi anche quelli su GitHub…"), () => { dialog.close(); fixHistory(x, true); }),
    ].filter(Boolean),
    action: online ? t("Sostituisci su GitHub") : t("Correggi"), danger: online,
    submit: async () => {
      const emails = rows.filter((r) => r.box.checked).map((r) => r.email);
      if (!emails.length && !sign.checked) throw t("Scegli almeno una correzione.");
      return invoke("fix_old_emails", { path: x.path, emails, signatures: sign.checked, online });
    },
  });
  if (!done) return;
  await reread(x.path);
  render();
  toast(online ? count(done.commits, t("commit corretto, anche su GitHub"), t("commit corretti, anche su GitHub")) : count(done.commits, t("commit corretto"), t("commit corretti")));
  if (done.tags) showError([
    count(done.tags, t("etichetta (tag) indica ancora il commit di prima, non corretto."), t("etichette (tag) indicano ancora i commit di prima, non corretti.")),
    !online && t("Finché non le carichi, su GitHub non si vede."),
  ].filter(Boolean).join(" "));
}

/** La correzione proposta per ogni tipo di problema. */
function remedy(x, code) {
  const act = (text, cmd, done) => btn(text, () => projectAction(x, () => invoke(cmd, { path: x.path }), done));
  switch (code) {
    case "identity": return act(t("Correggi email"), "fix_identity", t("Email corretta in {project}", { project: x.name }));
    case "history": return x.work?.branch && btn(t("Correggi i commit…"), () => fixHistory(x));
    case "ssh": return act(t("Passa a HTTPS"), "use_https", t("{project} ora usa HTTPS", { project: x.name }));
    case "hooks_path": return act(t("Aggiungi i controlli"), "install_hooks", t("Controlli aggiunti a {project}", { project: x.name }));
    case "unknown_owner": return btn(t("Assegna a un account"), () => assignOwner(ownerOf(x)));
    case "pin_missing": return btn(t("Scegli in automatico"), () => useAccount(x, ""));
    default: return null;
  }
}

// ------------------------------------------------------------ commit e caricamento

const count = (n, one, many) => `${n} ${n === 1 ? one : many}`;
const KINDS = () => ({ new: t("nuovo"), changed: t("modificato"), deleted: t("eliminato"), conflict: t("in conflitto"), removed: t("tolto da git"), folder: t("ora è una cartella"), submodule: t("progetto collegato"), nested: t("altro progetto, non incluso") });

/** Ciò che si sta scrivendo per il prossimo commit: resta anche quando la pagina si ridisegna. */
const drafts = new Map();
function draftOf(x) {
  if (!drafts.has(x.path)) {
    const box = el("textarea", { "aria-label": t("Cosa hai cambiato in {project}", { project: x.name }), placeholder: t("Cosa hai cambiato?") });
    drafts.set(x.path, { box, off: new Set(), on: new Set() });
  }
  return drafts.get(x.path);
}

/** I progetti dentro il progetto non si prendono da soli: quelli collegati solo se scelti, gli altri mai. */
const isPicked = (draft, c) => c.kind !== "nested" && (c.kind === "submodule" ? draft.on.has(c.path) : !draft.off.has(c.path));

/** Esegue un'operazione git e, comunque vada, rilegge il progetto. */
const gitWork = (x, work) => run(x.path, async () => {
  try { await work(); } finally { await reread(x.path); }
});

function commit(x, upload) {
  const draft = draftOf(x);
  const files = x.work.changes.filter((c) => isPicked(draft, c)).map((c) => c.path);
  return gitWork(x, async () => {
    await invoke("commit", { path: x.path, message: draft.box.value, files });
    draft.box.value = ""; // ciò che era stato escluso resta escluso
    if (!upload) { toast(t("Commit fatto in {project}", { project: x.name })); return; }
    try { await send(x); }
    catch (err) { throw t("Il commit è fatto, ma non è stato caricato. {error}", { error: err }); }
    toast(t("{project}: commit fatto e caricato", { project: x.name }));
  });
}
/** Carica. Se durante il controllo hai tolto dei file, alla fine dice quali e come tornare indietro. */
async function send(x) {
  const notes = await invoke("push", { path: x.path });
  if (notes) ask({ title: t("Caricato senza i file tolti"), body: [p(notes, "text")], action: "OK", notice: true });
}
const push = (x) => gitWork(x, async () => { await send(x); toast(t("{project}: commit caricati", { project: x.name })); });
const pull = (x) => gitWork(x, async () => {
  const n = await invoke("pull", { path: x.path });
  toast(n ? `${x.name}: ${count(n, t("commit scaricato"), t("commit scaricati"))}` : t("{project} è già aggiornato", { project: x.name }));
});

/** I rami del progetto: crearne uno, passare a un altro, unirli, eliminarli. */
async function showBranches(x) {
  let found = null;
  await run(x.path, async () => { found = await invoke("branches", { path: x.path }); });
  if (!found) return;
  const { current, main, branches } = found;
  const act = (text, work, look = "") => btn(text, () => { dialog.close(); work(); }, look);
  const row = (b) => {
    const now = b.name === current;
    const about = [
      !b.local && t("solo su GitHub"),
      !now && current && (b.ahead ? (b.ahead === 1 ? t("1 commit da unire") : t("{n} commit da unire", { n: b.ahead })) : t("già unito")),
      ago(b.when),
    ].filter(Boolean).join(", ");
    return el("li", {},
      el("div", { class: "grow" }, el("strong", { class: "text", textContent: b.name, title: b.name }), el("div", { class: "soft", textContent: about })),
      now ? el("span", { class: "pill", textContent: t("attuale") }) : [
        current && b.ahead > 0 && act(t("Unisci qui"), () => mergeBranch(x, b.name, current, false)),
        act(t("Passa"), () => switchBranch(x, b.name)),
        b.local && b.name !== main && act(t("Elimina…"), () => deleteBranch(x, b)),
      ].filter(Boolean));
  };
  const mine = branches.find((b) => b.name === current);
  await ask({
    title: t("Rami di {project}", { project: x.name }),
    body: [
      !current && p(t("Il progetto non è su un ramo: di solito succede quando si scarica una versione precisa. Crea un ramo da qui per tenere le tue modifiche."), "warn"),
      found.offline && p(t("Non riesco a raggiungere GitHub: i rami online sono quelli dell'ultima volta."), "warn"),
      branches.length > 0 && el("ul", { class: "branches" }, branches.map(row)),
      found.more > 0 && p(t("e altri {n} rami più vecchi, solo su GitHub", { n: found.more }), "soft"),
      el("div", { class: "row" },
        act(t("Nuovo ramo…"), () => newBranch(x, current), current ? "" : "primary"),
        mine && main && main !== current && act(t("Unisci {from} in {into}", { from: current, into: main }), () => mergeBranch(x, current, main, true))),
    ].filter(Boolean),
    action: t("Chiudi"), notice: true,
  });
}

async function newBranch(x, current) {
  const name = el("input", { type: "text", spellcheck: false, autocomplete: "off", placeholder: t("per esempio nuova-pagina") });
  const made = await ask({
    title: t("Nuovo ramo in {project}", { project: x.name }),
    body: [p(current ? t("Parte da {branch}, com'è adesso. Le modifiche non ancora salvate restano.", { branch: current }) : t("Parte da dove sei adesso. Le modifiche non ancora salvate restano."), "text"), field(t("Nome"), name)],
    action: t("Crea ramo"),
    submit: async () => {
      const wanted = name.value.trim().replace(/\s+/g, "-");
      if (!wanted) throw t("Scrivi il nome del ramo.");
      await invoke("create_branch", { path: x.path, name: wanted });
      return wanted;
    },
  });
  if (made) projectAction(x, async () => {}, t("{project} è sul ramo {branch}", { project: x.name, branch: made }));
}

const switchBranch = (x, name) => projectAction(x, () => invoke("switch_branch", { path: x.path, name }), t("{project} è sul ramo {branch}", { project: x.name, branch: name }));

/** Unisce `from` in `into`; con `away` ci si sposta prima su `into`. */
async function mergeBranch(x, from, into, away) {
  const go = await ask({
    title: t("Unisci {from} in {into}", { from, into }),
    body: [
      p(t("I commit di {from} entrano in {into}. Su GitHub non cambia niente finché non premi «Push».", { from, into }), "text"),
      away && p(t("Alla fine il progetto resta sul ramo {into}.", { into }), "soft"),
      p(t("Se i due rami cambiano le stesse righe, rimetto tutto com'era e te lo dico."), "soft"),
    ].filter(Boolean),
    action: t("Unisci"),
  });
  if (!go) return;
  await gitWork(x, async () => {
    const n = await invoke("merge_branch", { path: x.path, name: away ? into : from, into: away });
    toast(n ? t("{from} unito in {into}", { from, into }) : t("{into} aveva già tutto", { into }));
  });
}

async function deleteBranch(x, b) {
  const online = el("input", { type: "checkbox" });
  const done = await ask({
    title: t("Elimina il ramo {branch}", { branch: b.name }),
    body: [
      b.unique > 0
        ? p(`${count(b.unique, t("commit è solo in questo ramo."), t("commit sono solo in questo ramo."))} ${b.online ? t("Quelli già caricati restano su GitHub, se non elimini anche lì. Gli altri si perdono.") : t("Eliminandolo si perdono.")}`, "warn")
        : p(t("I suoi commit sono già anche in un altro ramo: non si perde niente."), "text"),
      b.online && !isOthers(x) && el("label", { class: "check" }, online, el("span", { textContent: t("Elimina anche da GitHub") })),
    ].filter(Boolean),
    action: t("Elimina"), danger: true,
    submit: async () => {
      await invoke("delete_branch", { path: x.path, name: b.name, online: online.checked, force: b.unique > 0 });
      return true;
    },
  });
  if (done) projectAction(x, async () => {}, t("Ramo {branch} eliminato", { branch: b.name }));
}

function workBox(x) {
  const w = x.work;
  if (!w) return null;
  if (state.busy.has(x.path)) return p(t("Attendi… Se c'è qualcosa da decidere si apre una finestra."), "soft");
  if (!state.overview.active) return p(t("Attiva ghswitch per fare commit e caricare con l'account giusto."), "soft");
  if (!w.branch) return el("div", { class: "work" },
    p(t("Il progetto non è su un ramo: di solito succede quando si scarica una versione precisa. Crea un ramo da qui per tenere le tue modifiche."), "warn"),
    el("div", { class: "row" }, btn(t("Nuovo ramo…"), () => newBranch(x, null), "primary"), btn(t("Rami…"), () => showBranches(x))));
  const others = isOthers(x);
  const parts = [others && p(t("Questo progetto è collegato a {repo}, che non è di un tuo account: puoi scaricarne gli aggiornamenti, ma non caricarci niente. Se ci lavori tu, crea un repo tuo.", { repo: x.repo }), "soft text"),
    !w.remote && p(t("Questo progetto è solo sul computer. «Metti su GitHub» crea il repo e lo carica."), "soft"),
    el("div", { class: "branch" }, icon("branch"), el("span", { textContent: t("Ramo {branch}", { branch: w.branch }) }), btn(t("Rami…"), () => showBranches(x)))];
  if (w.changes.length) {
    const draft = draftOf(x), kinds = KINDS();
    const picked = w.changes.filter((c) => isPicked(draft, c)).length;
    const all = el("input", { type: "checkbox", checked: picked === w.changes.length, onchange: () => {
      draft.off = new Set(all.checked ? [] : w.changes.map((c) => c.path));
      draft.on.clear();
      render();
    } });
    all.indeterminate = picked > 0 && picked < w.changes.length;
    const SHOWN = 300;
    const more = w.changes.length - SHOWN;
    const taken = w.changes.slice(SHOWN).filter((c) => isPicked(draft, c)).length;
    parts.push(
      el("label", { class: "check" }, all, el("span", { textContent: w.changes.length === 1 ? t("{picked} di 1 file modificato", { picked }) : t("{picked} di {total} file modificati", { picked, total: w.changes.length }) })),
      el("ul", { class: "files", key: `files:${x.path}` }, w.changes.slice(0, SHOWN).map((c) => el("li", {}, el("label", { class: "check" },
        el("input", { type: "checkbox", "aria-label": c.path, checked: isPicked(draft, c), disabled: c.kind === "nested", onchange: (e) => {
          if (e.target.checked) { draft.off.delete(c.path); draft.on.add(c.path); }
          else { draft.off.add(c.path); draft.on.delete(c.path); }
          render();
        } }),
        el("span", { textContent: c.path }),
        el("span", { class: c.kind === "conflict" ? "bad" : "soft", textContent: kinds[c.kind] })))),
        more > 0 && el("li", { class: "soft", textContent: t("e altri {more}, di cui {taken} nel commit", { more, taken }) })),
      draft.box);
  }
  const buttons = [];
  if (w.changes.length) {
    if (w.remote && !others) buttons.push(btn(t("Commit e push"), () => commit(x, true), "primary"));
    buttons.push(btn(w.remote && !others ? t("Solo commit") : t("Commit"), () => commit(x, false), w.remote ? "" : "primary"));
  }
  if (others) buttons.push(btn(t("Crea un repo tuo…"), () => makeMine(x), "primary"));
  if (w.remote && w.ahead && !others) buttons.push(btn(t("Push ({n})", { n: w.ahead }), () => push(x), w.changes.length ? "" : "primary"));
  if (w.remote && !w.ahead && !w.published && !w.changes.length) parts.push(p(t("Non c'è ancora niente da caricare."), "soft"));
  if (w.remote) buttons.push(btn(w.behind ? t("Pull ({n})", { n: w.behind }) : t("Pull"), () => pull(x)));
  if (!w.remote) buttons.push(btn(t("Metti su GitHub…"), () => publish(x), w.changes.length ? "" : "primary"));
  if (!w.changes.length && !w.ahead && w.published) parts.push(p(t("Tutto salvato e caricato."), "ok"));
  return el("div", { class: "work" }, ...parts, el("div", { class: "row" }, buttons));
}

async function addProject() {
  const path = await invoke("choose_folder", { title: t("Quale cartella vuoi mettere su GitHub?") }).catch(showError);
  if (typeof path !== "string") return;
  await run("add-project", async () => {
    await invoke("init_project", { path });
    projectsTouched();
    const fresh = await invoke("project", { path });
    state.projects = [fresh, ...(state.projects || []).filter((x) => x.path !== path)];
    state.query = "";
    state.onlyTrouble = false;
    state.open.add(path);
    if (!fresh.repo && !fresh.work?.remote) publish(fresh);
  });
}

const REASONS = () => ({
  explicit: t("Scelto da te per questo progetto"),
  owner: t("Scelto dal proprietario su GitHub"),
  default: t("Account predefinito: il progetto non è su GitHub"),
  no_default: t("Il progetto non è su GitHub e non c'è un account predefinito"),
  unknown_owner: t("Nessun account gestisce questo proprietario"),
  unreadable: t("Git non riesce a leggere il progetto"),
});

/** A che punto è un progetto: il ramo si completa passo dopo passo, ed è spezzato se c'è qualcosa da sistemare. */
function stageOf(x) {
  const w = x.work;
  if (inTrouble(x)) return { branch: "broken", text: t("C'è qualcosa da sistemare") };
  if (!w) return { branch: "local", text: x.repo ? t("Stato non disponibile") : t("Non è ancora su GitHub") };
  if (!w.remote) return { branch: "local", text: t("Non è ancora su GitHub") };
  if (isOthers(x) && w.ahead) return { branch: "ahead", text: t("Hai commit tuoi: per caricarli serve un repo tuo") };
  if (w.changes.some((c) => c.kind !== "nested")) return { branch: "changed", text: t("Ci sono modifiche da mettere in un commit") };
  if (w.ahead) return { branch: "ahead", text: t("Ci sono commit da caricare") };
  if (!w.published) return { branch: "local", text: t("Non c'è ancora niente su GitHub") };
  return { branch: "synced", text: t("Tutto salvato e caricato") };
}

/** Sulla riga, il passo successivo: commit, push o collegamento a GitHub. */
function quickAction(x) {
  const w = x.work;
  if (!w.remote) return btn(t("Metti su GitHub…"), () => publish(x));
  if (w.changes.some((c) => c.kind !== "nested")) return btn(t("Commit…"), () => { state.open.add(x.path); render(); draftOf(x).box.focus(); });
  if (w.ahead) return isOthers(x) ? btn(t("Crea un repo tuo…"), () => makeMine(x)) : btn(t("Push"), () => push(x), "tint");
  return btn(t("Pull"), () => pull(x), "quiet");
}

function stop(x) {
  const open = state.open.has(x.path);
  const busy = state.busy.has(x.path);
  const toggle = () => { if (open) state.open.delete(x.path); else state.open.add(x.path); render(); };
  const todo = x.work && [
    x.work.changes.length && count(x.work.changes.length, t("modifica"), t("modifiche")),
    x.work.remote && x.work.ahead && (isOthers(x) ? count(x.work.ahead, t("commit tuo"), t("commit tuoi")) : t("{n} da caricare", { n: x.work.ahead }))].filter(Boolean).join(", ");
  const account = accountSelect(x.reason === "explicit" ? x.account : "", t("Account di {project}", { project: x.name }), (v) => useAccount(x, v),
    [["", x.reason === "explicit" ? t("Scelta automatica") : x.account ? t("{account} (automatico)", { account: x.account }) : t("Scegli account")]]);
  account.disabled = busy;
  const where = x.repo || (x.elsewhere ? t("Non su GitHub") : t("Solo su questo computer"));
  const stage = stageOf(x);
  const bar = el("div", { class: "bar" },
    el("button", { type: "button", class: "open", id: `bar:${x.path}`, "aria-expanded": String(open), onclick: toggle },
      el("span", { class: "stagebox", role: "img", title: stage.text, "aria-label": stage.text }, branch(stage.branch, stage.branch === "broken" ? "bad" : "")),
      el("span", { class: "names" },
        el("span", { class: "name", textContent: x.name, title: x.name }),
        el("span", { class: "sub", textContent: busy ? t("Attendi…") : [where, ago(x.last_used)].filter(Boolean).join(", ") })),
      todo && el("span", { class: "todo", textContent: todo }),
      icon("chevron", "turn")),
    !busy && !open && state.overview.active && x.work?.branch && quickAction(x),
    x.reason !== "unreadable" && popup(account));
  const shown = findingsOf(x).filter((f) => open || f.severity === "problem");
  const oldEmails = shown.find((f) => f.code === "history"); // una finestra sola per tutte le email
  const fixes = shown.map((f) => el("div", { class: "fix" },
    p(f.text, f.severity === "problem" ? "bad text" : "warn text"), busy || (f.code === "history" && f !== oldEmails) ? null : remedy(x, f.code)));
  const panel = open && el("div", { class: "panel" },
    workBox(x),
    el("div", { class: "about" }, p(REASONS()[x.reason], "soft"), p(x.path, "soft text")),
    el("div", { class: "row" },
      x.repo && !isOthers(x) && btn(t("Cambia proprietario"), () => changeOwner(x)),
      x.repo && !isOthers(x) && x.account && btn(t("Cambia nome…"), () => renameRepo(x.repo, x)),
      isOthers(x) && !x.account && btn(t("È di un mio account"), () => assignOwner(ownerOf(x))),
      !isOthers(x) && x.account && x.work?.branch && !oldEmails && btn(t("Correggi i commit…"), () => fixHistory(x)),
      btn(t("Mostra cartella"), () => invoke("reveal", { path: x.path }).catch(showError)),
      x.repo && btn(t("Apri su GitHub"), () => invoke("open_github", { page: x.repo }).catch(showError))));
  return el("li", { key: x.path }, bar, ...fixes, panel);
}

function track(name, stops, title = t("Senza account")) {
  return el("section", { class: "section" },
    el("header", {}, name && avatar(name),
      el("h2", { textContent: name || title }),
      el("span", { class: "soft", textContent: count(stops.length, t("progetto"), t("progetti")) })),
    el("ul", { class: "group" }, stops.map(stop)));
}

function projectsPage() {
  const all = state.projects || [];
  const troubled = all.filter(inTrouble).length;
  if (!troubled) state.onlyTrouble = false;
  const search = el("input", { id: "q", type: "search", placeholder: t("Cerca un progetto"), "aria-label": t("Cerca un progetto"), value: state.query, oninput: () => { state.query = search.value; render(); } });
  const head = pageHead(t("Progetti"),
    troubled > 0 && el("label", { class: "check toggle" },
      el("input", { id: "trouble", type: "checkbox", checked: state.onlyTrouble, onchange: (e) => { state.onlyTrouble = e.target.checked; render(); } }),
      el("span", { textContent: t("Da sistemare ({n})", { n: troubled }) })),
    searchField(search), refreshButton("rescan", state.scanning, scan),
    el("button", { type: "button", class: "btn square", id: "add", title: t("Aggiungi progetto"), "aria-label": t("Aggiungi progetto"), onclick: addProject }, icon("plus")));
  if (state.projectsError) return [head, p(state.projectsError, "bad text")];
  if (!state.projects) return [head, empty(place("folder"), t("Cerco i progetti"), t("La prima volta il Mac può chiederti il permesso di leggere Scrivania e Documenti."))];
  if (!all.length) {
    return [head, empty(place("folder"), t("Nessun progetto trovato"),
      t("Se il Mac ti ha chiesto il permesso di leggere le cartelle e hai detto no, riattivalo in Impostazioni di Sistema, Privacy e sicurezza, File e cartelle."),
      btn(t("Scegli dove cercare"), () => go("settings")), btn(t("Scarica da GitHub"), () => go("github"), "primary"))];
  }
  const q = state.query.trim().toLowerCase();
  const list = all.filter((x) => (!state.onlyTrouble || inTrouble(x)) &&
    (!q || `${x.name} ${x.repo || ""} ${x.path}`.toLowerCase().includes(q)));
  if (!list.length) return [head, empty(place("folder"), t("Nessun progetto con questo nome"))];
  const names = state.overview.accounts.map((a) => a.name);
  const own = list.filter((x) => !isOthers(x));
  const groups = [[null, own.filter((x) => !names.includes(x.account))], ...names.map((n) => [n, own.filter((x) => x.account === n)]),
    [null, list.filter(isOthers), t("Collegati a repo di altri")]];
  return [head, ...groups.filter(([, s]) => s.length).map((g) => track(...g))];
}

// ------------------------------------------------------------ GitHub

async function download(repo) {
  const parent = await invoke("choose_folder", { title: t("Dove metto {name}?", { name: repo.full_name.split("/")[1] }) }).catch(showError);
  if (typeof parent !== "string") return;
  await run(`clone:${repo.full_name}`, async () => {
    const path = await invoke("clone_repo", { fullName: repo.full_name, parent });
    if (!path) { toast(t("Annullato, non ho scaricato niente")); return; }
    projectsTouched();
    const fresh = await invoke("project", { path });
    state.projects = [fresh, ...(state.projects || [])];
    toast(t("{repo} scaricato in {path}", { repo: repo.full_name, path }));
  });
}

/** Un repo nuovo da zero, e se si vuole la sua cartella sul computer. */
async function newRepo() {
  const fields = repoFields(state.repoAccount || state.overview.accounts.find((a) => a.is_default)?.name, "");
  if (!fields) return;
  const local = el("input", { type: "checkbox", checked: true });
  const done = await ask({
    title: t("Nuovo repo su GitHub"),
    body: [...fields.rows,
      el("label", { class: "check" }, local, el("span", { textContent: t("Crea anche la cartella su questo computer") })),
      p(t("Hai già i file in una cartella? Usa «+» nella pagina Progetti."), "soft")],
    action: t("Crea repo"),
    submit: () => invoke("new_repo", fields.get()),
  });
  if (!done) return;
  toast(t("{repo} creato su GitHub", { repo: done }));
  loadRepos();
  if (local.checked) await download({ full_name: done });
}

function githubPage() {
  const search = el("input", { id: "rq", type: "search", placeholder: t("Cerca su GitHub"), "aria-label": t("Cerca tra i repo"), value: state.repoQuery, oninput: () => { state.repoQuery = search.value; render(); } });
  const filter = accountSelect(state.repoAccount, t("Mostra i repo di"), (v) => { state.repoAccount = v; render(); }, [["", t("Tutti gli account")]]);
  const head = pageHead("GitHub", popup(filter), searchField(search), refreshButton("reload", state.reposLoading, loadRepos), btn(t("Nuovo repo"), newRepo, "primary"));
  if (!state.repos) return [head, empty(place("cloud"), t("Leggo i repo da GitHub"))];
  const errors = state.repos.errors.map(([name, text]) => el("div", { class: "notice problem" }, icon("warning"),
    p(name ? t("Non riesco a leggere i repo di {name}: {text}", { name, text }) : text, "text"), name && btn(t("Vai all'account"), () => go("accounts"))));
  const local = new Map();
  for (const x of state.projects || []) for (const r of x.repos) if (!local.has(r)) local.set(r, x);
  const q = state.repoQuery.trim().toLowerCase();
  const list = state.repos.repos.filter((r) => (!q || r.full_name.toLowerCase().includes(q)) && (!state.repoAccount || r.accounts.includes(state.repoAccount)));
  const rows = list.map((r) => {
    const here = local.get(r.full_name.toLowerCase());
    const busy = state.busy.has(`clone:${r.full_name}`);
    return el("li", {},
      el("span", { class: "avatars", role: "img", "aria-label": t("Account: {names}", { names: r.accounts.join(", ") }), title: r.accounts.join(", ") }, r.accounts.slice(0, 2).map((a) => avatar(a))),
      el("span", { class: "names" },
        el("button", { type: "button", class: "link name", title: t("Apri {repo} su GitHub", { repo: r.full_name }), textContent: r.full_name, onclick: () => invoke("open_github", { page: r.full_name }).catch(showError) }),
        el("span", { class: "sub" }, r.private && icon("lock"), [r.private ? t("Privato") : t("Pubblico"), ago(Date.parse(r.updated_at) / 1000)].filter(Boolean).join(", "))),
      canRename(r) && btn(t("Cambia nome…"), () => renameRepo(r.full_name, here)),
      here ? btn(t("Mostra cartella"), () => invoke("reveal", { path: here.path }).catch(showError))
        : Object.assign(btn(busy ? t("Scarico…") : t("Scarica"), () => download(r), "tint"), { disabled: busy }));
  });
  if (!rows.length) return [head, ...errors, !errors.length && empty(place("cloud"), q || state.repoAccount ? t("Nessun repo trovato") : t("I tuoi account non hanno ancora repo"))].filter(Boolean);
  return [head, ...errors, el("ul", { class: "group table" }, rows)];
}

// ------------------------------------------------------------ account

function tokenLine(name) {
  const token = state.tokens[name];
  const shown = (cls, symbol, text, ...more) => el("span", { class: "state" }, symbol && icon(symbol, cls), el("span", { class: cls, textContent: text }), ...more);
  if (!token) return shown("", null, t("Controllo…"));
  if (token.error) return shown("bad", "warning", t("Non funziona: {error}", { error: token.error }), btn(t("Riprova"), () => { delete state.tokens[name]; render(); checkTokens(); }));
  if (token.warnings.length) return shown("warn", "warning", token.warnings.join(" "));
  return shown("ok", "check", t("Valido"));
}

async function replaceToken(a) {
  const token = el("input", { type: "password", autocomplete: "off", spellcheck: false, required: true });
  const done = await ask({
    title: t("Nuovo token per {account}", { account: a.name }),
    body: [
      p(t("Entra su GitHub come {login}, crea il token e incollalo qui.", { login: a.login })),
      btn(t("Crea il token su GitHub"), () => invoke("open_github", { page: "new-token" }).catch(showError)),
      field("Token", token),
    ],
    action: t("Sostituisci token"),
    submit: () => invoke("replace_token", { name: a.name, token: token.value }).then(() => true),
  });
  token.value = "";
  if (done) { delete state.tokens[a.name]; toast(t("Token di {account} sostituito", { account: a.name })); render(); checkTokens(); }
}

const EMAIL_HINT = () => t("È l'email privata che ti dà GitHub: collega i commit al tuo profilo senza mostrare il tuo indirizzo vero.");

function makeDefault(name) {
  return run("default", async () => {
    await invoke("set_default", { name });
    toast(t("{name} è l'account predefinito", { name }));
    accountsChanged();
  });
}

async function editAccount(a) {
  let choices = null, noreply = null;
  await run(`edit:${a.name}`, async () => {
    [choices, noreply] = await Promise.all([
      invoke("owner_choices", { name: a.name }),
      invoke("noreply_email", { name: a.name }).catch(() => null), // è solo un suggerimento
    ]);
  });
  if (!choices) return;
  const text = (value, extra = {}) => el("input", { type: "text", value, autocomplete: "off", spellcheck: false, required: true, ...extra });
  const name = text(a.name), commitName = text(a.commit_name), email = text(a.commit_email, { type: "email" });
  const own = new Set(a.owners.map((o) => o.toLowerCase()));
  const boxes = choices.map((o) => {
    const box = el("input", { type: "checkbox", checked: own.has(o.name.toLowerCase()), disabled: Boolean(o.taken_by) });
    return { box, name: o.name, row: el("label", { class: "check" }, box, el("span", { textContent: o.taken_by ? t("{owner} (già di {account})", { owner: o.name, account: o.taken_by }) : o.name })) };
  });
  const others = text("", { required: false });
  const suggestion = noreply && noreply !== a.commit_email
    ? [btn(t("Usa l'email privata di GitHub"), () => { email.value = noreply; }), p(`${noreply}. ${EMAIL_HINT()}`, "soft text")] : [];
  const done = await ask({
    title: t("Modifica {account}", { account: a.name }),
    body: [
      field(t("Nome breve"), name), field(t("Nome che compare nei commit"), commitName), field(t("Email che compare nei commit"), email), ...suggestion,
      el("fieldset", {}, el("legend", { textContent: t("Usalo per i progetti di") }), boxes.map((b) => b.row)),
      field(t("Altri utenti o organizzazioni GitHub, separati da virgola"), others),
      p(t("Vale per i prossimi commit. Quelli già fatti si correggono aprendo il progetto in Progetti."), "soft"),
    ],
    action: t("Salva modifiche"),
    submit: async () => {
      const typed = others.value.split(",").map((s) => s.trim()).filter(Boolean);
      const owners = [...boxes.filter((b) => b.box.checked).map((b) => b.name), ...typed];
      const edit = { name: name.value.trim(), commit_name: commitName.value, commit_email: email.value, owners };
      try {
        const out = await invoke("update_account", { name: a.name, edit });
        if (edit.name !== a.name) delete state.tokens[a.name];
        return out;
      } finally { await accountsChanged(); }
    },
  });
  if (!done) return;
  toast(done.updated ? `${t("Modifiche salvate")}. ${count(done.updated, t("progetto aggiornato"), t("progetti aggiornati"))}` : t("Modifiche salvate"));
  if (done.problems.length) showError(`${t("Account modificato, ma resta qualcosa da sistemare.")}\n${done.problems.join("\n")}`);
  checkTokens();
}

async function removeAccount(a) {
  const done = await ask({
    title: t("Rimuovere l'account {account}?", { account: a.name }),
    body: [p(t("Il token viene cancellato da questo computer. I progetti e i repo su GitHub restano dove sono, ma non avranno più un account."))],
    action: t("Rimuovi account"), danger: true,
    submit: () => invoke("remove_account", { name: a.name }).then(() => true).finally(accountsChanged),
  });
  if (done) { delete state.tokens[a.name]; toast(t("Account {account} rimosso", { account: a.name })); render(); }
}

function accountCard(a) {
  const fact = (label, value) => el("div", { class: "fact" }, el("span", { textContent: label }), typeof value === "string" ? el("span", { textContent: value }) : value);
  return el("section", { key: a.name, class: "section account" }, el("div", { class: "group" },
    el("div", { class: "who" }, avatar(a.name, "big"),
      el("div", { class: "names" }, el("h2", { class: "badge", textContent: a.name }), el("span", { class: "soft", textContent: a.login })),
      a.is_default && el("span", { class: "pill", textContent: t("Predefinito") })),
    fact(t("Nome nei commit"), a.commit_name),
    fact(t("Email nei commit"), a.commit_email),
    fact(t("Gestisce i progetti di"), a.owners.join(", ") || t("nessuno")),
    fact("Token", tokenLine(a.name)),
    el("div", { class: "actions" },
      btn(state.busy.has(`edit:${a.name}`) ? t("Un momento…") : t("Modifica"), () => editAccount(a)),
      !a.is_default && btn(t("Rendi predefinito"), () => makeDefault(a.name)),
      btn(t("Sostituisci token"), () => replaceToken(a)),
      btn(t("Rimuovi"), () => removeAccount(a), "danger"))));
}

/** Il modulo si costruisce una volta sola: ridisegnare la pagina non cancella ciò che si sta scrivendo. */
let addForm = null;
function buildAddForm() {
  const token = el("input", { type: "password", autocomplete: "off", spellcheck: false, required: true });
  const message = el("div", { "aria-live": "polite" });
  const verify = el("button", { class: "btn", textContent: t("Verifica") });
  const last = el("li", { inert: true });
  const verifyForm = el("form", {
    class: "stack",
    onsubmit: async (e) => {
      e.preventDefault();
      verify.disabled = token.disabled = true; // il token verificato è quello che si salva
      last.inert = true;
      message.replaceChildren(p(t("Chiedo a GitHub…"), "soft"));
      try {
        const check = await invoke("check_token", { token: token.value });
        message.replaceChildren(p(t("Token valido: è di {login}", { login: check.login }), "ok"), ...check.warnings.map((w) => p(w, "warn text")));
        fillDetails(check);
      } catch (err) {
        message.replaceChildren(p(String(err), "bad text"));
      }
      verify.disabled = token.disabled = false;
    },
  }, field("Token", token), verify, message);

  function fillDetails(check) {
    const text = (value, extra = {}) => el("input", { type: "text", value, autocomplete: "off", spellcheck: false, required: true, ...extra });
    const name = text(check.login.toLowerCase());
    const commitName = text("");
    const email = text(check.email || "", { type: "email" });
    const boxes = check.owners.map((o) => {
      const box = el("input", { type: "checkbox", checked: !o.taken_by && o.name === check.login, disabled: Boolean(o.taken_by) });
      return { box, name: o.name, row: el("label", { class: "check" }, box, el("span", { textContent: o.taken_by ? t("{owner} (già di {account})", { owner: o.name, account: o.taken_by }) : o.name })) };
    });
    const error = p("", "bad text");
    const save = el("button", { class: "btn primary", textContent: t("Aggiungi account") });
    last.replaceChildren(el("h2", { textContent: t("Completa l'account") }), el("form", {
      class: "stack",
      onsubmit: async (e) => {
        e.preventDefault();
        save.disabled = true;
        error.textContent = "";
        try {
          await invoke("add_account", {
            name: name.value.trim(), commitName: commitName.value, commitEmail: email.value,
            owners: boxes.filter((b) => b.box.checked).map((b) => b.name), token: token.value,
          });
          closeAdd();
          toast(t("Account {account} aggiunto", { account: name.value.trim() }));
          await accountsChanged();
          checkTokens();
        } catch (err) {
          const before = state.overview.accounts.length;
          await loadOverview();
          if (state.overview.accounts.length > before) { // salvato, ma qualcosa dopo non è riuscito
            closeAdd();
            await accountsChanged();
            showError(t("L'account è stato aggiunto, ma non ho potuto aggiornare git: {error}", { error: err }));
            return;
          }
          error.textContent = String(err);
          save.disabled = false;
        }
      },
    },
    field(t("Nome breve, per riconoscerlo qui (es. personale, studio)"), name),
    field(t("Nome che compare nei commit"), commitName),
    field(t("Email che compare nei commit"), email),
    check.email && p(`${EMAIL_HINT()} ${t("Se preferisci puoi scriverne un'altra.")}`, "soft"),
    el("fieldset", {}, el("legend", { textContent: t("Usalo per i progetti di") }), boxes.map((b) => b.row)),
    error, save));
    last.inert = false;
    commitName.focus();
  }
  token.addEventListener("input", () => { last.inert = true; });

  last.append(el("h2", { textContent: t("Completa l'account") }), p(t("Nome, email dei commit e progetti da gestire.")));
  const steps = el("ol", { class: "steps" },
    el("li", {}, el("h2", { textContent: t("Crea il token su GitHub") }),
      p(t("Il token è la chiave con cui ghswitch entra per te. Nel browser entra con l'utente che vuoi aggiungere, scegli la scadenza, premi «Generate token» e copialo.")),
      btn(t("Apri GitHub"), () => invoke("open_github", { page: "new-token" }).catch(showError))),
    el("li", {}, el("h2", { textContent: t("Incollalo qui") }), p(t("Resta nel Portachiavi di questo computer."), "soft"), verifyForm),
    last);
  return { node: steps, clear: () => { token.value = ""; } };
}
function closeAdd() {
  if (addForm) addForm.clear();
  addForm = null;
  state.adding = false;
}

function accountsPage() {
  const { accounts } = state.overview;
  if (state.adding || !accounts.length) {
    addForm ??= buildAddForm();
    return [pageHead(accounts.length ? t("Aggiungi un account") : t("Aggiungi il primo account"),
      accounts.length > 0 && btn(t("Annulla"), () => { closeAdd(); render(); })), addForm.node];
  }
  return [pageHead(t("Account"), btn(t("Aggiungi account"), () => { state.adding = true; render(); }, "primary")),
    ...accounts.map(accountCard)];
}

// ------------------------------------------------------------ impostazioni

let settings = null;
async function loadSettings() {
  try { settings = await invoke("settings"); } catch (err) { showError(err); }
  render();
}

function setActive(on) {
  return run("active", async () => {
    const active = await invoke("set_active", { on });
    await loadOverview();
    toast(active === on ? (on ? t("ghswitch è attivo") : t("ghswitch è spento")) : t("Annullato, non è cambiato niente"));
    if (active === on) state.projects = null; // i problemi di prima non valgono più
    scan();
  });
}

function toggleSwitch(label, checked, disabled, onchange) {
  return el("input", { type: "checkbox", class: "switch", role: "switch", "aria-label": label, checked, disabled, onchange: (e) => onchange(e.target.checked) });
}

function languageSelect() {
  const { available } = language;
  const automatic = [["", t("Come il computer")]];
  const select = el("select", { "aria-label": t("Lingua"), onmousedown: () => { choosing = true; }, onblur: chosen, onkeydown: chosen,
    onchange: () => { choosing = false; setLanguage(select.value || null); } },
    [...automatic, ...available].map(([v, name]) => el("option", { value: v, textContent: name })));
  select.value = language.chosen || "";
  return select;
}
/** Cambia subito tutta l'app, senza riavviarla. */
const setLanguage = (code) => run("language", async () => {
  useLanguage(await invoke("set_language", { code }));
  closeAdd(); // costruito con le parole di prima
  drafts.forEach((d, path) => { if (!d.box.value) drafts.delete(path); });
  await loadOverview();
  state.tokens = {};
  if (state.repos) loadRepos();
  scan(); // anche i problemi trovati sono scritti nella lingua di prima
});

function settingsPage() {
  const head = pageHead(t("Impostazioni"));
  if (!settings) return [head];
  const { active, accounts } = state.overview;
  const change = (cmd, args) => run("settings", async () => { await invoke(cmd, args); await loadSettings(); });
  const pick = async () => {
    const path = await invoke("choose_folder", { title: t("Dove sono i tuoi progetti?") }).catch(showError);
    if (typeof path === "string") { await change("add_root", { path }); scan(); }
  };
  const setting = (title, texts, control) => el("div", { class: "setting" }, el("div", {}, el("h2", { textContent: title }), texts), control);
  return [head,
    el("section", { class: "section group" },
      setting(t("ghswitch attivo"), [
        p(accounts.length ? t("Git usa da solo l'account giusto per ogni progetto e controlla ciò che stai per pubblicare. Prima di cambiare la configurazione di git ne salvo una copia; spegnendolo torna com'era. Spegnilo prima di cancellare l'app.")
          : t("Prima aggiungi un account."), "soft"),
        settings.movable && p(t("Sposta ghswitch nella cartella Applicazioni e riaprilo da lì per poterlo attivare."), "bad")],
      toggleSwitch(t("ghswitch attivo"), active, state.busy.has("active") || (!active && (!accounts.length || settings.movable)), setActive)),
      setting(t("Apri al login"), p(t("Tiene ghswitch nella barra in alto. I controlli su commit e push funzionano anche quando l'app è chiusa."), "soft"),
        toggleSwitch(t("Apri al login"), settings.autostart, state.busy.has("settings"), (on) => change("set_autostart", { on }))),
      setting(t("Togli le AI dagli autori"), p(t("Toglie dai commit nuovi le firme di Claude, Codex, Copilot e simili, così non compaiono tra gli autori su GitHub. Per quelli già fatti apri il progetto e premi «Correggi i commit…»."), "soft"),
        toggleSwitch(t("Togli le AI dagli autori"), settings.no_ai, state.busy.has("settings"), (on) => change("set_no_ai", { on }).then(loadOverview).then(render)))),
    el("section", { class: "section group" }, setting(t("Lingua"), null, popup(languageSelect()))),
    el("section", { class: "section group" },
      setting(t("Dove cercare i progetti"), !settings.roots.length && p(t("In tutta la tua cartella ({folder}).", { folder: settings.home }), "soft text"), btn(t("Aggiungi cartella"), pick)),
      settings.roots.map((path) => el("div", { class: "folder", key: path }, place("folder"),
        el("span", { class: "grow", textContent: path, title: path }),
        btn(t("Togli"), async () => { await change("remove_root", { path }); scan(); })))),
    el("div", { class: "version" }, branch("logo", "logo"), el("span", { textContent: `ghswitch ${settings.version}` }))];
}

// ------------------------------------------------------------ cornice

function notices() {
  const { accounts, active, repairs } = state.overview;
  if (!accounts.length || state.page === "accounts" && state.adding) return [];
  if (!active && state.page !== "settings") {
    return [el("div", { class: "notice" }, icon("warning"), p(t("ghswitch non è attivo: git usa i suoi account di sempre.")), btn(t("Attiva"), () => setActive(true), "primary"))];
  }
  if (repairs.length) {
    return [el("div", { class: "notice problem" }, icon("warning"), el("div", {}, repairs.map((r) => p(r, "text"))),
      btn(t("Ripara"), () => run("repair", async () => { await invoke("repair"); await loadOverview(); toast(t("Riparato")); scan(); }), "primary"))];
  }
  return [];
}

const pages = { projects: projectsPage, github: githubPage, accounts: accountsPage, settings: settingsPage };

/** Riconosce lo stesso controllo dopo il ridisegno. */
const keyOf = (node) => [node.closest("[data-key]")?.dataset.key, node.tagName, node.id || node.getAttribute("aria-label") || node.textContent].join("|");

function render() {
  if (choosing && document.activeElement?.tagName === "SELECT") { renderLater = true; return; }
  choosing = renderLater = false;
  const { accounts, active, repairs } = state.overview;
  if (!accounts.length && state.page !== "settings") state.page = "accounts";
  for (const b of document.querySelectorAll("nav button")) {
    const here = b.dataset.page === state.page && b.id !== "status";
    if (here) b.setAttribute("aria-current", "page"); else b.removeAttribute("aria-current");
    if (b.id !== "status") b.disabled = !accounts.length && ["projects", "github"].includes(b.dataset.page);
  }
  document.getElementById("default").replaceChildren(...(accounts.length > 1 ? [
    el("span", { textContent: t("Account predefinito") }),
    popup(accountSelect(accounts.find((a) => a.is_default)?.name ?? "", t("Account predefinito"), makeDefault, accounts.some((a) => a.is_default) ? [] : [["", t("Scegli")]]))] : []));
  const status = document.getElementById("status");
  status.textContent = repairs.length ? t("Da riparare") : active ? t("Attivo") : t("Non attivo");
  status.className = repairs.length ? "repair" : active ? "on" : "";

  // Ridisegnare non deve far perdere il punto in cui si sta scrivendo o leggendo.
  const focused = document.activeElement;
  const key = focused && focused !== document.body && focused !== main ? keyOf(focused) : null;
  const inForm = addForm && addForm.node.contains(focused) ? focused : null;
  const caret = focused && ["search", "textarea"].includes(focused.type) ? focused.selectionStart : null;
  const scroll = main.scrollTop;
  const lists = new Map([...main.querySelectorAll(".files")].map((n) => [n.dataset.key, n.scrollTop]));
  const [head, ...content] = pages[state.page]();
  main.replaceChildren(head, el("div", { class: "content" }, notices(), content));
  main.scrollTop = scroll;
  for (const n of main.querySelectorAll(".files")) n.scrollTop = lists.get(n.dataset.key) || 0;
  const back = inForm || (key && [...document.querySelectorAll("nav select, main button, main select, main input, main textarea")].find((n) => keyOf(n) === key));
  if (back) {
    back.focus({ preventScroll: true });
    if (caret !== null) back.setSelectionRange(caret, caret);
  }
}

function go(page) {
  if (state.page === "accounts" && page !== "accounts" && state.overview.accounts.length) closeAdd();
  state.page = page;
  render();
  main.scrollTop = 0;
  if (state.page === "projects" && !state.projects) scan();
  if (state.page === "github" && !state.repos) loadRepos();
  if (state.page === "accounts") checkTokens();
  if (state.page === "settings") loadSettings();
}

for (const b of document.querySelectorAll("nav button")) {
  b.onclick = () => go(b.dataset.page);
  if (b.dataset.icon) b.prepend(place(b.dataset.icon));
}
listen("page", (e) => go(e.payload));
listen("problem", (e) => showError(e.payload));
listen("changed", scan);
/* Tornando all'app dopo aver lavorato altrove, modifiche e commit devono essere quelli di adesso. */
let lastLook = Date.now();
addEventListener("focus", () => {
  if (state.page !== "projects" || !state.projects || Date.now() - lastLook < 5000) return;
  lastLook = Date.now();
  scan();
});
addEventListener("keydown", (e) => {
  if ((e.metaKey || e.ctrlKey) && e.key === "f") { const s = main.querySelector("input[type=search]"); if (s) { e.preventDefault(); s.focus(); } }
});

onLanguage = () => { day = new Intl.RelativeTimeFormat(language.code, { numeric: "auto" }); };

invoke("language").then(useLanguage).then(loadOverview).then(() => go(state.overview.accounts.length ? "projects" : "accounts"));
