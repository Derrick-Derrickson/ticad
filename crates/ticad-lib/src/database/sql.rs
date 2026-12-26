//! The SQLite connector (REQ_LIB_092). The database is opened read-only for each query, so a
//! refresh sees the file as it is now. Values are always bound as parameters. Table and column
//! names cannot be bound: they come from the configuration, are checked against the database
//! schema when the source is opened, and are quoted.

use super::{
    ComponentRecord, ComponentSource, DatabaseError, LibraryConfig, RecordFilter, RecordKey,
    RecordProblem, TableMapping,
};
use crate::library::LibId;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, Row, params_from_iter};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long to wait for another program that is writing the database.
const BUSY_TIMEOUT: Duration = Duration::from_secs(2);

/// Component records from an SQLite database file.
#[derive(Debug)]
pub struct SqlSource {
    path: PathBuf,
    tables: Vec<TableMapping>,
}

fn connect(path: &Path) -> Result<Connection, DatabaseError> {
    let error = |e: rusqlite::Error| DatabaseError::Open {
        path: path.to_owned(),
        message: e.to_string(),
    };
    // No SQLITE_OPEN_CREATE: a missing file is an error. The bundled SQLite reads a name that
    // starts with `file:` as a URI even without SQLITE_OPEN_URI, so `LibraryConfig` refuses one.
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(path, flags).map_err(error)?;
    db.busy_timeout(BUSY_TIMEOUT).map_err(error)?;
    // Reading the schema makes a file that is not a database fail here.
    db.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))
        .map_err(error)?;
    Ok(db)
}

fn query_error(e: rusqlite::Error) -> DatabaseError {
    DatabaseError::Query(e.to_string())
}

/// An SQL identifier, quoted.
fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// A column read as text, so that filters compare what the record shows.
fn as_text(column: &str) -> String {
    format!("CAST({} AS TEXT)", quote(column))
}

/// The condition that a column is exactly parameter `n`, whatever collation the column declares.
fn equal(column: &str, n: usize) -> String {
    format!("{} = ?{n} COLLATE BINARY", as_text(column))
}

/// The text of a result column; `None` for NULL and for blank text.
fn text(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<String>> {
    Ok(match row.get_ref(index)? {
        ValueRef::Text(bytes) => Some(String::from_utf8_lossy(bytes).into_owned())
            .filter(|s| !s.trim().is_empty()),
        _ => None,
    })
}

/// Check that every column a mapping names exists. `table_xinfo`, unlike `table_info`, also lists
/// generated columns.
fn check_mapping(db: &Connection, t: &TableMapping) -> Result<(), DatabaseError> {
    let mut statement = db
        .prepare("SELECT name FROM pragma_table_xinfo(?1)")
        .map_err(query_error)?;
    let columns = statement
        .query_map([&t.source], |row| row.get::<_, String>(0))
        .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())
        .map_err(query_error)?;
    if columns.is_empty() {
        return Err(DatabaseError::MissingSourceTable {
            table: t.name.clone(),
            source: t.source.clone(),
        });
    }
    let fixed = [
        ("key", Some(&t.key)),
        ("part_number", Some(&t.part_number)),
        ("footprint", t.footprint.as_ref()),
        ("footprint_library", t.footprint_library.as_ref()),
        ("footprint_name", t.footprint_name.as_ref()),
        ("model", t.model.as_ref()),
    ];
    let mapped = fixed
        .into_iter()
        .filter_map(|(field, column)| Some((field.to_owned(), column?)))
        .chain(t.parameters.iter().map(|(name, column)| (format!("parameters.{name}"), column)));
    for (field, column) in mapped {
        // SQLite ignores ASCII case in names.
        if !columns.iter().any(|c| c.eq_ignore_ascii_case(column)) {
            return Err(DatabaseError::MissingColumn {
                table: t.name.clone(),
                source: t.source.clone(),
                field,
                column: column.clone(),
            });
        }
    }
    Ok(())
}

impl SqlSource {
    /// Open the database of `config` and check the column mapping of every table.
    pub fn open(config: &LibraryConfig) -> Result<SqlSource, DatabaseError> {
        let path = config.database_path();
        let db = connect(&path)?;
        for table in &config.tables {
            check_mapping(&db, table)?;
        }
        Ok(SqlSource { path, tables: config.tables.clone() })
    }

    /// Whether SQLite holds the database read-only.
    pub fn is_read_only(&self) -> Result<bool, DatabaseError> {
        connect(&self.path)?.is_readonly("main").map_err(query_error)
    }

    fn mapping(&self, table: &str) -> Result<&TableMapping, DatabaseError> {
        self.tables
            .iter()
            .find(|t| t.name == table)
            .ok_or_else(|| DatabaseError::UnknownTable(table.to_owned()))
    }

    /// Run the select of `t` with `conditions`, whose placeholders take `values` in order.
    fn select(
        &self,
        t: &TableMapping,
        conditions: &[String],
        values: &[String],
        limit: Option<usize>,
    ) -> Result<Vec<ComponentRecord>, DatabaseError> {
        // The order of these columns is the order `read` takes them in.
        let optional = |c: &Option<String>| c.as_deref().map_or("NULL".to_owned(), as_text);
        let mut columns = vec![
            as_text(&t.key),
            as_text(&t.part_number),
            optional(&t.footprint),
            optional(&t.footprint_library),
            optional(&t.footprint_name),
            optional(&t.model),
        ];
        columns.extend(t.parameters.values().map(|c| as_text(c)));
        let mut sql = format!("SELECT {} FROM {}", columns.join(", "), quote(&t.source));
        if !conditions.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&conditions.join(" AND "));
        }
        sql.push_str(&format!(" ORDER BY {}", quote(&t.key)));
        // Rows that share a key are ordered by the result columns, so the order never varies.
        for n in 1..=columns.len() {
            sql.push_str(&format!(", {n} COLLATE BINARY"));
        }
        if let Some(limit) = limit {
            // SQLite integers are signed 64-bit.
            let limit = i64::try_from(limit).unwrap_or(i64::MAX);
            sql.push_str(&format!(" LIMIT {limit}"));
        }
        let db = connect(&self.path)?;
        let mut statement = db.prepare(&sql).map_err(query_error)?;
        statement
            .query_map(params_from_iter(values), |row| read(t, row))
            .and_then(|rows| rows.collect())
            .map_err(query_error)
    }
}

/// One result row of `select` as a record.
fn read(t: &TableMapping, row: &Row<'_>) -> rusqlite::Result<ComponentRecord> {
    let mut problems = Vec::new();
    let key = text(row, 0)?.unwrap_or_else(|| {
        problems.push(RecordProblem::MissingKey);
        String::new()
    });
    let part_number = text(row, 1)?.unwrap_or_else(|| {
        problems.push(RecordProblem::MissingPartNumber);
        String::new()
    });
    let link = if t.footprint.is_some() {
        text(row, 2)?
    } else {
        match (text(row, 3)?, text(row, 4)?) {
            (None, None) => None,
            (library, name) => Some(format!(
                "{}:{}",
                library.unwrap_or_default(),
                name.unwrap_or_default()
            )),
        }
    };
    let footprint = match link {
        Some(link) => match LibId::parse(&link) {
            Ok(id) if !id.nickname.is_empty() => Some(id),
            _ => {
                problems.push(RecordProblem::BadFootprint(link));
                None
            }
        },
        None => {
            if t.footprint.is_some() || t.footprint_name.is_some() {
                problems.push(RecordProblem::MissingFootprint);
            }
            None
        }
    };
    let model = text(row, 5)?;
    let mut parameters = Vec::new();
    for (i, name) in t.parameters.keys().enumerate() {
        if let Some(value) = text(row, 6 + i)? {
            parameters.push((name.clone(), value));
        }
    }
    Ok(ComponentRecord {
        key: RecordKey::new(t.name.clone(), key),
        part_number,
        parameters,
        footprint,
        model,
        problems,
    })
}

impl ComponentSource for SqlSource {
    fn tables(&self) -> Result<Vec<String>, DatabaseError> {
        Ok(self.tables.iter().map(|t| t.name.clone()).collect())
    }

    fn records(
        &self,
        table: &str,
        filter: &RecordFilter,
    ) -> Result<Vec<ComponentRecord>, DatabaseError> {
        let t = self.mapping(table)?;
        let mut conditions = Vec::new();
        let mut values = Vec::new();
        if let Some(wanted) = filter.text.as_ref().filter(|t| !t.is_empty()) {
            values.push(wanted.clone());
            let n = values.len();
            let any: Vec<String> = std::iter::once(&t.part_number)
                .chain(t.parameters.values())
                .map(|c| format!("instr(lower({}), lower(?{n})) > 0", as_text(c)))
                .collect();
            conditions.push(format!("({})", any.join(" OR ")));
        }
        for (name, value) in &filter.equals {
            let column = t.parameters.get(name).ok_or_else(|| DatabaseError::UnknownParameter {
                table: table.to_owned(),
                parameter: name.clone(),
            })?;
            values.push(value.clone());
            conditions.push(equal(column, values.len()));
        }
        self.select(t, &conditions, &values, filter.limit)
    }

    fn record(&self, key: &RecordKey) -> Result<Option<ComponentRecord>, DatabaseError> {
        let t = self.mapping(&key.table)?;
        let condition = equal(&t.key, 1);
        let mut found =
            self.select(t, &[condition], std::slice::from_ref(&key.key), Some(2))?;
        if found.len() > 1 {
            return Err(DatabaseError::DuplicateKey(key.clone()));
        }
        Ok(found.pop())
    }
}
