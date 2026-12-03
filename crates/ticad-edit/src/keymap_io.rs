//! Shortcut import, export and printable reference list (REQ_UI_204, REQ_UI_205, ARCH_UI_004,
//! UIG-075): implements `keys.export FILE`, `keys.import FILE` (never silently overwriting, with
//! a report of conflicts and unknown commands), and `keys.list FILE` (HTML and plain text table
//! sorted by menu).

use crate::keymap::{escape_quoted, parse_text_entries, BindError, Context, KeySequence, Keymap, TextEntry};
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandCatalogHandle, CommandSpec, Registry};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use ticad_engine::Reply;

/// A binding conflict encountered while importing a keymap file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictEntry {
    pub context: Context,
    pub sequence: KeySequence,
    pub imported_command: String,
    pub existing_sequence: KeySequence,
    pub existing_command: String,
    pub reason: String,
}

/// An unknown command encountered while importing a keymap file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownCommandEntry {
    pub context: Context,
    pub sequence: KeySequence,
    pub command: String,
}

/// Summary of a keymap import operation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub imported: usize,
    pub unchanged: usize,
    pub conflicts: Vec<ConflictEntry>,
    pub unknown_commands: Vec<UnknownCommandEntry>,
}

impl ImportReport {
    /// Format a human-readable summary of imported bindings, conflicts, and unknown commands.
    pub fn format_summary(&self) -> String {
        let mut out = format!(
            "imported {} binding(s), {} unchanged, {} conflict(s), {} unknown command(s)",
            self.imported,
            self.unchanged,
            self.conflicts.len(),
            self.unknown_commands.len()
        );
        for c in &self.conflicts {
            let _ = write!(
                out,
                "\nconflict: [{}] \"{}\" -> {} ({})",
                c.context, c.sequence, c.imported_command, c.reason
            );
        }
        for u in &self.unknown_commands {
            let _ = write!(
                out,
                "\nunknown command: [{}] \"{}\" -> {}",
                u.context, u.sequence, u.command
            );
        }
        out
    }
}

/// A single row in the printable shortcut reference table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutRow {
    pub menu: String,
    pub has_menu: bool,
    pub title: String,
    pub command: String,
    pub shortcut: String,
    pub context: String,
}

/// Format all effective bindings in `km` in the text keymap format.
pub fn format_keymap_text(km: &Keymap) -> (String, usize) {
    let mut out = String::new();
    out.push_str("# ticad keymap\n");
    let _ = writeln!(out, "preset {}", km.preset_name());
    let mut count = 0usize;
    for (ctx, seq, cmd) in km.effective_bindings() {
        let _ = writeln!(out, "bind {} \"{}\" \"{}\"", ctx, escape_quoted(&seq.to_string()), escape_quoted(cmd));
        count += 1;
    }
    (out, count)
}

/// Export all effective bindings in `km` to `path` in the text keymap format.
pub fn export_keymap(km: &Keymap, path: &Path) -> Result<usize, String> {
    let (out, count) = format_keymap_text(km);
    std::fs::write(path, out).map_err(|e| format!("failed to export keymap '{}': {e}", path.display()))?;
    Ok(count)
}

/// Import bindings from a text keymap string into `km` without ever silently overwriting existing bindings.
pub fn import_keymap_from_str(
    km: &mut Keymap,
    text: &str,
    catalog: Option<&CommandCatalogHandle>,
) -> Result<ImportReport, String> {
    let entries = parse_text_entries(text)?;
    let mut report = ImportReport::default();

    for entry in entries {
        let TextEntry::Bind(ctx, seq, cmd) = entry else {
            continue;
        };
        let cmd_id = cmd.split_whitespace().next().unwrap_or(cmd.as_str());
        if let Some(cat) = catalog
            && !cat.contains(cmd_id)
        {
            report.unknown_commands.push(UnknownCommandEntry {
                context: ctx,
                sequence: seq,
                command: cmd,
            });
            continue;
        }
        if km.get_effective(ctx, seq) == Some(cmd.as_str()) {
            report.unchanged += 1;
            continue;
        }
        match km.bind(ctx, seq, &cmd) {
            Ok(()) => report.imported += 1,
            Err(BindError::Duplicate { sequence, existing_command }) => {
                report.conflicts.push(ConflictEntry {
                    context: ctx,
                    sequence,
                    imported_command: cmd,
                    existing_sequence: sequence,
                    existing_command: existing_command.clone(),
                    reason: format!("already bound to '{existing_command}'"),
                });
            }
            Err(BindError::PrefixConflict { new_sequence, existing_sequence, existing_command }) => {
                report.conflicts.push(ConflictEntry {
                    context: ctx,
                    sequence: new_sequence,
                    imported_command: cmd,
                    existing_sequence,
                    existing_command: existing_command.clone(),
                    reason: format!("prefix conflict with '{existing_sequence}' ({existing_command})"),
                });
            }
            Err(BindError::BareKeyInTextField { sequence }) => {
                report.conflicts.push(ConflictEntry {
                    context: ctx,
                    sequence,
                    imported_command: cmd,
                    existing_sequence: sequence,
                    existing_command: String::new(),
                    reason: "unmodified key cannot be bound in text_field context".into(),
                });
            }
            Err(BindError::InvalidCommand(msg)) => {
                report.unknown_commands.push(UnknownCommandEntry {
                    context: ctx,
                    sequence: seq,
                    command: if cmd.is_empty() { msg } else { cmd },
                });
            }
        }
    }

    Ok(report)
}

/// Import bindings from `path` into `km` without ever silently overwriting existing bindings.
///
/// When `catalog` is provided, bindings whose command ID is not registered in the catalog are
/// recorded in [`ImportReport::unknown_commands`] and skipped.
pub fn import_keymap(
    km: &mut Keymap,
    path: &Path,
    catalog: Option<&CommandCatalogHandle>,
) -> Result<ImportReport, String> {
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("failed to read keymap '{}': {e}", path.display()))?;
    import_keymap_from_str(km, &text, catalog)
}

/// Collect all effective bindings as rows sorted by menu, then title, command, context, and shortcut.
pub fn collect_shortcut_rows(km: &Keymap, catalog: Option<&CommandCatalogHandle>) -> Vec<ShortcutRow> {
    let mut rows: Vec<ShortcutRow> = km
        .effective_bindings()
        .map(|(ctx, seq, cmd)| {
            let cmd_id = cmd.split_whitespace().next().unwrap_or(cmd);
            let spec = catalog.and_then(|c| c.get(cmd_id));
            let (menu, has_menu) = match spec.as_ref().and_then(|s| s.menu.as_ref()) {
                Some(m) if !m.trim().is_empty() => (m.clone(), true),
                _ => ("Unassigned".to_string(), false),
            };
            let title = spec.map_or_else(|| cmd.to_string(), |s| s.title);
            ShortcutRow {
                menu,
                has_menu,
                title,
                command: cmd.to_string(),
                shortcut: seq.to_string(),
                context: ctx.to_string(),
            }
        })
        .collect();

    rows.sort_by(|a, b| {
        b.has_menu
            .cmp(&a.has_menu)
            .then_with(|| a.menu.to_lowercase().cmp(&b.menu.to_lowercase()))
            .then_with(|| a.menu.cmp(&b.menu))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            .then_with(|| a.command.cmp(&b.command))
            .then_with(|| a.context.cmp(&b.context))
            .then_with(|| a.shortcut.cmp(&b.shortcut))
    });
    rows
}

/// Format all effective bindings as a printable plain-text table sorted by menu.
pub fn format_shortcut_list_text(km: &Keymap, catalog: Option<&CommandCatalogHandle>) -> String {
    let rows = collect_shortcut_rows(km, catalog);
    let headers = ("Menu", "Title", "Command", "Shortcut", "Context");
    let mut w_menu = headers.0.len();
    let mut w_title = headers.1.len();
    let mut w_cmd = headers.2.len();
    let mut w_key = headers.3.len();
    let mut w_ctx = headers.4.len();

    for r in &rows {
        w_menu = w_menu.max(r.menu.chars().count());
        w_title = w_title.max(r.title.chars().count());
        w_cmd = w_cmd.max(r.command.chars().count());
        w_key = w_key.max(r.shortcut.chars().count());
        w_ctx = w_ctx.max(r.context.chars().count());
    }

    let mut out = String::new();
    let _ = writeln!(out, "ticad Keyboard Shortcuts (preset: {})", km.preset_name());
    let _ = writeln!(
        out,
        "{:<w_menu$} | {:<w_title$} | {:<w_cmd$} | {:<w_key$} | {:<w_ctx$}",
        headers.0, headers.1, headers.2, headers.3, headers.4
    );
    let _ = writeln!(
        out,
        "{:-<w_menu$}-+-{:-<w_title$}-+-{:-<w_cmd$}-+-{:-<w_key$}-+-{:-<w_ctx$}",
        "", "", "", "", ""
    );
    for r in &rows {
        let _ = writeln!(
            out,
            "{:<w_menu$} | {:<w_title$} | {:<w_cmd$} | {:<w_key$} | {:<w_ctx$}",
            r.menu, r.title, r.command, r.shortcut, r.context
        );
    }
    out
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Format all effective bindings as a self-contained printable HTML table sorted by menu.
pub fn format_shortcut_list_html(km: &Keymap, catalog: Option<&CommandCatalogHandle>) -> String {
    let rows = collect_shortcut_rows(km, catalog);
    let mut out = String::new();
    out.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<title>ticad Keyboard Shortcuts</title>\n<style>\n");
    out.push_str(
        "body { font-family: sans-serif; margin: 24px; color: #111; }\n\
         h1 { font-size: 1.25rem; margin-bottom: 0.5rem; }\n\
         p { color: #555; margin-top: 0; }\n\
         table { border-collapse: collapse; width: 100%; font-size: 0.9rem; }\n\
         th, td { border: 1px solid #ccc; padding: 6px 10px; text-align: left; }\n\
         th { background: #f3f4f6; }\n\
         tr:nth-child(even) td { background: #fafafa; }\n\
         @media print { body { margin: 8mm; } }\n",
    );
    out.push_str("</style>\n</head>\n<body>\n");
    let _ = writeln!(out, "<h1>ticad Keyboard Shortcuts</h1>");
    let _ = writeln!(out, "<p>Preset: {} ({} binding(s))</p>", escape_html(km.preset_name()), rows.len());
    out.push_str("<table>\n<thead>\n<tr><th>Menu</th><th>Title</th><th>Command</th><th>Shortcut</th><th>Context</th></tr>\n</thead>\n<tbody>\n");
    for r in &rows {
        let _ = writeln!(
            out,
            "<tr><td>{}</td><td>{}</td><td><code>{}</code></td><td>{}</td><td>{}</td></tr>",
            escape_html(&r.menu),
            escape_html(&r.title),
            escape_html(&r.command),
            escape_html(&r.shortcut),
            escape_html(&r.context),
        );
    }
    out.push_str("</tbody>\n</table>\n</body>\n</html>\n");
    out
}

fn list_output_paths(base: &Path) -> (PathBuf, PathBuf) {
    match base.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("html" | "htm") => (base.to_path_buf(), base.with_extension("txt")),
        Some("txt") => (base.with_extension("html"), base.to_path_buf()),
        _ => (
            PathBuf::from(format!("{}.html", base.display())),
            PathBuf::from(format!("{}.txt", base.display())),
        ),
    }
}

/// Write both HTML and plain-text printable shortcut tables derived from `path`.
pub fn write_shortcut_list(
    km: &Keymap,
    catalog: Option<&CommandCatalogHandle>,
    path: &Path,
) -> Result<(PathBuf, PathBuf), String> {
    let (html_path, txt_path) = list_output_paths(path);
    let html = format_shortcut_list_html(km, catalog);
    let txt = format_shortcut_list_text(km, catalog);
    std::fs::write(&html_path, html)
        .map_err(|e| format!("failed to write shortcut HTML '{}': {e}", html_path.display()))?;
    std::fs::write(&txt_path, txt)
        .map_err(|e| format!("failed to write shortcut text '{}': {e}", txt_path.display()))?;
    Ok((html_path, txt_path))
}

/// Register `keys.export`, `keys.import`, and `keys.list` in the command registry.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let keymap = r.keymap();
    let catalog = r.catalog();

    let mut export_cmd = CommandSpec::new("keys.export", "Export shortcuts");
    export_cmd.description = "Export all keyboard shortcut assignments to a keymap file.".into();
    export_cmd.keywords = vec![
        "key".into(),
        "hotkey".into(),
        "shortcut".into(),
        "export".into(),
        "keymap".into(),
        "save".into(),
    ];
    export_cmd.menu = Some("Edit/Keyboard shortcuts/Export".into());
    export_cmd.example = Some("keys.export shortcuts.keymap".into());
    export_cmd.read_only = true;
    let mut export_file = ParamSpec::required("file", ParamType::Text);
    export_file.doc = "Path to the keymap file to write.".into();
    export_cmd.params = vec![export_file];

    let km_export = keymap.clone();
    r.register(
        export_cmd,
        Box::new(move |_, p| {
            let file = p.str("file").unwrap_or_default().trim();
            if file.is_empty() {
                return Reply::error("keys.export: file path must not be empty");
            }
            let km = km_export.lock();
            match export_keymap(&km, Path::new(file)) {
                Ok(n) => Reply::text(format!("exported {n} shortcut(s) to {file}")),
                Err(e) => Reply::error(format!("keys.export: {e}")),
            }
        }),
    )?;

    let mut import_cmd = CommandSpec::new("keys.import", "Import shortcuts");
    import_cmd.description = "Import keyboard shortcut assignments from a keymap file without overwriting existing bindings.".into();
    import_cmd.keywords = vec![
        "key".into(),
        "hotkey".into(),
        "shortcut".into(),
        "import".into(),
        "keymap".into(),
        "load".into(),
    ];
    import_cmd.menu = Some("Edit/Keyboard shortcuts/Import".into());
    import_cmd.example = Some("keys.import shortcuts.keymap".into());
    import_cmd.read_only = true;
    let mut import_file = ParamSpec::required("file", ParamType::Text);
    import_file.doc = "Path to the keymap file to read.".into();
    import_cmd.params = vec![import_file];

    let km_import = keymap.clone();
    let cat_import = catalog.clone();
    r.register(
        import_cmd,
        Box::new(move |_, p| {
            let file = p.str("file").unwrap_or_default().trim();
            if file.is_empty() {
                return Reply::error("keys.import: file path must not be empty");
            }
            let mut km = km_import.lock();
            match import_keymap(&mut km, Path::new(file), Some(&cat_import)) {
                Ok(report) => Reply::text(report.format_summary()),
                Err(e) => Reply::error(format!("keys.import: {e}")),
            }
        }),
    )?;

    let mut list_cmd = CommandSpec::new("keys.list", "Export printable shortcut list");
    list_cmd.description = "Write a printable table of all keyboard shortcut assignments sorted by menu as HTML and plain text.".into();
    list_cmd.keywords = vec![
        "key".into(),
        "hotkey".into(),
        "shortcut".into(),
        "list".into(),
        "print".into(),
        "table".into(),
        "html".into(),
    ];
    list_cmd.menu = Some("Edit/Keyboard shortcuts/Printable list".into());
    list_cmd.example = Some("keys.list shortcuts.html".into());
    list_cmd.read_only = true;
    let mut list_file = ParamSpec::required("file", ParamType::Text);
    list_file.doc = "Output file path (writes both HTML and plain text files).".into();
    list_cmd.params = vec![list_file];

    r.register(
        list_cmd,
        Box::new(move |_, p| {
            let file = p.str("file").unwrap_or_default().trim();
            if file.is_empty() {
                return Reply::error("keys.list: file path must not be empty");
            }
            let km = keymap.lock();
            match write_shortcut_list(&km, Some(&catalog), Path::new(file)) {
                Ok((html_path, txt_path)) => Reply::text(format!(
                    "wrote {} shortcut(s) to {} and {}",
                    km.effective_bindings().count(),
                    html_path.display(),
                    txt_path.display()
                )),
                Err(e) => Reply::error(format!("keys.list: {e}")),
            }
        }),
    )?;

    Ok(())
}
