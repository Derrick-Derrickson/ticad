use std::collections::HashSet;
use std::path::PathBuf;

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

fn is_valid_base_key(key: &str) -> bool {
    if key.len() == 1 {
        let ch = key.chars().next().unwrap();
        return ch.is_ascii_uppercase()
            || ch.is_ascii_digit()
            || matches!(ch, '=' | '-' | '/' | '+' | '.' | ',' | ';' | '[' | ']');
    }
    if let Some(num) = key.strip_prefix('F') {
        if let Ok(n) = num.parse::<u8>() {
            return (1..=12).contains(&n);
        }
    }
    matches!(
        key,
        "Esc"
            | "Delete"
            | "Backspace"
            | "Tab"
            | "Enter"
            | "Space"
            | "Home"
            | "End"
            | "PageUp"
            | "PageDown"
            | "Insert"
            | "Up"
            | "Down"
            | "Left"
            | "Right"
    )
}

fn validate_keymap_key_syntax(seq: &str) -> Result<(), String> {
    let presses: Vec<&str> = seq.split(' ').collect();
    if presses.is_empty() || presses.len() > 4 {
        return Err(format!("key sequence must have 1..=4 presses: {seq:?}"));
    }
    for press in presses {
        if press.is_empty() {
            return Err(format!("empty press in key sequence: {seq:?}"));
        }
        let parts: Vec<&str> = press.split('+').collect();
        let (mods, base) = parts.split_at(parts.len() - 1);
        let base_key = base[0];
        let mut seen_mods = HashSet::new();
        for &m in mods {
            if !matches!(m, "Ctrl" | "Shift" | "Alt") {
                return Err(format!("invalid or disallowed modifier {m:?} in {seq:?}"));
            }
            if !seen_mods.insert(m) {
                return Err(format!("duplicate modifier {m:?} in {seq:?}"));
            }
        }
        if !is_valid_base_key(base_key) {
            return Err(format!("invalid base key {base_key:?} in {seq:?}"));
        }
    }
    Ok(())
}

#[test]
fn shortcut_table_orcad_is_well_formed() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("assets/keymaps/sources/orcad.csv");
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));

    let mut lines = raw.lines().filter(|l| !l.trim().is_empty());
    let header = lines.next().expect("CSV must have a header row");
    assert_eq!(
        parse_csv_line(header).expect("header must parse"),
        vec![
            "tool_version",
            "context",
            "command",
            "key",
            "meaning",
            "source_url"
        ]
    );

    let mut seen_context_keys = HashSet::new();
    let mut row_count = 0usize;

    for (idx, line) in lines.enumerate() {
        let row_num = idx + 2;
        let cols = parse_csv_line(line)
            .unwrap_or_else(|e| panic!("row {row_num} failed to parse: {e}"));
        assert_eq!(
            cols.len(),
            6,
            "row {row_num} must have 6 columns, got {}",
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
        let _command = &cols[2];
        let key = &cols[3];
        let _meaning = &cols[4];
        let source_url = &cols[5];

        assert!(
            version.contains("OrCAD X"),
            "row {row_num} tool_version must state OrCAD X version: {version:?}"
        );
        assert!(
            source_url.starts_with("https://"),
            "row {row_num} source_url must be an https:// URL: {source_url:?}"
        );
        validate_keymap_key_syntax(key)
            .unwrap_or_else(|e| panic!("row {row_num} invalid key: {e}"));

        assert!(
            seen_context_keys.insert((context.clone(), key.clone())),
            "row {row_num} has duplicate key {key:?} in context {context:?}"
        );

        row_count += 1;
    }

    assert!(row_count > 0, "orcad.csv must contain at least one shortcut row");
}
