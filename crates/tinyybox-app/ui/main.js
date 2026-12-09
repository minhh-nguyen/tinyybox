"use strict";

// Window events and start-up. Loaded last.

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
