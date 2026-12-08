use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use tinyybox_core::{ApplyOptions, ColumnType, Literal, Plan, Project, Store};

#[derive(Parser)]
#[command(
    name = "tybx",
    version,
    about = "Build a small database in a single file you own"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create a new .tybx file
    Init {
        file: PathBuf,
        /// Project name (defaults to the file name)
        #[arg(long)]
        name: Option<String>,
    },
    /// Show file metadata
    Info {
        file: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Print the logical schema
    Schema {
        file: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Print the SQLite DDL
    Sql {
        file: PathBuf,
        /// Only this table (logical or physical name)
        #[arg(long)]
        table: Option<String>,
    },
    /// Preview the changes a definition file would make
    Plan { file: PathBuf, definition: PathBuf },
    /// Apply a definition file
    Apply {
        file: PathBuf,
        definition: PathBuf,
        /// Allow dropping tables, dropping columns and changing types
        #[arg(long)]
        allow_destructive: bool,
        /// Do not copy the file first
        #[arg(long)]
        no_backup: bool,
        /// Print the plan without touching the file
        #[arg(long)]
        dry_run: bool,
    },
    /// Check that the file still matches its definitions
    Verify { file: PathBuf },
    /// Print rows from a table
    Rows {
        file: PathBuf,
        table: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
}

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    match Cli::parse().command {
        Command::Init { file, name } => init(&file, name),
        Command::Info { file, json } => info(&file, json),
        Command::Schema { file, json } => schema(&file, json),
        Command::Sql { file, table } => sql(&file, table),
        Command::Plan { file, definition } => plan(&file, &definition, false),
        Command::Apply {
            file,
            definition,
            allow_destructive,
            no_backup,
            dry_run,
        } => apply(&file, &definition, allow_destructive, !no_backup, dry_run),
        Command::Verify { file } => verify(&file),
        Command::Rows {
            file,
            table,
            limit,
            json,
        } => rows(&file, &table, limit, json),
    }
}

fn init(file: &Path, name: Option<String>) -> Result<()> {
    let name = name.unwrap_or_else(|| {
        file.file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("Untitled")
            .to_string()
    });
    let store = Store::create(file, &name)?;
    println!("created {} ({})", store.path().display(), name);
    println!(
        "next: write a definition file and run `tybx apply {} <definition.json>`",
        file.display()
    );
    Ok(())
}

fn info(file: &Path, json: bool) -> Result<()> {
    let store = Store::open(file)?;
    let meta = store.meta()?;
    let size = std::fs::metadata(store.path())
        .map(|m| m.len())
        .unwrap_or(0);

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "file": meta.path,
                "name": meta.name,
                "format_version": meta.format_version,
                "tables": meta.table_count,
                "created_at": meta.created_at,
                "updated_at": meta.updated_at,
                "size_bytes": size,
            }))?
        );
        return Ok(());
    }

    println!("{:<14} {}", "file", meta.path.display());
    println!("{:<14} {}", "name", meta.name);
    println!("{:<14} {}", "format", meta.format_version);
    println!("{:<14} {}", "tables", meta.table_count);
    println!("{:<14} {}", "created", meta.created_at);
    println!("{:<14} {}", "updated", meta.updated_at);
    println!("{:<14} {}", "size", human_size(size));
    Ok(())
}

fn schema(file: &Path, json: bool) -> Result<()> {
    let store = Store::open(file)?;
    let project = store.project()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&project)?);
        return Ok(());
    }

    println!("{} (format {})", project.name, project.format);
    if project.tables.is_empty() {
        println!("\nno tables yet");
        return Ok(());
    }
    for table in &project.tables {
        println!();
        println!(
            "{}  ({}, {})",
            table.name,
            table.display_label(),
            table.physical_name()
        );
        for column in &table.columns {
            let mut notes = String::new();
            if column.required {
                notes.push_str(" required");
            }
            if let Some(default) = &column.default {
                notes.push_str(&format!(" default={}", literal(default)));
            }
            if column.ty == ColumnType::Choice {
                notes.push_str(&format!(" [{}]", column.choices.join(" | ")));
            }
            println!("  {:<24} {:<9}{}", column.name, column.ty.as_str(), notes);
        }
    }
    Ok(())
}

fn sql(file: &Path, only: Option<String>) -> Result<()> {
    let store = Store::open(file)?;
    let tables = store.ddl()?;
    let mut printed = 0;
    for (name, ddl) in tables {
        if let Some(filter) = &only {
            let physical = if filter.starts_with("t_") {
                filter.clone()
            } else {
                format!("t_{filter}")
            };
            if name != physical && name != *filter {
                continue;
            }
        }
        if printed > 0 {
            println!();
        }
        println!("{ddl};");
        printed += 1;
    }
    if printed == 0 {
        match only {
            Some(table) => bail!("no table named `{table}`"),
            None => println!("no tables yet"),
        }
    }
    Ok(())
}

fn plan(file: &Path, definition: &Path, allow_destructive: bool) -> Result<()> {
    let project = load_definition(definition)?;
    let store = Store::open(file)?;
    let plan = store.plan(&project)?;
    print_plan(&plan);
    if plan.destructive() && !allow_destructive {
        println!("\napplying needs --allow-destructive");
    }
    Ok(())
}

fn apply(
    file: &Path,
    definition: &Path,
    allow_destructive: bool,
    backup: bool,
    dry_run: bool,
) -> Result<()> {
    if dry_run {
        return plan(file, definition, allow_destructive);
    }

    let project = load_definition(definition)?;
    let mut store = Store::open(file)?;
    let applied = store.apply(
        &project,
        ApplyOptions {
            allow_destructive,
            backup,
        },
    )?;

    if applied.plan.is_empty() {
        println!("saved definitions (no schema changes)");
    } else {
        print_plan(&applied.plan);
    }
    if let Some(path) = &applied.backup {
        println!("backup  {}", path.display());
    }
    println!(
        "{} table(s) in {}",
        store.tables()?.len(),
        store.path().display()
    );
    Ok(())
}

fn verify(file: &Path) -> Result<()> {
    let store = Store::open(file)?;
    let issues = store.verify()?;
    if issues.is_empty() {
        println!("ok: schema matches the definitions");
        return Ok(());
    }
    println!("{} issue(s) found:", issues.len());
    for issue in &issues {
        println!("  ! {issue}");
    }
    std::process::exit(1);
}

fn rows(file: &Path, table: &str, limit: usize, json: bool) -> Result<()> {
    let store = Store::open(file)?;
    let result = store.rows(table, limit)?;

    if json {
        let objects: Vec<serde_json::Value> = result
            .rows
            .iter()
            .map(|row| {
                let mut object = serde_json::Map::new();
                for (column, value) in result.columns.iter().zip(row) {
                    object.insert(column.clone(), serde_json::json!(value));
                }
                serde_json::Value::Object(object)
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&objects)?);
        return Ok(());
    }

    if result.rows.is_empty() {
        println!("(no rows)");
        return Ok(());
    }

    let mut widths: Vec<usize> = result.columns.iter().map(|c| display_width(c)).collect();
    for row in &result.rows {
        for (index, value) in row.iter().enumerate() {
            let text = value.as_deref().unwrap_or("NULL");
            widths[index] = widths[index].max(display_width(text));
        }
    }

    print_row(&result.columns, &widths);
    println!(
        "{}",
        widths
            .iter()
            .map(|w| "-".repeat(*w))
            .collect::<Vec<_>>()
            .join("  ")
    );
    for row in &result.rows {
        let cells: Vec<String> = row
            .iter()
            .map(|value| value.clone().unwrap_or_else(|| "NULL".to_string()))
            .collect();
        print_row(&cells, &widths);
    }
    Ok(())
}

fn print_plan(plan: &Plan) {
    if plan.is_empty() {
        println!("no changes");
        return;
    }
    for op in &plan.ops {
        let marker = if op.is_destructive() { "!" } else { "+" };
        println!("{marker} {}", op.summary());
    }
}

fn load_definition(path: &Path) -> Result<Project> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let project: Project = serde_json::from_str(&text)
        .with_context(|| format!("{} is not a valid definition file", path.display()))?;
    Ok(project)
}

fn literal(value: &Literal) -> String {
    match value {
        Literal::Bool(value) => value.to_string(),
        Literal::Int(value) => value.to_string(),
        Literal::Real(value) => value.to_string(),
        Literal::Text(value) => format!("\"{value}\""),
    }
}

fn display_width(text: &str) -> usize {
    text.chars().count()
}

fn print_row(cells: &[String], widths: &[usize]) {
    let line: Vec<String> = cells
        .iter()
        .enumerate()
        .map(|(index, cell)| {
            let padding = widths[index].saturating_sub(display_width(cell));
            format!("{cell}{}", " ".repeat(padding))
        })
        .collect();
    println!("{}", line.join("  ").trim_end());
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}
