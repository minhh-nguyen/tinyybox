"use strict";

// Showing and editing one value.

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
