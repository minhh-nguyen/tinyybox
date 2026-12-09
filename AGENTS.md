# AGENTS.md

Repository-specific guidance for coding agents. Read this before changing code.
Global lessons live in `~/.agents/AGENTS.md`; do not duplicate them here.

## What this project is

tinyybox is a lightweight, no-code database builder for small shops and solo
businesses. It support mainly for `OLTP` workload.
Users will drag and drop tables, forms, queries and reports, and get
a single `.tybx` file they own. It is written in Rust. The current milestone is a
desktop app that starts from a spreadsheet (`docs/spreadsheet-first-design.md`).

Two things drive every design decision:

1. **One file, forever.** A project is one SQLite file with no sidecars and no
   server. Copying, emailing or backing it up must never require a second file.
2. **The schema is the product.** Table and column definitions are stored as
   data. The physical SQLite schema is derived from them, never the reverse.

## Commands

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --all
cargo build --release
```

The CLI binary is `tybx` (`cargo run -p tinyybox-cli -- ...`).

Never commit, push or rewrite history unless the user asks.

## Architecture

```
crates/tinyybox-core/
  types.rs      Project / TableDef / ColumnDef / Literal, validation
  sql.rs        identifier quoting, literals, DDL, rebuild statements
  diff.rs       read-only planning: stored schema -> ordered Op list
  link.rs       read-only planning: connect a column to another table
  migrate.rs    executes a Plan inside one transaction
  verify.rs     physical schema vs. stored definitions
  store.rs      open/create, metadata, apply, backups, row reads
  records.rs    row edits, search, combine, undo
crates/tinyybox-cli/
  main.rs       clap front end; no schema logic of its own
crates/tinyybox-import/
  read.rs       Excel / OpenDocument / CSV -> cells
  detect.rs     column types; anything ambiguous stays text
  build.rs      cells + user choices -> Project + records
crates/tinyybox-app/
  lib.rs        Session: every command the UI can call, no window needed
  main.rs       Tauri shell
  ui/           plain HTML, CSS and JavaScript, one file per screen; no bundler
```

`Store::plan` is read-only. `Store::apply` (or `apply_with_records`, which also
fills new tables) is the only schema write path: it validates,
plans, gates destructive work, optionally backs up, and commits DDL plus metadata
in a single transaction. The UI must call the same two methods; it must never
issue DDL itself.

## Invariants — do not break these

1. **One file at rest.** Keep `journal_mode = DELETE` and `synchronous = FULL`.
   WAL would create `-wal`/`-shm` files that users lose or separate. Changing
   this requires a design discussion and a format-version bump.
2. **Never touch a file we did not create.** `PRAGMA application_id` is `0x54594258`
   (`TYBX`). Keep the check in `Store::open` before any write.
3. **Definitions are canonical.** Every physical table must be reconstructible
   from `_tybx_objects`. If you add DDL, add the definition field that drives it
   and make `verify` compare it.
4. **All DDL goes through planning.** No ad-hoc `ALTER`/`CREATE` calls outside
   `diff.rs`, `link.rs` and `migrate.rs`. Adding an operation means touching all of: `Op`,
   `Op::summary`, `Op::is_destructive`, `diff::plan`, `migrate::execute`, and
   tests.
5. **Stable ids.** `TableDef::id` and `ColumnDef::id` are referenced by future
   forms and reports. Never derive identity from a name; pair old and new by id
   first, name second (see `TableDef::matching_column`).
6. **Destructive changes are opt-in.** Dropping tables/columns and changing
   types must set `destructive` in the plan, be refused without
   `allow_destructive`, and be backed up first. SQLite type affinity can
   reinterpret values (`250` in a `REAL` column becomes `250.0`), so type
   changes are data changes, not cosmetics.
7. **Refuse before writing.** Data pre-checks (NULLs when tightening `NOT NULL`,
   values outside new choice lists, required columns without defaults on
   populated tables) belong in `diff::plan`. A refusal must leave the file
   byte-identical; tests assert this with `verify` plus the stored definitions.
8. **One transaction per apply.** DDL and the `_tybx_objects` update commit
   together. Never split them, or the file can end up with definitions that do
   not match reality.
9. **Backups use `VACUUM INTO`.** Do not `std::fs::copy` a live database. Skip
   the backup only when there is no data yet; never silently skip it for a
   destructive change.
10. **User identifiers are constrained.** Lowercase snake case, start with a
    letter, no `__`, no `sqlite_` prefix, no leading `_` (reserved for
    `_tybx_*`). Column `id` is reserved for the row identity. Column ids are
    unique across the project. Keep these checks in `Project::validate`.
11. **Temporary tables use the `__new` suffix.** User names cannot contain `__`,
    so this cannot collide. Copy `id` on every rebuild.
12. **Money is integer cents.** Do not introduce a floating-point money type;
    `real` is for measurements, not accounting.
13. **Core stays UI-free.** `tinyybox-core` may depend only on `rusqlite`
    (`bundled`), `serde`, `serde_json` and `thiserror`. No Tauri, no async
    runtime, no logging framework, no filesystem abstractions. The future
    desktop shell depends on the core, not the other way around.

## Coding conventions

### Rust

- Edition 2021, MSRV 1.85, rustfmt defaults. Do not add a `rustfmt.toml` without
  asking.
- Clippy must stay clean with `-D warnings`. Avoid `#[allow(...)]`; when one is
  truly needed, add a comment explaining why.
- The library never panics on user input: no `unwrap`, `expect`, `panic!`,
  indexing or arithmetic that can overflow on untrusted values. `expect` is
  acceptable only in tests.
- Errors: `thiserror` in the core, `anyhow` in the CLI. Add a variant to
  `error::Error` rather than stringifying a new failure mode; callers must be
  able to distinguish "invalid definition", "destructive plan", "not our file",
  "unsupported format" and "drift".
- Keep public items documented with `///`, explaining the contract. Comments
  explain _why_; the code shows _what_.

### SQL

- Every identifier goes through `sql::quote_ident`; every constant through
  `sql::literal_sql`. Never `format!` an identifier or a string literal directly
  into a statement.
- Build schema statements in `sql.rs`. `diff.rs` decides _what_ to do;
  `sql.rs` decides _how_; `migrate.rs` only executes.
- Prefer `execute_batch` for DDL and `execute` with `params!` for values.
- When generating a rebuild, map columns with `TableDef::matching_column`, copy
  only columns the new definition still has, and give new columns their default
  or `NULL`.
- Any change to generated DDL needs a matching `verify::check` update and a test.

### Data model

- JSON field names are part of the public format: keep `type`, `required`,
  `default`, `choices`, `format`, `name`, `label`, `id`. Changing them is a
  format change.
- `label` is display text; `name` is the physical SQL name. Never conflate them
  in logic.
- Dates and datetimes are ISO text, booleans are `0`/`1`. Keep it that way so
  the file stays readable in any SQLite browser.
- New column types require: `ColumnType` variant, `sql_type`, `as_str`,
  serde name, default validation, `verify` compatibility, docs, and tests.

### Testing

- Every migration path gets an integration test in
  `crates/tinyybox-core/tests/migrations.rs`:
  - the happy path preserves rows and ids;
  - the refusal path leaves the file unchanged (`verify` clean, definitions
    unchanged);
  - the destructive gate refuses without `allow_destructive`.
- Use `tempfile::TempDir`. Set `backup: false` in tests unless the test is about
  backups; backup tests must reopen the backup and assert its old schema and
  data.
- Exercise the public `Store` API. Use `store.connection()` only to seed fixture
  rows or simulate tampering, never to implement the behavior under test.
- Integration tests must not depend on wall-clock time, locale or row ordering
  without an explicit `ORDER BY`.
- A bug fix starts with a failing test.

### CLI

- The CLI is a thin shell: parse, load, call `Store`, print. No schema logic.
- Exit code `1` on any failure, including drift found by `verify`. Errors go to
  stderr; machine-readable output (`--json`) goes to stdout and stays stable.
- Keep `tybx apply --dry-run` and `tybx plan` as the way users inspect changes;
  both must be read-only.
- New commands must not bypass `plan`/`apply` or write to `_tybx_objects`
  directly.

### Documentation

- `README.md` is the user-facing overview; `docs/storage-format.md` is the
  normative file-format and safety description. Update both when behavior or
  the format changes.
- Keep `examples/corner-shop.json` valid; the README quick start runs it.

## Recipes

### Add a new column type

1. Add the variant to `ColumnType` and its serde name.
2. Add `sql_type` and `as_str` mappings.
3. Add default validation in `default_matches`.
4. Check `verify` compares the declared type correctly.
5. Add a default-fitting test and a migration test.
6. Document the stored representation in `docs/storage-format.md`.

### Add a schema operation

1. Add the `Op` variant and its `summary` / `is_destructive`.
2. Decide in `diff::plan` when it is produced, and add any pre-checks there.
3. Generate SQL in `sql.rs`.
4. Execute in `migrate.rs`.
5. Test success, refusal and, if destructive, the gate.

### Change the on-disk format

1. Bump `FORMAT_VERSION` and `PRAGMA user_version`.
2. Keep `Store::open` refusing newer versions.
3. Ship an upgrade path for older files; never guess at unknown layouts.
4. Update `docs/storage-format.md`.

## Review checklist

- [ ] `cargo fmt --all --check`, `clippy -D warnings`, `cargo test --all` pass.
- [ ] No identifiers or literals interpolated outside `sql.rs`.
- [ ] A failed plan or apply leaves the file unchanged.
- [ ] Destructive work is gated and backed up.
- [ ] Definitions and physical schema stay in sync; `verify` covers new DDL.
- [ ] Public behavior changes are reflected in README or `docs/storage-format.md`.
- [ ] Core dependencies unchanged, or the addition is justified against rule 13.
