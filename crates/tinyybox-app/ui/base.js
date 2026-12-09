"use strict";

// Shared by every screen.

const PAGE = 100;
const TYPE_WORDS = {
  text: "Text",
  integer: "Number",
  real: "Number",
  money: "Money",
  date: "Date",
  datetime: "Date and time",
  bool: "Yes or no",
  choice: "Choice",
  link: "Linked",
};
const NUMERIC = ["integer", "real", "money"];

const call = (cmd, args = {}) =>
  window.__TAURI__.core.invoke("call", { cmd, args });
const pick = (kind, name) =>
  window.__TAURI__.core.invoke("pick", { kind, name });

const app = document.getElementById("app");
const state = {
  project: null,
  table: null,
  search: "",
  offset: 0,
  selected: new Map(),
};

/** Build an element. All text goes in as text nodes, never as HTML. */
function h(tag, props = {}, ...children) {
  const element = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (key.includes("-")) element.setAttribute(key, value);
    else element[key] = value;
  }
  element.append(...children.filter((child) => child !== null));
  return element;
}

function svg(tag, attributes) {
  const element = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [key, value] of Object.entries(attributes))
    element.setAttribute(key, value);
  return element;
}

const labelOf = (item) => item.label || item.name;

let toastTimer;
function toast(message, { error = false, undo = false } = {}) {
  const box = document.getElementById("toast");
  box.className = error ? "error" : "";
  box.replaceChildren(h("span", {}, message));
  if (undo) box.append(h("button", { onclick: undoLast }, "Undo"));
  box.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => {
    box.hidden = true;
  }, 8000);
}

/** Wrap an event handler so that failures reach the user. */
const guard =
  (action) =>
  async (...args) => {
    try {
      return await action(...args);
    } catch (error) {
      toast(String(error?.message ?? error), { error: true });
    }
  };
