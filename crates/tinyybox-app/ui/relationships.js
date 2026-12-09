"use strict";

// Connecting lists by dragging.

/** Every list as a card. Drag from one column to another to connect them. */
function showRelations() {
  state.table = null;
  const { tables } = state.project;
  const lines = svg("svg", { "aria-hidden": "true" });
  const cards = new Map();
  const columns = new Map();
  let selectedColumn = null; // the column being dragged from, or clicked first

  const mark = (id) => {
    selectedColumn = id;
    for (const [key, button] of columns)
      button.setAttribute("aria-pressed", key === id);
  };
  const finish = (id) => {
    const from = selectedColumn;
    mark(null);
    if (id !== from) connect(from, id);
  };

  const columnButton = (column) => {
    const target = tables.find((table) => table.id === column.target);
    const button = h(
      "button",
      { disabled: !["text", "integer"].includes(column.type) },
      h("span", { className: "grow" }, labelOf(column)),
      h(
        "span",
        { className: "muted" },
        target ? `→ ${labelOf(target)}` : TYPE_WORDS[column.type],
      ),
    );
    button.dataset.column = column.id;
    button.onclick = () => (selectedColumn ? finish(column.id) : mark(column.id));
    button.onpointerdown = (down) => drag(down, button);
    columns.set(column.id, button);
    return button;
  };

  const drag = (down, button) => {
    const line = svg("path", { class: "new" });
    let moved = false;
    const listening = new AbortController();
    const { signal } = listening;
    const move = (event) => {
      if (Math.hypot(event.clientX - down.clientX, event.clientY - down.clientY) < 5)
        return;
      moved = true;
      mark(button.dataset.column);
      lines.append(line);
      const box = lines.getBoundingClientRect();
      const point = (e) => `${e.clientX - box.left} ${e.clientY - box.top}`;
      line.setAttribute("d", `M ${point(down)} L ${point(event)}`);
    };
    const stop = () => {
      listening.abort();
      line.remove();
    };
    const up = (event) => {
      stop();
      if (!moved) return;
      const end = document
        .elementFromPoint(event.clientX, event.clientY)
        ?.closest("button[data-column]:enabled");
      if (end === button || !end) mark(null);
      else finish(end.dataset.column);
    };
    window.addEventListener("pointermove", move, { signal });
    window.addEventListener("pointerup", up, { signal });
    window.addEventListener("pointercancel", () => (stop(), mark(null)), { signal });
  };

  const board = h(
    "div",
    { className: "board" },
    ...tables.map((table) => {
      const card = h(
        "section",
        { className: "card" },
        h("h2", {}, labelOf(table)),
        ...table.columns.map(columnButton),
      );
      cards.set(table.id, card);
      return card;
    }),
    lines,
  );

  const drawLines = () => {
    const boardBox = board.getBoundingClientRect();
    lines.replaceChildren();
    for (const column of tables.flatMap((table) => table.columns)) {
      const card = cards.get(column.target);
      if (!card) continue;
      const columnBox = columns.get(column.id).getBoundingClientRect();
      const headerBox = card.querySelector("h2").getBoundingClientRect();
      // Leave from and arrive at the sides that face each other: 1 is right,
      // -1 is left. Cards above each other are joined on the right.
      const targetIsRight = columnBox.right <= headerBox.left;
      const stacked = Math.abs(columnBox.left - headerBox.left) < 5;
      const startSide = targetIsRight || stacked ? 1 : -1;
      const endSide = targetIsRight ? -1 : 1;
      const x1 = (startSide > 0 ? columnBox.right : columnBox.left) - boardBox.left;
      const x2 = (endSide > 0 ? headerBox.right : headerBox.left) - boardBox.left;
      const y1 = (columnBox.top + columnBox.bottom) / 2 - boardBox.top;
      const y2 = (headerBox.top + headerBox.bottom) / 2 - boardBox.top;
      const bend1 = x1 + startSide * 45;
      const bend2 = x2 + endSide * 45;
      lines.append(
        svg("path", {
          d: `M ${x1} ${y1} C ${bend1} ${y1}, ${bend2} ${y2}, ${x2} ${y2}`,
        }),
        svg("circle", { cx: x2, cy: y2, r: 5 }),
      );
    }
  };

  app.replaceChildren(
    h(
      "div",
      { className: "workspace" },
      sidebar(),
      h(
        "div",
        { className: "content" },
        h("h1", {}, "Relationships"),
        h(
          "p",
          { className: "muted" },
          "Drag a column onto the matching column of another list, such as Customer in Sales onto Name in Customers. You can also click one and then the other.",
        ),
        h("div", { className: "scroll" }, board),
      ),
    ),
  );
  new ResizeObserver(drawLines).observe(board);
}

const connect = guard(async (from, to) => {
  const plan = await call("plan_link", { column: from, key: to });
  const find = (id) => {
    const table = state.project.tables.find((t) =>
      t.columns.some((c) => c.id === id),
    );
    return [table, table.columns.find((c) => c.id === id)].map(labelOf);
  };
  const [list, column] = find(plan.column);
  const [target, key] = find(plan.key);
  const total = plan.found + plan.missing;
  showDialog(
    `Connect ${list} to ${target}?`,
    [
      h(
        "p",
        {},
        `Each “${column}” in ${list} will point to the record in ${target} with the same “${key}”.`,
      ),
      h(
        "p",
        {},
        `${plan.found} of ${total} names were found.` +
          (plan.missing ? ` The other ${plan.missing} will be added to ${target}.` : ""),
      ),
      h(
        "p",
        { className: "muted" },
        "Undo does not cover this. A backup copy is saved next to your file first.",
      ),
    ],
    "Connect",
    async () => {
      state.project = await call("link", {
        column: plan.column,
        key: plan.key,
      });
      showRelations();
      toast(`Connected ${list} to ${target}.`);
    },
  );
});
