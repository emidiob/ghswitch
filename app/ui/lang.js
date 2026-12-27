"use strict";
/* I testi nel codice sono in italiano; le traduzioni arrivano dal programma (lang/*.json). */
let language = { code: "it", words: {}, chosen: null, available: [] };
let onLanguage = () => {};

/** Il testo nella lingua scelta, con i valori al posto di {nome}. */
function t(text, values = {}) {
  return (language.words[text] ?? text).replace(/\{(\w+)\}/g, (whole, name) => (name in values ? values[name] : whole));
}

/** Applica una lingua anche ai testi scritti nell'HTML (`data-t`). */
function useLanguage(next) {
  language = next;
  document.documentElement.lang = language.code;
  for (const node of document.querySelectorAll("[data-t]")) {
    node.dataset.t ||= node.textContent;
    node.textContent = t(node.dataset.t);
  }
  for (const node of document.querySelectorAll("[data-t-label]")) node.setAttribute("aria-label", t(node.dataset.tLabel));
  onLanguage();
}
