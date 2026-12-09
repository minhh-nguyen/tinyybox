//! What the desktop app can do, independent of any window.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use tinyybox_core::{ApplyOptions, Change, Op, Store, Undo, Values};
use tinyybox_import::{Choices, Sheet};

/// The open file, the sheets being previewed, and the edits to undo.
#[derive(Default)]
pub struct Session {
    store: Option<Store>,
    sheets: Vec<Sheet>,
    undo: Vec<Undo>,
}

#[derive(Deserialize)]
struct PathArgs {
    path: PathBuf,
}

#[derive(Deserialize)]
struct ImportArgs {
    /// One per sheet; `None` leaves the sheet out.
    choices: Vec<Option<Choices>>,
    /// Where to create a file when none is open.
    path: Option<PathBuf>,
}

#[derive(Deserialize)]
struct QueryArgs {
    table: String,
    #[serde(default)]
    search: String,
    limit: u32,
    #[serde(default)]
    offset: u32,
}

/// Ids of the column to turn into a link and of the column it must match.
#[derive(Deserialize)]
struct LinkArgs {
    column: String,
    key: String,
}

#[derive(Deserialize)]
struct EditArgs {
    table: String,
    #[serde(default)]
    id: i64,
    #[serde(default)]
    values: Values,
    /// Records to merge into `id`.
    #[serde(default)]
    others: Vec<i64>,
}

impl Session {
    /// Run one command from the user interface.
    pub fn call(&mut self, command: &str, args: Value) -> Result<Value> {
        match command {
            "open" => {
                let args: PathArgs = parse(args)?;
                self.store = Some(Store::open(args.path)?);
                self.undo.clear();
                self.project()
            }
            "close" => {
                *self = Session::default();
                Ok(Value::Null)
            }
            "preview" => {
                let args: PathArgs = parse(args)?;
                self.sheets = tinyybox_import::read(args.path)?;
                let previews = tinyybox_import::preview(&self.sheets);
                Ok(serde_json::to_value(previews)?)
            }
            "import" => {
                let args: ImportArgs = parse(args)?;
                self.import(&args.choices, args.path.as_deref())?;
                self.project()
            }
            "records" => {
                let args: QueryArgs = parse(args)?;
                let page =
                    self.store()?
                        .records(&args.table, &args.search, args.limit, args.offset)?;
                Ok(serde_json::to_value(page)?)
            }
            "link_options" => {
                let args: QueryArgs = parse(args)?;
                let options = self
                    .store()?
                    .link_options(&args.table, &args.search, args.limit)?;
                Ok(serde_json::to_value(options)?)
            }
            "plan_link" => self.plan_link(parse(args)?),
            "link" => {
                let args: LinkArgs = parse(args)?;
                let options = ApplyOptions {
                    allow_destructive: true,
                    ..ApplyOptions::default()
                };
                self.store()?.link(&args.column, &args.key, options)?;
                self.undo.clear();
                self.project()
            }
            "insert" => self.edit(args, |s, a| s.insert_record(&a.table, &a.values)),
            "update" => self.edit(args, |s, a| s.update_record(&a.table, a.id, &a.values)),
            "delete" => self.edit(args, |s, a| s.delete_record(&a.table, a.id)),
            "combine" => self.edit(args, |s, a| s.combine_records(&a.table, a.id, &a.others)),
            "undo" => {
                let Some(undo) = self.undo.last().cloned() else {
                    bail!("There is nothing to undo.");
                };
                self.store()?.undo(&undo)?;
                self.undo.pop();
                Ok(Value::Null)
            }
            _ => bail!("unknown command `{command}`"),
        }
    }

    fn store(&mut self) -> Result<&mut Store> {
        self.store.as_mut().context("No file is open.")
    }

    fn project(&mut self) -> Result<Value> {
        let project = self.store()?.project()?;
        Ok(json!({ "name": project.name, "tables": project.tables }))
    }

    fn edit(
        &mut self,
        args: Value,
        action: impl FnOnce(&mut Store, &EditArgs) -> tinyybox_core::Result<Change>,
    ) -> Result<Value> {
        let args = parse(args)?;
        let change = action(self.store()?, &args)?;
        self.undo.push(change.undo);
        Ok(json!({ "id": change.id }))
    }

    /// Users should not have to know which way a link points, so if one way is
    /// impossible, try the other.
    fn plan_link(&mut self, LinkArgs { column, key }: LinkArgs) -> Result<Value> {
        let store = self.store()?;
        let (plan, column, key) = match store.plan_link(&column, &key) {
            Ok(plan) => (plan, column, key),
            Err(error) => match store.plan_link(&key, &column) {
                Ok(plan) => (plan, key, column),
                Err(_) => return Err(error.into()),
            },
        };
        let Some(Op::LinkColumn { found, missing, .. }) = plan.ops.first() else {
            bail!("These columns cannot be connected.");
        };
        Ok(json!({ "column": column, "key": key, "found": found, "missing": missing }))
    }

    fn import(&mut self, choices: &[Option<Choices>], path: Option<&Path>) -> Result<()> {
        if self.sheets.is_empty() {
            bail!("Choose a spreadsheet first.");
        }
        if let Some(store) = &mut self.store {
            load(store, &self.sheets, choices)?;
        } else {
            let path = path.context("Choose where to save the file.")?;
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            let mut store = Store::create(path, &name)?;
            if let Err(error) = load(&mut store, &self.sheets, choices) {
                // `create` only succeeds where there was nothing to lose.
                drop(store);
                let _ = std::fs::remove_file(path);
                return Err(error);
            }
            self.store = Some(store);
        }
        self.sheets.clear();
        self.undo.clear();
        Ok(())
    }
}

fn load(store: &mut Store, sheets: &[Sheet], choices: &[Option<Choices>]) -> Result<()> {
    let (project, records) = tinyybox_import::build(sheets, choices, &store.project()?)?;
    store.apply_with_records(&project, ApplyOptions::default(), &records)?;
    Ok(())
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args).context("invalid arguments")
}
