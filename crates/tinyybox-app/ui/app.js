"use strict";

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

// Start -------------------------------------------------------------------

function showStart() {
  app.replaceChildren(
    h(
      "div",
      { className: "start" },
      h("h1", {}, "Turn a spreadsheet into an organized app"),
      h(
        "div",
        { className: "drop" },
        h("p", {}, "Drop your spreadsheet here"),
        h(
          "button",
          { className: "main", onclick: chooseSheet },
          "Choose a spreadsheet",
        ),
        h(
          "p",
          { className: "muted" },
          "Excel, OpenDocument or CSV. Your spreadsheet is never changed.",
        ),
      ),
      h("button", { onclick: openFile }, "Open a tinyybox file"),
    ),
  );
}

const chooseSheet = guard(async () => {
  const path = await pick("sheet");
  if (path) await openPath(path);
});

const openFile = guard(async () => {
  const path = await pick("open");
  if (path) await openPath(path);
});

async function openPath(path) {
  if (path.toLowerCase().endsWith(".tybx"))
    showProject(await call("open", { path }));
  else showPreview(await call("preview", { path }));
}

// Preview -----------------------------------------------------------------

function showPreview(previews) {
  const sheets = previews.map((preview) => ({
    preview,
    ticked: true,
    choices: {
      list_name: preview.list_name,
      columns: preview.columns.map(({ label, own_list, link }) => ({
        label,
        own_list,
        link,
      })),
    },
  }));

  const importButton = h("button", { className: "main" }, "Import");
  importButton.onclick = guard(async () => {
    const ticked = sheets.filter((sheet) => sheet.ticked);
    if (ticked.length === 0) throw new Error("Tick at least one sheet.");
    const path = state.project
      ? null
      : await pick("save", ticked[0].choices.list_name);
    if (!state.project && !path) return;
    importButton.disabled = true;
    try {
      const before = state.project?.tables.length ?? 0;
      const choices = sheets.map((s) => (s.ticked ? s.choices : null));
      showProject(await call("import", { choices, path }), before);
      const rows = ticked.reduce((sum, s) => sum + s.preview.row_count, 0);
      toast(`Imported ${rows} rows.`);
    } finally {
      importButton.disabled = false;
    }
  });

  app.replaceChildren(
    h(
      "div",
      { className: "preview" },
      h("h1", {}, "Does this look right?"),
      h(
        "p",
        { className: "muted" },
        "“Make its own list” is for names that repeat, such as customers: each is saved once, and you pick it instead of typing it again. “Link to” uses another sheet as that list.",
      ),
      ...sheets.flatMap((sheet) => drawSheet(sheet, previews)),
      h(
        "div",
        { className: "row foot" },
        importButton,
        h(
          "button",
          {
            onclick: () =>
              state.project ? showProject(state.project) : showStart(),
          },
          "Cancel",
        ),
      ),
    ),
  );
}

function drawSheet(sheet, previews) {
  const { preview, choices } = sheet;
  const heading = (column, choice) =>
    h(
      "th",
      {},
      h("input", {
        value: choice.label,
        "aria-label": "Column name",
        oninput: (e) => {
          choice.label = e.target.value;
        },
      }),
      h("div", { className: "muted" }, TYPE_WORDS[column.type]),
      column.can_own_list
        ? h(
            "label",
            { className: "own" },
            h("input", {
              type: "checkbox",
              checked: choice.own_list,
              onchange: (e) => {
                choice.own_list = e.target.checked;
              },
            }),
            column.link === null
              ? "Make its own list"
              : `Link to “${previews[column.link].list_name}”`,
          )
        : null,
    );

  const table = h(
    "div",
    { className: "scroll" },
    h(
      "table",
      {},
      h(
        "thead",
        {},
        h(
          "tr",
          {},
          ...preview.columns.map((c, i) => heading(c, choices.columns[i])),
        ),
      ),
      h(
        "tbody",
        {},
        ...preview.sample.map((row) =>
          h(
            "tr",
            {},
            ...row.map((text, i) =>
              h(
                "td",
                {
                  className: NUMERIC.includes(preview.columns[i].type)
                    ? "number"
                    : "",
                },
                text,
              ),
            ),
          ),
        ),
      ),
    ),
  );
  return [
    h(
      "div",
      { className: "row" },
      previews.length > 1
        ? h("input", {
            type: "checkbox",
            checked: true,
            "aria-label": `Import ${preview.list_name}`,
            onchange: (e) => {
              sheet.ticked = e.target.checked;
              table.hidden = !sheet.ticked;
            },
          })
        : null,
      h("input", {
        className: "name",
        value: choices.list_name,
        "aria-label": "Name of this list",
        oninput: (e) => {
          choices.list_name = e.target.value;
        },
      }),
      h(
        "span",
        { className: "muted" },
        `${preview.row_count} rows, first ${preview.sample.length} shown`,
      ),
    ),
    table,
  ];
}

// Lists -------------------------------------------------------------------

function showProject(project, index = 0) {
  state.project = project;
  const table = project.tables[index] ?? project.tables[0];
  if (table) return showTable(table);
  state.table = null;
  app.replaceChildren(
    h(
      "div",
      { className: "workspace" },
      sidebar(),
      h(
        "div",
        { className: "empty" },
        h(
          "p",
          {},
          "This file has no lists yet. Import a spreadsheet to start.",
        ),
      ),
    ),
  );
}

function sidebar() {
  return h(
    "nav",
    {},
    h("strong", {}, state.project.name),
    ...state.project.tables.map((table) => {
      const button = h(
        "button",
        { onclick: () => showTable(table) },
        table.label || table.name,
      );
      if (table.id === state.table?.id)
        button.setAttribute("aria-current", "page");
      return button;
    }),
    h(
      "div",
      { className: "foot" },
      h("button", { onclick: chooseSheet }, "Import spreadsheet"),
      h(
        "button",
        {
          onclick: guard(async () => {
            await call("close");
            state.project = state.table = null;
            showStart();
          }),
        },
        "Close file",
      ),
    ),
  );
}

function showTable(table) {
  Object.assign(state, { table, search: "", offset: 0 });
  state.selected.clear();
  app.replaceChildren(
    h(
      "div",
      { className: "workspace" },
      sidebar(),
      h(
        "div",
        { className: "content" },
        h(
          "div",
          { className: "row" },
          h("h1", { className: "grow" }, table.label || table.name),
          h("input", {
            className: "search",
            type: "search",
            placeholder: "Search",
            "aria-label": "Search",
            oninput: (e) => {
              state.search = e.target.value;
              state.offset = 0;
              refresh();
            },
          }),
          h("button", { onclick: undoLast }, "Undo"),
          h("button", { className: "main", onclick: showAdd }, "Add"),
        ),
        h("div", { id: "actions", className: "row" }),
        h("div", { id: "grid", className: "scroll" }),
        h("div", { id: "pages", className: "row" }),
      ),
    ),
  );
  refresh();
}

let latest = 0;
const refresh = guard(async () => {
  const ticket = ++latest;
  const { table, search } = state;
  const page = await call("records", {
    table: table.id,
    search,
    limit: PAGE,
    offset: state.offset,
  });
  // A slower answer to an older question must not replace a newer one.
  if (ticket !== latest || !document.getElementById("grid")) return;
  if (page.records.length === 0 && state.offset > 0) {
    state.offset = Math.max(0, state.offset - PAGE);
    return refresh();
  }
  drawGrid(table, page);
  drawActions();
});

function drawGrid(table, page) {
  document
    .getElementById("grid")
    .replaceChildren(
      h(
        "table",
        {},
        h(
          "thead",
          {},
          h(
            "tr",
            {},
            h("th", { className: "check" }),
            ...table.columns.map((c) => h("th", {}, c.label || c.name)),
          ),
        ),
        h("tbody", {}, ...page.records.map((record) => drawRow(table, record))),
      ),
      ...(page.total
        ? []
        : [
            h(
              "p",
              { className: "empty muted" },
              state.search ? "Nothing found." : "Nothing here yet.",
            ),
          ]),
    );

  const end = state.offset + page.records.length;
  const move = (by) => () => {
    state.offset += by;
    refresh();
  };
  document
    .getElementById("pages")
    .replaceChildren(
      h(
        "span",
        { className: "muted grow" },
        page.total ? `${state.offset + 1}–${end} of ${page.total}` : "",
      ),
      h(
        "button",
        { disabled: state.offset === 0, onclick: move(-PAGE) },
        "Previous",
      ),
      h("button", { disabled: end >= page.total, onclick: move(PAGE) }, "Next"),
    );
}

function drawRow(table, record) {
  const row = h("tr", {});
  const check = h("input", {
    type: "checkbox",
    checked: state.selected.has(record.id),
    "aria-label": "Select",
    onchange: () => {
      if (check.checked)
        state.selected.set(record.id, recordName(table, record));
      else state.selected.delete(record.id);
      row.classList.toggle("selected", check.checked);
      drawActions();
    },
  });
  row.classList.toggle("selected", check.checked);
  row.append(
    h("td", { className: "check" }, check),
    ...table.columns.map((column) =>
      h(
        "td",
        { className: NUMERIC.includes(column.type) ? "number" : column.type },
        editor(
          column,
          record.values[column.id],
          record.labels[column.id],
          async (value) => {
            await call("update", {
              table: table.id,
              id: record.id,
              values: { [column.id]: value },
            });
            record.values[column.id] = value;
            if (check.checked)
              state.selected.set(record.id, recordName(table, record));
          },
        ),
      ),
    ),
  );
  return row;
}

function recordName(table, record) {
  const column = table.columns[0];
  return (
    record.labels[column.id] ||
    format(column, record.values[column.id]) ||
    "(empty)"
  );
}

function drawActions() {
  const count = state.selected.size;
  document.getElementById("actions").replaceChildren(
    ...(count === 0
      ? []
      : [
          h("span", { className: "muted" }, `${count} selected`),
          h("button", { disabled: count < 2, onclick: showCombine }, "Combine"),
          h("button", { onclick: deleteSelected }, "Delete"),
          h(
            "button",
            {
              onclick: () => {
                state.selected.clear();
                refresh();
              },
            },
            "Clear selection",
          ),
        ]),
  );
}

const undoLast = guard(async () => {
  await call("undo");
  state.selected.clear();
  await refresh();
  toast("Undone.");
});

const deleteSelected = guard(async () => {
  let deleted = 0;
  try {
    for (const id of [...state.selected.keys()]) {
      await call("delete", { table: state.table.id, id });
      state.selected.delete(id);
      deleted += 1;
    }
    toast(`Deleted ${deleted}.`, { undo: deleted === 1 });
  } finally {
    await refresh();
  }
});

// Dialogs -----------------------------------------------------------------

function showDialog(title, body, action, submit) {
  const dialog = h("dialog", { onclose: () => dialog.remove() });
  const form = h(
    "form",
    {},
    h("h1", {}, title),
    ...body,
    h(
      "div",
      { className: "row" },
      h("button", { type: "button", onclick: () => dialog.close() }, "Cancel"),
      h("button", { className: "main" }, action),
    ),
  );
  form.onsubmit = (event) => {
    event.preventDefault();
    // Let a field that is still being edited save its value first.
    document.activeElement?.blur();
    submitting();
  };
  const submitting = async () => {
    try {
      await submit();
      dialog.close();
    } catch (error) {
      // Dialogs cover the toast, so the message goes inside.
      form.querySelector("[role=alert]")?.remove();
      form.lastChild.before(
        h("p", { role: "alert" }, String(error?.message ?? error)),
      );
    }
  };
  dialog.append(form);
  document.body.append(dialog);
  dialog.showModal();
}

function showAdd() {
  const { table } = state;
  const values = {};
  const fields = table.columns.map((column) => {
    const field = editor(
      column,
      column.default ?? null,
      null,
      async (value) => {
        values[column.id] = value;
      },
    );
    const label =
      (column.label || column.name) + (column.required ? " (needed)" : "");
    return h("label", {}, label, field);
  });
  showDialog(`Add to ${table.label || table.name}`, fields, "Add", async () => {
    await call("insert", { table: table.id, values });
    const { total } = await call("records", {
      table: table.id,
      search: state.search,
      limit: 1,
    });
    state.offset = Math.max(0, Math.floor((total - 1) / PAGE) * PAGE);
    await refresh();
    toast("Added.", { undo: true });
  });
}

function showCombine() {
  const { table } = state;
  const entries = [...state.selected];
  let keep = entries[0][0];
  const body = [
    h(
      "p",
      {},
      "Which one do you want to keep? Everything linked to the others moves to it, and the others are removed.",
    ),
    ...entries.map(([id, name]) =>
      h(
        "label",
        { className: "choice" },
        h("input", {
          type: "radio",
          name: "keep",
          checked: id === keep,
          onchange: () => {
            keep = id;
          },
        }),
        name,
      ),
    ),
  ];
  showDialog("Combine", body, "Combine", async () => {
    await call("combine", {
      table: table.id,
      id: keep,
      others: entries.map(([id]) => id).filter((id) => id !== keep),
    });
    state.selected.clear();
    await refresh();
    toast(`Combined ${entries.length} into one.`, { undo: true });
  });
}

// Cells -------------------------------------------------------------------

function format(column, value) {
  if (value === null || value === undefined) return "";
  if (column.type === "money") return (value / 100).toFixed(2);
  return String(value);
}

/** Read what the user typed. Throws if it does not suit the column. */
function parse(column, text) {
  const trimmed = text.trim();
  if (trimmed === "") return null;
  const name = column.label || column.name;
  if (column.type === "integer") {
    const value = Number(trimmed);
    if (!/^-?\d+$/.test(trimmed) || !Number.isSafeInteger(value))
      throw new Error(`${name} needs a whole number.`);
    return value;
  }
  if (column.type === "real") {
    if (!/^-?\d+([.,]\d+)?$/.test(trimmed))
      throw new Error(`${name} needs a number, such as 1.5.`);
    return Number(trimmed.replace(",", "."));
  }
  if (column.type === "money") {
    const match = /^(-?)(\d{1,12})(?:[.,](\d{1,2}))?$/.exec(trimmed);
    if (!match) throw new Error(`${name} needs an amount, such as 2.50.`);
    const cents =
      Number(match[2]) * 100 + Number((match[3] ?? "").padEnd(2, "0"));
    return match[1] ? -cents : cents;
  }
  return text;
}

/** An input for one cell. `commit` stores a value and throws if it cannot. */
function editor(column, value, label, commit) {
  if (column.type === "link") return linkEditor(column, value, label, commit);
  let current = value ?? null;
  const name = column.label || column.name;
  const save = async (next, reset) => {
    if (next === current) return;
    try {
      await commit(next);
      current = next;
    } catch (error) {
      reset();
      throw error;
    }
  };

  if (column.type === "bool") {
    const box = h("input", {
      type: "checkbox",
      checked: current === true,
      "aria-label": name,
    });
    box.onchange = guard(() =>
      save(box.checked, () => {
        box.checked = current === true;
      }),
    );
    return box;
  }

  const input =
    column.type === "choice"
      ? h(
          "select",
          { "aria-label": name },
          h("option", { value: "" }, ""),
          ...column.choices.map((choice) =>
            h("option", { value: choice }, choice),
          ),
        )
      : h("input", {
          type: column.type === "date" ? "date" : "text",
          "aria-label": name,
        });
  if (NUMERIC.includes(column.type)) input.inputMode = "decimal";
  const show = () => {
    input.value = format(column, current);
  };
  show();
  input.oninput = () => input.setCustomValidity("");
  input.onchange = guard(async () => {
    let next;
    try {
      next = parse(column, input.value);
    } catch (error) {
      if (input.form) {
        // In a dialog, keep what was typed and block submitting until fixed.
        input.setCustomValidity(error.message);
        input.reportValidity();
        return;
      }
      show();
      throw error;
    }
    await save(next, show);
    show();
  });
  return input;
}

function linkEditor(column, value, label, commit) {
  let current = { id: value ?? null, label: label ?? "" };
  let options = [];
  let active = 0;
  let ticket = 0;
  const list = h("ul", { className: "options", hidden: true });
  const input = h("input", {
    value: current.label,
    autocomplete: "off",
    "aria-label": column.label || column.name,
  });

  const hide = () => {
    ticket += 1;
    list.hidden = true;
  };
  const set = async (next) => {
    const previous = current;
    current = next;
    input.value = next.label;
    hide();
    try {
      await commit(next.id);
    } catch (error) {
      current = previous;
      input.value = previous.label;
      throw error;
    }
  };
  const choose = guard(async (option) => {
    if (option.id === null) {
      // Show the name at once; typing has finished.
      const target = state.project.tables.find(
        (table) => table.id === column.target,
      );
      const added = await call("insert", {
        table: target.id,
        values: { [target.columns[0].id]: option.label },
      });
      option = { id: added.id, label: option.label };
    }
    await set(option);
  });
  const draw = () => {
    list.replaceChildren(
      ...options.map((option, index) =>
        h(
          "li",
          {
            className: index === active ? "active" : "",
            // Keep the focus, so the click counts before the field closes.
            onmousedown: (event) => {
              event.preventDefault();
              choose(option);
            },
          },
          option.id === null
            ? `Add “${option.label}”`
            : option.label || "(empty)",
        ),
      ),
    );
    const box = input.getBoundingClientRect();
    list.style.left = `${box.left}px`;
    list.style.top = `${box.bottom}px`;
    list.style.minWidth = `${box.width}px`;
    list.hidden = options.length === 0;
  };
  const suggest = guard(async (text) => {
    const mine = ++ticket;
    const found = await call("link_options", {
      table: column.target,
      search: text,
      limit: 8,
    });
    if (mine !== ticket || document.activeElement !== input) return;
    const typed = text.trim();
    options = found;
    if (typed && !found.some((option) => option.label === typed))
      options.push({ id: null, label: typed });
    active = 0;
    draw();
  });

  input.onfocus = () => {
    input.select();
    suggest("");
  };
  input.oninput = () => suggest(input.value);
  input.onkeydown = (event) => {
    if (list.hidden) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      active =
        (active + (event.key === "ArrowDown" ? 1 : options.length - 1)) %
        options.length;
      draw();
    } else if (event.key === "Enter" && input.value.trim() !== "") {
      choose(options[active]);
    } else if (event.key === "Escape") {
      input.value = current.label;
      hide();
    } else {
      return;
    }
    event.preventDefault();
  };
  input.onblur = guard(async () => {
    hide();
    if (input.value.trim() === "" && current.id !== null)
      await set({ id: null, label: "" });
    else input.value = current.label;
  });
  return h("div", {}, input, list);
}

// Window ------------------------------------------------------------------

document.addEventListener("keydown", (event) => {
  const typing = event.target.matches(
    "input:not([type=checkbox], [type=radio]), select",
  );
  if (
    (event.metaKey || event.ctrlKey) &&
    !event.shiftKey &&
    event.key === "z" &&
    !typing &&
    state.table
  ) {
    event.preventDefault();
    undoLast();
  }
});

window.__TAURI__.webview.getCurrentWebview().onDragDropEvent(({ payload }) => {
  document.body.classList.toggle(
    "dragging",
    payload.type === "enter" || payload.type === "over",
  );
  if (payload.type === "drop" && payload.paths[0])
    guard(openPath)(payload.paths[0]);
});

showStart();
