"use strict";

// Choosing a spreadsheet and checking it before the import.

function showStart() {
  app.replaceChildren(
    h(
      "div",
      { className: "start" },
      h("h1", {}, "Turn spreadsheet(s) into a database"),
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
