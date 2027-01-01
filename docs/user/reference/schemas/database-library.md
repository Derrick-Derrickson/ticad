# Database library configuration

A database library takes component records from a database. A record has a part number, parameters, a link to a footprint and a link to a 3D model. A configuration file says which database to read and which of its columns hold these. ticad only reads the database.

## The configuration file

The file is [TOML](https://toml.io/). This page describes version 1.

```toml
version = 1
name = "Company parts"

[source]
kind = "sqlite"
path = "parts.sqlite"

[[table]]
name = "Resistors"
source = "resistors"
key = "id"
part_number = "mpn"
footprint = "footprint"
model = "model_3d"

[table.parameters]
Resistance = "resistance_ohms"
Tolerance = "tolerance"

[[table]]
name = "Capacitors"
source = "capacitor_view"
key = "code"
part_number = "mpn"
footprint_library = "footprint_library"
footprint_name = "footprint_name"

[table.parameters]
Capacitance = "farads"
```

| Key | Required | Meaning |
|---|---|---|
| `version` | yes | The format version, `1`. |
| `name` | yes | The library's name. |
| `source.kind` | yes | The connector: `sqlite`. |
| `source.path` | yes | The database file. A relative path starts at the configuration file's directory. A `file:` URI is refused. |
| `table` | yes | One `[[table]]` block for each kind of component. |

A key ticad does not know is an error, so that a misspelled key is not silently ignored.

## Column mapping

In a `[[table]]` block, `name` is what ticad calls the table. All the other values are names in the database.

| Key | Required | Record field |
|---|---|---|
| `source` | yes | The database table or view to read. |
| `key` | yes | A column whose value is different in every row. It identifies the record. |
| `part_number` | yes | The part number. |
| `footprint` | no | The footprint link, written `library:name`. `library` is a nickname from the footprint library table. |
| `footprint_library`, `footprint_name` | no | The footprint link in two columns. Use these or `footprint`, not both. |
| `model` | no | The 3D model link: a path or URI, passed on as written. |
| `[table.parameters]` | no | One line for each parameter: `Name = "column"`. Parameters are listed in order of name. |

When the library is opened, ticad checks every mapped table and column. A wrong name is reported with the table, the field and the column, and the library is not opened.

## Records

Values are read as text, as SQLite's `CAST(column AS TEXT)` writes them: the integer 4700 reads as `4700` and the real number 4700 as `4700.0`. A `NULL` or blank value counts as no value.

A problem in one row does not stop the others from loading. The record is listed with the problem: no key, no part number, no footprint link (when the table maps one), or a footprint link that does not name both a library and an item. Asking for one record by a key that several rows share is an error.

A search for text looks in the part number and the parameters and ignores the case of the letters A to Z. A search for a parameter value needs the whole value, exactly.

## Reading and refreshing

The database is opened read-only, and a missing file is an error: ticad never creates one. Queries run as background jobs. Their results are kept for the session; refresh the library to read the database again.

For a database in write-ahead-log mode, SQLite may create its `-wal` and `-shm` files beside the database while reading, so the directory may need to be writable.
