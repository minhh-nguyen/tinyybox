"use strict";

// Dialogs for adding and combining records.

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
