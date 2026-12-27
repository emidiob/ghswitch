"use strict";
const { invoke } = window.__TAURI__.core;
if (/Mac/.test(navigator.platform)) document.documentElement.classList.add("mac");
const $ = (id) => document.getElementById(id);

function el(tag, props = {}, ...children) {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children);
  return node;
}

let sent = false;
function reply(kind, value) {
  if (sent) return;
  sent = true;
  invoke("ask_reply", { reply: value === undefined ? { kind } : { kind, value } });
}
const cancel = () => reply("cancelled");

function button(text, onclick, primary = false) {
  return el("button", { type: "button", className: primary ? "primary" : "", textContent: text, onclick });
}

function show(req, from) {
  // La prima riga è la domanda; il resto sono i dettagli.
  // «ghswitch · controllo prima del commit» dice solo da dove viene la domanda: va in piccolo.
  const lines = req.title.split("\n");
  if (lines.length > 1 && lines[0].startsWith("ghswitch · ")) {
    const context = lines.shift().replace("ghswitch · ", "");
    $("context").textContent = context[0].toUpperCase() + context.slice(1);
  }
  // Più agenti possono chiedere insieme: si vede per quale progetto e da parte di chi.
  const origin = [from.project, from.agent && t("chiesto da {agent}", { agent: from.agent })].filter(Boolean).join(", ");
  if (origin) $("context").textContent = [$("context").textContent, origin].filter(Boolean).join(": ");
  const [first, ...rest] = lines;
  $("title").textContent = first;
  for (const line of rest) if (line.trim()) $("details").append(el("p", { textContent: line.trim(), className: line.startsWith("  ") ? "soft" : "" }));

  if (req.kind === "choose") {
    $("body").className = "choices";
    req.items.forEach((text, i) => $("body").append(button(text, () => reply("index", i))));
    if (!req.items.some((text) => text.startsWith(t("Annulla")))) $("buttons").append(button(t("Annulla"), cancel));
  } else if (req.kind === "choose_many") {
    const boxes = req.items.map((text, i) => {
      const box = el("input", { type: "checkbox", checked: Boolean(req.preselected[i]) });
      $("body").append(el("label", { className: "check" }, box, el("span", { textContent: text })));
      return box;
    });
    const picked = () => reply("indices", boxes.flatMap((b, i) => (b.checked ? [i] : [])));
    $("buttons").append(button(t("Annulla"), cancel), button(t("Conferma"), picked, true));
  } else if (req.kind === "confirm") {
    const no = button(t("No"), () => reply("bool", false), !req.default);
    const yes = button(t("Sì"), () => reply("bool", true), req.default);
    $("buttons").append(no, yes);
    (req.default ? yes : no).focus();
  } else {
    const input = el("input", { type: "text", autocomplete: "off", spellcheck: false });
    input.setAttribute("aria-labelledby", "title");
    $("body").append(input);
    const ok = () => reply("text", input.value);
    $("form").onsubmit = (e) => { e.preventDefault(); ok(); };
    $("buttons").append(button(t("Annulla"), cancel), button(t("Conferma"), ok, true));
    input.focus();
  }
}

$("form").addEventListener("submit", (e) => e.preventDefault());
addEventListener("keydown", (e) => { if (e.key === "Escape") cancel(); });
invoke("language").then(useLanguage).then(() => invoke("ask_origin")).then((from) => invoke("ask_request").then((req) => show(req, from)));
