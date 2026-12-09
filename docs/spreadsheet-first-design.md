# Design: start from a spreadsheet

Someone who has never heard the word "database" drops in a spreadsheet and gets
linked lists they can edit, without help. Small shop owners test it first.

## Decided with the user

- SQLite inside one `.tybx` file.
- The main way in is a spreadsheet: drop the file, check the preview, import.
- Import never asks whether similar names are the same person. Rows come in as
  they were; different spellings stay separate.
- Typing in a linked field suggests existing names.
- **Combine** merges chosen records, moves everything linked to them, and can be
  undone.

Not in this version: templates, blank canvas, automatic duplicate finding, AI,
forms, reports.

## Approaches considered

| Start with               | Trade-off                                           |
| ------------------------ | --------------------------------------------------- |
| **Spreadsheet (chosen)** | uses data people already have; messy files are hard |
| Template                 | easy to build; may not fit                          |
| Blank canvas             | most freedom; users must know what to build         |

## Implementation choices

- **Links** are a `link` column type holding the target record's id, backed by a
  SQLite foreign key. A record that is still linked to cannot be deleted.
- **Money** is a `money` column type stored as integer cents, shown as `2.50`.
- **Format version 2**, because older builds cannot read these types. Version 1
  files still open and are upgraded on the next schema change.
- **Undo** restores the previous contents of every row an edit touched. It lasts
  while the file is open and is cleared by a schema change.
- **Import** lives in its own crate so the core keeps its four dependencies.
  Schema and rows are written in one transaction.
- **Import does not guess.** A column becomes a number or date only if every
  value reads one way; otherwise (`1.234`, `03/04/2026`, `0151...`) it stays text.
- **The app** is Tauri 2 with plain HTML, CSS and JavaScript: no bundler.
