use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use ticad_edit::keymap::{Context, KeyEvent, KeySequence, Keymap, Resolve};
use ticad_edit::keymap_io::import_keymap;
use ticad_edit::keymap_preset::{default_presets_dir, switch_preset};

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

#[derive(Debug)]
struct SourceRow {
    tool_version: String,
    context: String,
    command: String,
    key: String,
    key_location: String,
    meaning: String,
}

#[derive(Debug)]
struct MapRow {
    tool_version: String,
    altium_context: String,
    altium_command: String,
    key: String,
    key_location: String,
    meaning: String,
    ticad_context: String,
    ticad_command: String,
    status: String,
    reason: String,
}

fn read_source_rows(path: &PathBuf) -> Vec<SourceRow> {
    let raw = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    let mut lines = raw.lines().filter(|l| !l.trim().is_empty());
    let header = lines.next().expect("altium.csv must have a header");
    assert_eq!(
        parse_csv_line(header).unwrap(),
        vec![
            "tool_version",
            "context",
            "command",
            "key",
            "key_location",
            "meaning",
            "source_url",
        ]
    );
    lines
        .enumerate()
        .map(|(idx, line)| {
            let cols = parse_csv_line(line)
                .unwrap_or_else(|e| panic!("altium.csv row {} parse error: {e}", idx + 2));
            assert_eq!(cols.len(), 7, "altium.csv row {} must have 7 columns", idx + 2);
            SourceRow {
                tool_version: cols[0].clone(),
                context: cols[1].clone(),
                command: cols[2].clone(),
                key: cols[3].clone(),
                key_location: cols[4].clone(),
                meaning: cols[5].clone(),
            }
        })
        .collect()
}

fn read_map_rows(path: &PathBuf) -> Vec<MapRow> {
    let raw = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    let mut lines = raw.lines().filter(|l| !l.trim().is_empty());
    let header = lines.next().expect("altium-map.csv must have a header");
    assert_eq!(
        parse_csv_line(header).unwrap(),
        vec![
            "tool_version",
            "altium_context",
            "altium_command",
            "key",
            "key_location",
            "meaning",
            "ticad_context",
            "ticad_command",
            "status",
            "reason",
        ]
    );
    lines
        .enumerate()
        .map(|(idx, line)| {
            let cols = parse_csv_line(line)
                .unwrap_or_else(|e| panic!("altium-map.csv row {} parse error: {e}", idx + 2));
            assert_eq!(
                cols.len(),
                10,
                "altium-map.csv row {} must have 10 columns, got {}",
                idx + 2,
                cols.len()
            );
            MapRow {
                tool_version: cols[0].clone(),
                altium_context: cols[1].clone(),
                altium_command: cols[2].clone(),
                key: cols[3].clone(),
                key_location: cols[4].clone(),
                meaning: cols[5].clone(),
                ticad_context: cols[6].clone(),
                ticad_command: cols[7].clone(),
                status: cols[8].clone(),
                reason: cols[9].clone(),
            }
        })
        .collect()
}

#[test]
fn altium_preset_reproduces_defaults() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let source_path = manifest_dir.join("assets/keymaps/sources/altium.csv");
    let map_path = manifest_dir.join("assets/keymaps/sources/altium-map.csv");
    let preset_path = manifest_dir.join("assets/keymaps/altium.keymap");
    let ticad_preset_path = manifest_dir.join("assets/keymaps/ticad.keymap");

    let source_rows = read_source_rows(&source_path);
    let map_rows = read_map_rows(&map_path);
    assert_eq!(
        map_rows.len(),
        source_rows.len(),
        "altium-map.csv must have one row per row of altium.csv"
    );

    let reg = ticad_edit::commands::registry();
    let catalog = reg.catalog();

    let mut pending_ids: BTreeSet<String> = BTreeSet::new();
    let mut mapped_bindings: BTreeMap<(Context, KeySequence), String> = BTreeMap::new();
    let mut mapped_commands: BTreeSet<String> = BTreeSet::new();

    for (idx, (src, map)) in source_rows.iter().zip(map_rows.iter()).enumerate() {
        let row_num = idx + 2;
        assert_eq!(map.tool_version, src.tool_version, "row {row_num} tool_version mismatch");
        assert_eq!(map.altium_context, src.context, "row {row_num} context mismatch");
        assert_eq!(map.altium_command, src.command, "row {row_num} command mismatch");
        assert_eq!(map.key, src.key, "row {row_num} key mismatch");
        assert_eq!(map.key_location, src.key_location, "row {row_num} key_location mismatch");
        assert_eq!(map.meaning, src.meaning, "row {row_num} meaning mismatch");

        match map.status.as_str() {
            "no_equivalent" => {
                assert_eq!(
                    map.ticad_command, "no equivalent",
                    "row {row_num} no_equivalent must set ticad_command to 'no equivalent'"
                );
                assert!(
                    !map.reason.trim().is_empty(),
                    "row {row_num} ({}) marked no_equivalent without a reason",
                    map.altium_command
                );
            }
            "mapped" | "pending" => {
                let ctx = Context::parse(&map.ticad_context).unwrap_or_else(|e| {
                    panic!("row {row_num} invalid ticad_context {:?}: {e}", map.ticad_context)
                });
                let seq = KeySequence::parse(&map.key).unwrap_or_else(|e| {
                    panic!("row {row_num} invalid key {:?}: {e}", map.key)
                });
                assert!(
                    !map.ticad_command.trim().is_empty() && map.ticad_command != "no equivalent",
                    "row {row_num} mapped row must name a ticad command"
                );
                let cmd_id = map.ticad_command.split_whitespace().next().unwrap_or("");
                if map.status == "pending" || !catalog.contains(cmd_id) {
                    pending_ids.insert(cmd_id.to_string());
                }
                if let Some(prev) = mapped_bindings.insert((ctx, seq), map.ticad_command.clone()) {
                    assert_eq!(
                        prev, map.ticad_command,
                        "row {row_num} conflicting mapped binding [{ctx}] {seq}: '{prev}' vs '{}'",
                        map.ticad_command
                    );
                }
                mapped_commands.insert(map.ticad_command.clone());
            }
            other => panic!("row {row_num} unknown status {other:?}"),
        }
    }

    assert!(
        pending_ids.is_empty(),
        "pending part B command IDs must be empty at the gate: {:?}",
        pending_ids
    );

    // Load altium.keymap cleanly without conflicts or unknown commands.
    let preset_text = std::fs::read_to_string(&preset_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", preset_path.display()));
    let parsed = Keymap::from_text(&preset_text)
        .unwrap_or_else(|e| panic!("failed to parse {}: {e}", preset_path.display()));
    assert_eq!(parsed.preset_name(), "altium");

    let mut fresh = Keymap::new();
    let report = import_keymap(&mut fresh, &preset_path, None)
        .unwrap_or_else(|e| panic!("failed to import {}: {e}", preset_path.display()));
    assert!(report.imported > 0, "altium.keymap must import at least one binding");
    assert_eq!(report.unchanged, 0, "altium.keymap must not have duplicate bindings");
    assert!(
        report.conflicts.is_empty(),
        "altium.keymap has conflicts: {:?}",
        report.conflicts
    );
    assert!(
        report.unknown_commands.is_empty(),
        "altium.keymap has invalid bindings: {:?}",
        report.unknown_commands
    );

    // UIG-068: Default/preset bindings must not use Meta (Super), and must parse against the command's params.
    let mut actual_bindings: BTreeMap<(Context, KeySequence), String> = BTreeMap::new();
    for (ctx, seq, cmd) in parsed.effective_bindings() {
        assert!(
            !seq.uses_meta(),
            "altium.keymap binding [{ctx}] {seq} -> '{cmd}' must not use Meta (UIG-068)"
        );
        let cmd_id = cmd.split_whitespace().next().unwrap_or("");
        assert!(
            catalog.contains(cmd_id),
            "altium.keymap binding [{ctx}] {seq} -> '{cmd}' references unknown command '{cmd_id}'"
        );
        match ticad_edit::tl::parse_line(&reg, cmd) {
            Ok(Some((parsed_id, _))) => {
                assert_eq!(
                    parsed_id, cmd_id,
                    "altium.keymap binding [{ctx}] {seq} -> '{cmd}' must use canonical command ID '{parsed_id}'"
                );
            }
            Ok(None) => panic!(
                "altium.keymap binding [{ctx}] {seq} -> '{cmd}' did not resolve to a registry command"
            ),
            Err(e) => panic!(
                "altium.keymap binding [{ctx}] {seq} -> '{cmd}' failed parameter validation: {e}"
            ),
        }
        actual_bindings.insert((ctx, seq), cmd.to_string());
    }

    // Activate via keys.preset discovery.
    let presets_dir = default_presets_dir().expect("default_presets_dir must exist");
    let mut km = Keymap::new();
    let switch_report = switch_preset(&mut km, "altium", &presets_dir)
        .expect("switch_preset('altium') must succeed");
    assert_eq!(switch_report.preset_name, "altium");

    // Every mapped row resolves in the preset to its command with the tabulated key.
    for ((ctx, seq), expected_cmd) in &mapped_bindings {
        assert_eq!(
            km.get_effective(*ctx, *seq),
            Some(expected_cmd.as_str()),
            "altium preset missing mapped binding [{ctx}] {seq} -> '{expected_cmd}'"
        );
        // Also verify interactive resolution of the full key sequence.
        let mut resolver = km.clone();
        let strokes = seq.strokes();
        for (i, stroke) in strokes.iter().enumerate() {
            let event = KeyEvent::new(stroke.key, stroke.modifiers);
            let res = resolver.resolve(event, *ctx);
            if i + 1 < strokes.len() {
                assert!(
                    matches!(res, Resolve::Pending(_)),
                    "expected Pending for prefix of {seq}"
                );
            } else {
                assert_eq!(
                    res,
                    Resolve::Command(expected_cmd.as_str()),
                    "expected {seq} to resolve to '{expected_cmd}'"
                );
            }
        }
    }

    // UIG-136: Unmapped ticad.keymap defaults are preserved unless they collide or are already bound by Altium.
    // Also verify altium.keymap contains the exact set of mapped rows plus preserved ticad defaults.
    let ticad_text = std::fs::read_to_string(&ticad_preset_path).unwrap();
    let ticad_km = Keymap::from_text(&ticad_text).unwrap();
    let mut expected_bindings = mapped_bindings.clone();
    for (ctx, seq, cmd) in ticad_km.effective_bindings() {
        if mapped_commands.contains(cmd) {
            continue;
        }
        let collides_with_mapped = mapped_bindings.keys().any(|(m_ctx, m_seq)| {
            *m_ctx == ctx
                && (*m_seq == seq
                    || m_seq.is_strict_prefix_of(&seq)
                    || seq.is_strict_prefix_of(m_seq))
        });
        if !collides_with_mapped {
            assert_eq!(
                km.get_effective(ctx, seq),
                Some(cmd),
                "UIG-136: non-colliding ticad.keymap binding [{ctx}] {seq} -> '{cmd}' should be preserved"
            );
            expected_bindings.insert((ctx, seq), cmd.to_string());
        }
    }
    assert_eq!(
        actual_bindings, expected_bindings,
        "altium.keymap must contain exactly the mapped rows from altium-map.csv plus preserved ticad.keymap defaults"
    );
}
