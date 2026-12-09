# File format and safety rules

A `.tybx` project is a SQLite 3 database. There are no sidecar files: with the
default `DELETE` journal mode, the database is one file at rest, and it is left
consistent on close.

## Header

| Field                   | Value                         |
| ----------------------- | ----------------------------- |
| `PRAGMA application_id` | `0x54594258` (`TYBX`)         |
| `PRAGMA user_version`   | format version, currently `2` |

The application id is checked on open. A file with a different value is never
modified, so pointing the app at an unrelated SQLite database is safe. A
`user_version` newer than the running build is refused rather than guessed at.

## Metadata tables

```sql
CREATE TABLE _tybx_meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE _tybx_objects (
  id         TEXT PRIMARY KEY,
  kind       TEXT NOT NULL,          -- 'table' today; forms/queries later
  name       TEXT NOT NULL,
  position   INTEGER NOT NULL,       -- display order
  definition TEXT NOT NULL,          -- JSON TableDef
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE (kind, name)
);
```

`_tybx_meta` keys: `app_name`, `format_version`, `created_at`, `updated_at`.

The JSON definitions are canonical. The physical tables are derived from them;
nothing is stored only in the physical schema. `tybx verify` reports any
difference, including tables added by another tool.

## Physical tables

Each logical table `products` becomes `t_products`:

```sql
CREATE TABLE "t_products" (
  "id" INTEGER PRIMARY KEY,
  "name" TEXT NOT NULL,
  "price_cents" INTEGER NOT NULL DEFAULT 0,
  "unit" TEXT DEFAULT 'piece' CHECK ("unit" IN ('piece', 'kg', 'box')),
  "in_stock" INTEGER DEFAULT 1,
  "added_on" TEXT
);
```

- Underscore-prefixed names are reserved for metadata, so user tables can never
  collide with `_tybx_*`.
- Every table has an integer primary key `id` that the UI uses to address rows.
  User definitions may not declare a column named `id`.
- Column order in the file is not significant. Definition order drives display
  order and is stored in the JSON, so reordering columns never rebuilds a table.
- SQLite's declared types are advisory; the engine still writes the logical type
  (`TEXT`, `INTEGER`, `REAL`) so the file is readable in other tools.

### Type mapping

| Logical    | Declared  | Stored as                                           |
| ---------- | --------- | --------------------------------------------------- |
| `text`     | `TEXT`    | text                                                |
| `integer`  | `INTEGER` | integer                                             |
| `real`     | `REAL`    | real                                                |
| `date`     | `TEXT`    | `YYYY-MM-DD`                                        |
| `datetime` | `TEXT`    | ISO-8601                                            |
| `bool`     | `INTEGER` | `0` / `1`                                           |
| `choice`   | `TEXT`    | text, plus a `CHECK (... IN (...))`                 |
| `money`    | `INTEGER` | cents, so `2.50` is `250`                           |
| `link`     | `INTEGER` | `id` of a record, plus `REFERENCES t_target ("id")` |

Use `money` for amounts; `real` is floating point and should not be used for
accounting totals.

A `link` column names its target table by stable id in the definition's `target`
field. A record that others link to cannot be deleted. Combining records moves
those links to the one kept and deletes the rest, in one transaction.

## Migration planning

Planning is read-only and produces an ordered list of operations. Old and new
definitions are paired by stable `id` first, then by physical name, so a
hand-edited id does not look like drop-and-create.

Cheap operations:

- create table
- add column (unless it is `NOT NULL` without a default)
- rename column
- rename table

Everything else rebuilds the table:

1. `DROP TABLE IF EXISTS t_x__new`
2. `CREATE TABLE t_x__new (...)` with the new definition
3. `INSERT INTO t_x__new (...) SELECT ... FROM t_x`
4. `DROP TABLE t_x`
5. `ALTER TABLE t_x__new RENAME TO t_x`

The double underscore is impossible in user names, so the temporary table cannot
collide with real data. A table rename, when needed, runs before the rebuild so
the copy reads from the final name.

### Linking columns

Connecting a column to another list replaces each of its values by the `id` of
the record with an equal value there, adding records for values not found, and
then rebuilds the table with a `link` column. It is destructive, so it is gated
and backed up.

It is refused if the values have nothing in common, or if a value appears more
than once in the list linked to.

### Pre-flight data checks

A rebuild is refused, before anything is written, if:

- a column becomes `required` and existing rows contain `NULL` there;
- a column becomes a `choice` (or its list changes) and existing values fall
  outside the new list;
- a new required column has no default and the table already has rows;
- a column that contains values becomes or stops being a `link`, or links to a
  different table;
- a column that contains values changes between `money` and a type other than
  `integer`.

Type changes are treated as destructive because SQLite applies type affinity:
`250` inserted into a `REAL` column becomes `250.0`. That is usually what the
user wants, but it is a reinterpretation of their data and needs consent.

### Transactions

All operations for one apply run in a single `BEGIN IMMEDIATE` transaction. A
failure rolls back to the exact previous state. Foreign key enforcement is off
during an apply, because a rebuild briefly drops a table others link to; every
link is checked before commit. As elsewhere, the metadata JSON is updated in
the same transaction, so definitions and physical schema cannot diverge.

## Backups

Before changing a project that already has tables, the engine runs:

```sql
VACUUM INTO 'shop.backup-<unix-seconds>.tybx';
```

`VACUUM INTO` writes a complete, internally consistent copy in one statement and
does not require the source to be idle. The backup is a normal `.tybx` file and
can be opened directly.

Backups are not pruned yet; retention will be added with the desktop shell.

## Verification

`tybx verify` compares `pragma table_info` for every defined table against the
stored definition: names, declared types, `NOT NULL`, defaults and links. It
reports links to missing records. It also
reports physical `t_*` tables that have no definition.

Limitations: SQLite does not expose `CHECK` constraints through `pragma table_info`,
so choice lists are not compared. There are no indexes or unique constraints yet.

## Known limitations

- No unique constraints or indexes.
- `REAL` is floating point; use `money` for amounts.
- No backup pruning.
- Renaming two tables in a cycle (`a -> b`, `b -> a`) is refused; do it in two
  applies.
- Version 2 added `money` and `link`. Version 1 files open as they are and become
  version 2 at the next apply.
