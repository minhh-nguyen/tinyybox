use std::collections::{HashMap, HashSet};

use tinyybox_core::{ColumnDef, ColumnType, Literal, NewRecord, Project, TableDef, Values};

use crate::detect::Reading;
use crate::{Cell, Choices, Error, Result, Sheet};

/// Add the chosen sheets to `project`, each as a new list, plus one list for
/// each column the user wants kept separately. Sheets without choices are left
/// out. Values that differ in any way other than surrounding spaces stay
/// separate records.
pub fn build(
    sheets: &[Sheet],
    choices: &[Option<Choices>],
    project: &Project,
) -> Result<(Project, Vec<NewRecord>)> {
    if choices.len() != sheets.len() {
        return Err(Error::Choices(
            "the import choices do not match the spreadsheet".into(),
        ));
    }
    let mut names = Names::new(project);
    let mut project = project.clone();
    let mut records = Vec::new();
    let mut lists = Vec::new();

    // Every sheet gets its list first, so that sheets can link to later ones.
    let mut chosen = Vec::new();
    let mut linkable = vec![None; sheets.len()];
    for (index, (sheet, choices)) in sheets.iter().zip(choices).enumerate() {
        let Some(choices) = choices else { continue };
        if choices.columns.len() != sheet.headers.len() {
            return Err(Error::Choices(
                "the import choices do not match the spreadsheet".into(),
            ));
        }
        if choices.list_name.trim().is_empty() {
            return Err(Error::Choices("give the list a name".into()));
        }
        let mut list = List::new(&mut names, choices.list_name.trim());
        list.next_id = sheet.rows.len() as i64 + 1;
        let plain_text = choices.columns.first().is_some_and(|c| !c.own_list)
            && Reading::detect(sheet, 0).ty == ColumnType::Text;
        if plain_text {
            linkable[index] = Some(lists.len());
            for (row, id) in sheet.rows.iter().zip(1..) {
                if row[0] != Cell::Empty {
                    let name = row[0].display().trim().to_string();
                    list.ids.entry(name).or_insert(id);
                }
            }
        }
        chosen.push((sheet, choices, lists.len()));
        lists.push(list);
    }

    for (sheet, choices, main) in chosen {
        let mut used = HashSet::new();
        let mut columns = Vec::new();
        for (index, choice) in choices.columns.iter().enumerate() {
            let reading = Reading::detect(sheet, index);
            let label = match choice.label.trim() {
                "" => "Column",
                label => label,
            };
            let id = match index {
                0 => lists[main].name_id.clone(),
                _ => names.column_id(),
            };
            let mut column = ColumnDef::new(id, unique_slug(label, &mut used), label, reading.ty);
            let own_list = choice.own_list && reading.ty == ColumnType::Text;
            let list = own_list.then(|| {
                let existing = choice.link.and_then(|i| *linkable.get(i)?);
                existing.unwrap_or_else(|| {
                    let mut list = List::new(&mut names, label);
                    let name = list.name_id.clone();
                    let name = ColumnDef::new(name, "name", "Name", ColumnType::Text);
                    list.table.columns.push(name.required());
                    lists.push(list);
                    lists.len() - 1
                })
            });
            if let Some(list) = list {
                column.ty = ColumnType::Link;
                column.target = Some(lists[list].table.id.clone());
            }
            columns.push((column.id.clone(), reading, list));
            lists[main].table.columns.push(column);
        }

        for (row, id) in sheet.rows.iter().zip(1..) {
            let mut values = Values::new();
            for (cell, (column, reading, list)) in row.iter().zip(&columns) {
                let Some(mut value) = reading.read(cell) else {
                    continue;
                };
                if let (Some(list), Literal::Text(text)) = (list, &value) {
                    value = Literal::Int(lists[*list].id_of(text.trim(), &mut records));
                }
                values.insert(column.clone(), Some(value));
            }
            records.push(NewRecord {
                table: lists[main].table.id.clone(),
                id,
                values,
            });
        }
    }

    project
        .tables
        .extend(lists.into_iter().map(|list| list.table));
    Ok((project, records))
}

/// A new list whose records can be found by the text in their first column.
struct List {
    table: TableDef,
    /// The id of the first column.
    name_id: String,
    ids: HashMap<String, i64>,
    next_id: i64,
}

impl List {
    fn new(names: &mut Names, label: &str) -> Self {
        List {
            table: names.table(label),
            name_id: names.column_id(),
            ids: HashMap::new(),
            next_id: 1,
        }
    }

    /// The record with this name, added to `records` if there is none yet.
    fn id_of(&mut self, name: &str, records: &mut Vec<NewRecord>) -> i64 {
        if let Some(id) = self.ids.get(name) {
            return *id;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.ids.insert(name.to_string(), id);
        records.push(NewRecord {
            table: self.table.id.clone(),
            id,
            values: Values::from([(self.name_id.clone(), Some(Literal::Text(name.into())))]),
        });
        id
    }
}

/// Hands out ids, names and labels not yet used in the project.
struct Names {
    ids: HashSet<String>,
    slugs: HashSet<String>,
    labels: HashSet<String>,
}

impl Names {
    fn new(project: &Project) -> Self {
        let mut names = Names {
            ids: HashSet::new(),
            slugs: HashSet::new(),
            labels: HashSet::new(),
        };
        for table in &project.tables {
            names.ids.insert(table.id.clone());
            names.slugs.insert(table.name.clone());
            names.labels.insert(table.display_label().to_lowercase());
            for column in &table.columns {
                names.ids.insert(column.id.clone());
            }
        }
        names
    }

    fn table(&mut self, label: &str) -> TableDef {
        let mut unique = label.to_string();
        let mut n = 2;
        while !self.labels.insert(unique.to_lowercase()) {
            unique = format!("{label} {n}");
            n += 1;
        }
        let id = self.id("tbl");
        TableDef::new(id, unique_slug(label, &mut self.slugs), unique)
    }

    fn column_id(&mut self) -> String {
        self.id("col")
    }

    fn id(&mut self, prefix: &str) -> String {
        let mut n = self.ids.len() + 1;
        loop {
            let id = format!("{prefix}_{n}");
            if self.ids.insert(id.clone()) {
                return id;
            }
            n += 1;
        }
    }
}

/// A physical name for a label: lowercase snake case, as the core requires.
fn unique_slug(label: &str, used: &mut HashSet<String>) -> String {
    let mut slug = String::new();
    for c in label.to_lowercase().chars() {
        match c {
            'ä' => slug.push_str("ae"),
            'ö' => slug.push_str("oe"),
            'ü' => slug.push_str("ue"),
            'ß' => slug.push_str("ss"),
            c if c.is_ascii_alphanumeric() => slug.push(c),
            _ if !slug.ends_with('_') => slug.push('_'),
            _ => {}
        }
    }
    slug.truncate(40);
    let mut slug = slug.trim_matches('_').to_string();
    if slug.is_empty() {
        slug = "list".into();
    }
    if slug == "id" || slug.starts_with("sqlite_") || slug.starts_with(|c: char| c.is_ascii_digit())
    {
        slug = format!("x_{slug}");
    }
    let mut unique = slug.clone();
    let mut n = 2;
    while !used.insert(unique.clone()) {
        unique = format!("{slug}_{n}");
        n += 1;
    }
    unique
}
