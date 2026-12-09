# tinyybox

tinyybox is a small desktop app that turns a spreadsheet into a database, without writing code. Everything is saved in a single file you own. Written in Rust.

Status: early development, not yet ready for important data.

## Why another database tool

Small shops and solo businesses usually start in a spreadsheet, then outgrow it: the same customer is spelled three ways, and copying the file is the only backup. Full database tools solve that but ask the user to think in tables, keys and SQL.

tinyybox aims at the gap in between, with four rules:

1. **One file.** A project is a single `.tybx` file. Copy it to a USB stick, email it, back it up: no server, no account.
2. **The schema is the product.** Tables, columns and links are stored as data, and the SQLite tables are derived from them.
3. **Destructive changes are explicit.** A change that deletes or reinterprets data is refused unless you allow it.
4. **The file stays open.** A `.tybx` file is an ordinary SQLite database. Any SQLite tool can read it, even without tinyybox.

## Try the app

You need Rust 1.94 or newer. On Linux, also install [Tauri's prerequisites](https://v2.tauri.app/start/prerequisites/).

```sh
cargo run -p tinyybox-app
```

Drop in a spreadsheet, for example [`examples/file-types/02-three-sheets.xlsx`](examples/file-types/02-three-sheets.xlsx), check the preview, and import it.

What works today:

- Import Excel, OpenDocument, CSV and other text files. Each sheet becomes a list; untick the ones you don't want.
- Link lists: when two sheets share names, such as customers, tinyybox suggests a link.
- Connect lists from different files: drag a column onto the matching column of another list.
- Search and edit records. Typing in a linked field suggests existing names.
- Combine duplicate records, and undo edits.

Forms, queries, reports and drag-and-drop design do not exist yet.

## Command line

`tybx` works on the same files. It creates tables from a JSON definition, such as [`examples/corner-shop.json`](examples/corner-shop.json):

```sh
cargo build -p tinyybox-cli

./target/debug/tybx init shop.tybx --name "Corner Shop"
./target/debug/tybx plan shop.tybx examples/corner-shop.json    # preview the changes
./target/debug/tybx apply shop.tybx examples/corner-shop.json
./target/debug/tybx schema shop.tybx
./target/debug/tybx rows shop.tybx products
./target/debug/tybx verify shop.tybx                            # check the file
```

`apply` refuses destructive changes without `--allow-destructive`. Before changing the tables of a project that already has some, it writes a backup next to the file, unless you pass `--no-backup`. `info`, `schema` and `rows` accept `--json`.

In a definition:

- `name` is the SQLite name, in lowercase snake case. `label` is what the user sees.
- `id` identifies a table or column, so keep it when you rename one. Column ids are unique across the whole project.
- `type` is `text`, `integer`, `real`, `date`, `datetime`, `bool`, `choice`, `money` (integer cents) or `link` (a record in the table whose id is given as `target`).

How changes are applied, and what the file contains, is described in [`docs/storage-format.md`](docs/storage-format.md).

## Roadmap

The goal is **messy Excel in, clean Excel out**.

- **Next**: find duplicate names, export to Excel, then try it with real people.
- **Then**: totals, a phone app.
- **Later**: sync between devices; templates, forms, queries and reports, drag-and-drop design; backup retention.

The reasoning is in [`docs/direction.md`](docs/direction.md).

## Development

- `crates/tinyybox-core`: the storage engine. It has no UI dependencies.
- `crates/tinyybox-import`: turns spreadsheets into lists.
- `crates/tinyybox-app`: the desktop app (Tauri 2, plain HTML, CSS and JavaScript).
- `crates/tinyybox-cli`: the `tybx` command.

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --all
```

## License

MIT. See [LICENSE](LICENSE).
