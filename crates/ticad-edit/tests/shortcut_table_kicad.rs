use std::collections::HashSet;
use std::path::PathBuf;
use ticad_edit::keymap::KeySequence;

fn parse_csv_line(line: &str) -> Result<Vec<String>, String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                current.push(c);
            }
        } else if c == '"' {
            if !current.is_empty() {
                return Err(format!("unexpected quote mid-field in line: {line}"));
            }
            in_quotes = true;
        } else if c == ',' {
            fields.push(std::mem::take(&mut current));
        } else {
            current.push(c);
        }
    }
    if in_quotes {
        return Err(format!("unterminated quoted field in line: {line}"));
    }
    fields.push(current);
    Ok(fields)
}

#[test]
fn shortcut_table_kicad_is_well_formed() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("assets/keymaps/sources/kicad.csv");
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));

    let mut lines = raw.lines().filter(|l| !l.trim().is_empty());
    let header = lines.next().expect("CSV must have a header row");
    assert_eq!(
        parse_csv_line(header).expect("header must parse"),
        vec![
            "tool_version",
            "context",
            "platform",
            "command",
            "key",
            "meaning",
            "source_url"
        ]
    );

    let mut seen_context_platform_keys: HashSet<(String, String, KeySequence)> = HashSet::new();
    let mut row_count = 0usize;

    for (idx, line) in lines.enumerate() {
        let row_num = idx + 2;
        let cols = parse_csv_line(line)
            .unwrap_or_else(|e| panic!("row {row_num} failed to parse: {e}"));
        assert_eq!(
            cols.len(),
            7,
            "row {row_num} must have 7 columns, got {}",
            cols.len()
        );
        for (c_idx, col) in cols.iter().enumerate() {
            assert!(
                !col.trim().is_empty(),
                "row {row_num} column {c_idx} must not be empty"
            );
        }

        let version = &cols[0];
        let context = &cols[1];
        let platform = &cols[2];
        let _command = &cols[3];
        let key = &cols[4];
        let _meaning = &cols[5];
        let source_url = &cols[6];

        assert!(
            matches!(platform.as_str(), "all" | "macos" | "non-macos"),
            "row {row_num} platform must be all, macos, or non-macos: {platform:?}"
        );
        assert!(
            version.contains("KiCad"),
            "row {row_num} tool_version must state KiCad version: {version:?}"
        );
        assert!(
            source_url.starts_with("https://"),
            "row {row_num} source_url must be an https:// URL: {source_url:?}"
        );
        let seq = KeySequence::parse(key)
            .unwrap_or_else(|e| panic!("row {row_num} invalid key {key:?}: {e}"));

        assert!(
            seen_context_platform_keys.insert((context.clone(), platform.clone(), seq)),
            "row {row_num} has duplicate key {key:?} ({seq}) in context {context:?} for platform {platform:?}"
        );

        row_count += 1;
    }

    assert!(row_count > 0, "kicad.csv must contain at least one shortcut row");
}
