//! The encoder: one JSON value in, the same facts in fewer characters out.

use serde_json::{Map, Value, json};

/// Rows below this stay objects: a table's `columns` line wouldn't pay for itself.
const MIN_TABLE_ROWS: usize = 3;

/// The `find_copies` lists that say what may be trashed. They keep their names in every row.
const NAMED_LISTS: [&str; 3] = ["copies", "sameFile", "maybeSameFile"];

/// The most places one of those lists shows. `copies` is capped by its tool; the other two aren't.
pub(super) const MAX_NAMED_PLACES: usize = 20;

/// Which encodings a result ended up using, so its note explains those and nothing else.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Used {
    pub table: bool,
    pub every_row: bool,
    pub folders: bool,
    pub rounded: bool,
}

impl Used {
    fn and(self, other: Self) -> Self {
        Self {
            table: self.table || other.table,
            every_row: self.every_row || other.every_row,
            folders: self.folders || other.folders,
            rounded: self.rounded || other.rounded,
        }
    }
}

pub(super) struct Writer {
    /// Whether a raw number leaves when its spoken twin says the same thing.
    pub drop_raw: bool,
    /// Inside a table's row, where a nested list stays a list: its column may name the fields once.
    pub in_row: bool,
    pub used: Used,
}

impl Writer {
    pub(super) fn object(&mut self, fields: &Map<String, Value>) -> Map<String, Value> {
        let kept: Vec<_> = fields
            .iter()
            .filter(|(key, value)| !self.says_it_twice(fields, key, value))
            .collect();
        let mut out = Map::new();
        for (key, value) in kept {
            match value.as_array() {
                Some(places) if NAMED_LISTS.contains(&key.as_str()) => {
                    let shown = &places[..places.len().min(MAX_NAMED_PLACES)];
                    // A copy carries lists of its own, held to the same rules.
                    let shown: Vec<Value> = shown.iter().map(|place| self.value("", place)).collect();
                    let left_out = places.len() - shown.len();
                    out.insert(key.clone(), Value::Array(shown));
                    if left_out > 0 {
                        out.insert(format!("{key}LeftOut"), json!(left_out));
                    }
                }
                _ => {
                    out.insert(key.clone(), self.value(key, value));
                }
            }
        }
        out
    }

    fn value(&mut self, key: &str, value: &Value) -> Value {
        match value {
            Value::Object(fields) => Value::Object(self.object(fields)),
            Value::Array(items) => self.array(items),
            // A confidence is a guess to two digits at most; sixteen say nothing more.
            Value::Number(number) if key == "score" => match number.as_f64() {
                Some(score) => json!((score * 100.0).round() / 100.0),
                None => value.clone(),
            },
            other => other.clone(),
        }
    }

    fn array(&mut self, items: &[Value]) -> Value {
        if self.in_row {
            return Value::Array(items.iter().map(|item| self.value("", item)).collect());
        }
        // The plain list, and the table, each with what it used: the shorter one wins, and only the
        // winner's encodings reach the note.
        let before = self.used;
        self.used = Used::default();
        let list = Value::Array(items.iter().map(|item| self.value("", item)).collect());
        let list_used = std::mem::take(&mut self.used);
        let table = self.table(items);
        let table_used = std::mem::replace(&mut self.used, before);
        match table {
            Some(table) if table.to_string().len() < list.to_string().len() => {
                self.used = self.used.and(table_used);
                table
            }
            _ => {
                self.used = self.used.and(list_used);
                list
            }
        }
    }

    fn table(&mut self, items: &[Value]) -> Option<Value> {
        if items.len() < MIN_TABLE_ROWS {
            return None;
        }
        self.in_row = true;
        let rows = items
            .iter()
            .map(|item| item.as_object().map(|fields| flatten(&self.object(fields))))
            .collect::<Option<Vec<_>>>();
        self.in_row = false;
        let rows = rows?;
        self.used.table = true;

        let flat = self.rows(&rows, None);
        let Some(folders) = by_folder(&rows) else {
            return Some(flat.into_value());
        };
        // One header for every folder, so the columns are decided over all the rows.
        let named: Vec<Row> = folders.iter().flat_map(|(_, rows)| rows.iter().cloned()).collect();
        let mut whole = self.rows(&named, Some("name"));
        let mut cells = std::mem::take(&mut whole.rows).into_iter();
        let grouped: Vec<Value> = folders
            .iter()
            .map(|(folder, rows)| json!({ "folder": folder, "rows": cells.by_ref().take(rows.len()).collect::<Vec<_>>() }))
            .collect();
        let mut value = whole.into_value();
        if let Some(fields) = value.as_object_mut() {
            // `remove` would swap the last field into its place; `rows` is the last one.
            fields.remove("rows");
            fields.insert("folders".to_string(), Value::Array(grouped));
        }
        let flat = flat.into_value();
        if value.to_string().len() < flat.to_string().len() {
            self.used.folders = true;
            Some(value)
        } else {
            Some(flat)
        }
    }

    /// `rows` under one header. `first` names the column that leads whatever order the rows have.
    fn rows(&mut self, rows: &[Row], first: Option<&str>) -> Table {
        let mut keys: Vec<&str> = first.into_iter().collect();
        for key in rows.iter().flat_map(|row| row.keys()) {
            if !keys.contains(&key.as_str()) {
                keys.push(key);
            }
        }
        let named = |key: &str| {
            NAMED_LISTS
                .iter()
                .any(|list| key.strip_suffix("LeftOut").unwrap_or(key) == *list)
        };
        let every_row: Row = keys
            .iter()
            .filter(|key| Some(**key) != first && !named(key))
            .filter_map(|key| {
                let value = rows[0].get(*key)?;
                rows.iter()
                    .all(|row| row.get(*key) == Some(value))
                    .then(|| ((*key).to_string(), value.clone()))
            })
            .collect();
        self.used.every_row |= !every_row.is_empty();
        let columns: Vec<Column> = keys
            .iter()
            .filter(|key| !every_row.contains_key(**key) && !named(key))
            .filter(|key| rows.iter().filter(|row| row.contains_key(**key)).count() * 2 >= rows.len())
            .map(|key| Column::of(key, rows))
            .collect();
        let cells = rows
            .iter()
            .map(|row| {
                let mut cells: Vec<Value> = columns.iter().map(|column| column.cell(row)).collect();
                let extra: Row = row
                    .iter()
                    .filter(|(key, _)| !every_row.contains_key(*key) && !columns.iter().any(|c| c.key == **key))
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect();
                if !extra.is_empty() {
                    cells.push(Value::Object(extra));
                }
                Value::Array(cells)
            })
            .collect();
        Table {
            every_row,
            columns: columns.iter().map(Column::header).collect(),
            rows: cells,
        }
    }

    /// Whether `key` only repeats what another field of the same object says.
    fn says_it_twice(&mut self, fields: &Map<String, Value>, key: &str, value: &Value) -> bool {
        if value.is_number() && spoken_twin(fields, key) {
            self.used.rounded |= self.drop_raw;
            return self.drop_raw;
        }
        let text = |key: &str| fields.get(key).and_then(Value::as_str);
        let Some(said) = value.as_str() else { return false };
        match key {
            // The date a full timestamp already opens with.
            "modifiedHuman" => text("modified").is_some_and(|at| at.starts_with(said)),
            "name" => text("path").and_then(split_path).is_some_and(|(_, name)| name == said),
            "parentPath" => text("path").and_then(split_path).is_some_and(|(folder, _)| {
                // The index spells the home folder `~`, and `path` has it in full.
                said == "~" || same_path(said, folder)
            }),
            "extension" => text("path").and_then(split_path).is_some_and(|(_, name)| {
                name.rsplit_once('.')
                    .is_some_and(|(stem, ext)| !stem.is_empty() && ext.to_lowercase() == said)
            }),
            _ => false,
        }
    }
}

type Row = Map<String, Value>;

struct Table {
    every_row: Row,
    columns: Vec<String>,
    rows: Vec<Value>,
}

impl Table {
    fn into_value(self) -> Value {
        let mut out = Map::new();
        if !self.every_row.is_empty() {
            out.insert("everyRow".to_string(), Value::Object(self.every_row));
        }
        out.insert("columns".to_string(), json!(self.columns));
        out.insert("rows".to_string(), Value::Array(self.rows));
        Value::Object(out)
    }
}

/// One column: a field of the rows, and, when every row's value is a list of the same small
/// objects (a picture's tags), that list's own fields.
struct Column {
    key: String,
    inner: Option<Vec<String>>,
}

impl Column {
    fn of(key: &str, rows: &[Row]) -> Self {
        Self {
            key: key.to_string(),
            inner: inner_fields(key, rows),
        }
    }

    /// `tags[label,score]` for a list of lists, else the field's name.
    fn header(&self) -> String {
        match &self.inner {
            Some(inner) => format!("{}[{}]", self.key, inner.join(",")),
            None => self.key.clone(),
        }
    }

    fn cell(&self, row: &Row) -> Value {
        let value = row.get(&self.key).cloned().unwrap_or(Value::Null);
        let (Some(inner), Some(items)) = (&self.inner, value.as_array()) else {
            return value;
        };
        items
            .iter()
            .map(|item| inner.iter().map(|field| item[field].clone()).collect::<Value>())
            .collect()
    }
}

/// The fields shared by every object in every row's list at `key`, when they're all alike.
fn inner_fields(key: &str, rows: &[Row]) -> Option<Vec<String>> {
    let mut shared: Option<Vec<String>> = None;
    for value in rows.iter().filter_map(|row| row.get(key)) {
        for item in value.as_array()? {
            let fields = item.as_object()?;
            if fields.values().any(|v| v.is_object() || v.is_array()) {
                return None;
            }
            match &shared {
                Some(known) if known.len() == fields.len() && known.iter().all(|k| fields.contains_key(k)) => {}
                Some(_) => return None,
                None => shared = Some(fields.keys().cloned().collect()),
            }
        }
    }
    shared
}

/// A row's `location` as its own `volumeId` and `path` (a small object in every row costs its keys
/// in every row), and `file`, the path as the call asked for it, only where it isn't that path.
fn flatten(row: &Row) -> Row {
    let located = row.get("location").and_then(Value::as_object);
    let path = located
        .and_then(|location| location.get("path"))
        .and_then(Value::as_str);
    let mut out = Row::new();
    for (key, value) in row {
        match (key.as_str(), value.as_object()) {
            ("location", Some(location)) if !location.keys().any(|key| row.contains_key(key)) => {
                out.extend(location.iter().map(|(key, value)| (key.clone(), value.clone())));
            }
            ("file", Some(file))
                if file.len() == 1
                    && file
                        .get("path")
                        .and_then(Value::as_str)
                        .zip(path)
                        .is_some_and(|(asked, path)| same_path(asked, path)) => {}
            _ => {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    out
}

/// Whether `asked` is `path`, itself or with the home folder spelled `~`.
fn same_path(asked: &str, path: &str) -> bool {
    asked == path
        || asked
            .strip_prefix('~')
            .is_some_and(|rest| rest.starts_with('/') && path.ends_with(rest))
}

/// Whether the raw number at `key` has a spoken twin beside it: `size` and `sizeHuman`,
/// `totalBytes` and `totalHuman`, `bytes` and `human`.
fn spoken_twin(fields: &Map<String, Value>, key: &str) -> bool {
    let twin = match key.strip_suffix("Bytes") {
        _ if key == "bytes" => "human".to_string(),
        Some(stem) => format!("{stem}Human"),
        None => format!("{key}Human"),
    };
    // A count's twin only spells it with a noun, so the number stays for the model to compare.
    key != "matchCount" && fields.get(&twin).is_some_and(Value::is_string)
}

/// A path as its folder and its last name, or `None` when joining them with `/` wouldn't give it
/// back exactly, or the folder is the root.
fn split_path(path: &str) -> Option<(&str, &str)> {
    path.rsplit_once('/')
        .filter(|(folder, name)| !folder.is_empty() && !name.is_empty())
}

/// The rows in order, in runs that share a folder, with `path` cut to `name`. `None` when a row has
/// no path to split, or already carries another `name`.
fn by_folder(rows: &[Row]) -> Option<Vec<(String, Vec<Row>)>> {
    let mut folders: Vec<(String, Vec<Row>)> = Vec::new();
    for row in rows {
        let (folder, name) = split_path(row.get("path")?.as_str()?)?;
        if row.contains_key("name") {
            return None;
        }
        let mut named = Row::new();
        named.insert("name".to_string(), Value::String(name.to_string()));
        named.extend(
            row.iter()
                .filter(|(key, _)| *key != "path")
                .map(|(key, value)| (key.clone(), value.clone())),
        );
        match folders.last_mut() {
            Some((current, rows)) if current == folder => rows.push(named),
            _ => folders.push((folder.to_string(), vec![named])),
        }
    }
    Some(folders)
}

/// `json` with every character that could pass for a line break or reorder its neighbors spelled as
/// a `\u` escape. They only ever sit inside strings, so the document means the same.
pub(super) fn escape_lookalikes(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        match c {
            '\u{7f}'..='\u{9f}'
            | '\u{61c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}' => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            other => out.push(other),
        }
    }
    out
}
