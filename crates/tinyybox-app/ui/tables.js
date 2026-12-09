"use strict";

// The sidebar and the grid of records.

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
      relationsButton(),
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

function relationsButton() {
  const button = h("button", { onclick: showRelations }, "Relationships");
  if (!state.table) button.setAttribute("aria-current", "page");
  return button;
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

let latestRequest = 0;
const refresh = guard(async () => {
  const ticket = ++latestRequest;
  const { table, search } = state;
  const page = await call("records", {
    table: table.id,
    search,
    limit: PAGE,
    offset: state.offset,
  });
  // A slower answer to an older question must not replace a newer one.
  if (ticket !== latestRequest || !document.getElementById("grid")) return;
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
