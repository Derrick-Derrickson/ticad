//! Batch format upgrade of native libraries (T3.159, REQ_LIB_083, ARCH_LIB_007).
//!
//! Every `.kicad_mod` file of an older version, the KiCad 5 `(module ...)` form included, is
//! rewritten in the current version, one task per file. The file's own tree is changed, so content
//! the board model does not hold (3D models, unknown nodes) is kept. A new file is written beside
//! the original, read back, and takes the original's place only when it reads as the same
//! footprint; a file that fails at any step is left as it was. Files of a current or newer version
//! are not touched, and read-only libraries are skipped with the reason.
//!
//! An old version number changes what KiCad takes a file to mean (hidden properties, the overbar
//! notation, zero margins and more), so the tree is first made to say that in the current form.
//!
//! The legacy `.mod` text form (`PCBNEW-LibModule-V1`) has no reader in ticad, so it is reported
//! and not converted.

use crate::library::LibError;
use crate::ops::{check_editable, temp_beside};
use crate::pretty::{KICAD_MOD_VERSION, PrettyLibrary};
use crate::table::{KICAD_FORMAT, Resolver};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use ticad_model::par::TaskCtx;
use ticad_model::{Footprint, GraphicGeom, PadShape, Point, fmt_mm, parse_mm};
use ticad_sexpr::{FormatMode, Sexpr};

// The file versions at which KiCad's parser changes what a footprint means.
/// Files older than this lack attributes to mean through-hole.
const ATTR_SINCE: u32 = 20200826;
/// Files older than this write an overbar as `~text~`.
const OVERBAR_SINCE: u32 = 20210606;
/// Files up to this one give custom pads on a round anchor 90 degree thermal spokes.
const SPOKES_90_UNTIL: u32 = 20211014;
/// Files up to this one say "net tie" in the keywords instead of listing the tied pads.
const KEYWORD_NET_TIES_UNTIL: u32 = 20220815;
/// Files older than this have hidden properties where current ones have fields.
const FIELDS_SINCE: u32 = 20230620;
/// Files up to this one mean "inherit" by a margin or clearance of zero.
const ZERO_INHERITS_UNTIL: u32 = 20240201;

/// What happened (or, in a dry run, would happen) to one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Upgraded,
    Unchanged,
    /// Left as it was, with the reason.
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct FileResult {
    /// The footprint's name, or the file name of a file that is not a `.kicad_mod`.
    pub name: String,
    pub outcome: Outcome,
}

/// One library of the batch.
#[derive(Clone, Debug)]
pub struct LibraryResult {
    pub nickname: String,
    /// Why the library was not looked into, when it was not.
    pub skipped: Option<String>,
    /// In name order.
    pub files: Vec<FileResult>,
}

#[derive(Clone, Debug)]
pub struct UpgradeReport {
    pub dry_run: bool,
    pub libraries: Vec<LibraryResult>,
}

impl UpgradeReport {
    fn count(&self, want: fn(&Outcome) -> bool) -> usize {
        self.libraries.iter().flat_map(|l| &l.files).filter(|f| want(&f.outcome)).count()
    }

    pub fn upgraded(&self) -> usize {
        self.count(|o| *o == Outcome::Upgraded)
    }

    pub fn unchanged(&self) -> usize {
        self.count(|o| *o == Outcome::Unchanged)
    }

    pub fn failed(&self) -> usize {
        self.count(|o| matches!(o, Outcome::Failed(_)))
    }

    /// Libraries skipped.
    pub fn skipped(&self) -> usize {
        self.libraries.iter().filter(|l| l.skipped.is_some()).count()
    }

    /// The counts, then a line per file upgraded or failed and per library skipped.
    pub fn to_text(&self) -> String {
        let (prefix, done, verb) = if self.dry_run { ("dry run: ", "would be upgraded", "would upgrade") } else { ("", "upgraded", "upgraded") };
        let mut out = format!("{prefix}{} {done}, {} unchanged, {} failed, {} libraries skipped", self.upgraded(), self.unchanged(), self.failed(), self.skipped());
        for l in &self.libraries {
            if let Some(why) = &l.skipped {
                out.push_str(&format!("\nskipped {}: {why}", l.nickname));
            }
            for f in &l.files {
                match &f.outcome {
                    Outcome::Upgraded => out.push_str(&format!("\n{verb} {}:{}", l.nickname, f.name)),
                    Outcome::Failed(why) => out.push_str(&format!("\nfailed {}:{}: {why}", l.nickname, f.name)),
                    Outcome::Unchanged => {}
                }
            }
        }
        out
    }
}

/// A library of the batch: its directory, or why there is none to upgrade.
#[derive(Clone, Debug)]
pub struct Target {
    pub nickname: String,
    pub location: Result<PathBuf, String>,
}

/// The libraries `names` ask for: every row of the tables when there are none or one is `all`.
/// A name no table has is an error.
pub fn targets(resolver: &Resolver, names: &[String]) -> Result<Vec<Target>, String> {
    let entries = resolver.entries();
    let all = names.is_empty() || names.iter().any(|n| n == "all");
    if let Some(missing) = names.iter().find(|n| *n != "all" && !entries.iter().any(|r| &r.entry.nickname == *n)) {
        return Err(format!("unknown library `{missing}`: see lib.table_list"));
    }
    Ok(entries
        .into_iter()
        .filter(|r| all || names.contains(&r.entry.nickname))
        .map(|r| {
            let format = &r.entry.format;
            let location = if !r.entry.enabled {
                Err("disabled in its library table".to_owned())
            } else if format.eq_ignore_ascii_case("legacy") {
                Err("legacy .mod format, for which ticad has no reader".to_owned())
            } else if !format.eq_ignore_ascii_case(KICAD_FORMAT) {
                Err(format!("{format} is not a native library"))
            } else {
                r.location.map_err(|e| e.to_string())
            };
            Target { nickname: r.entry.nickname, location }
        })
        .collect())
}

/// Why a directory cannot be upgraded. A dry run only asks, so that it changes nothing at all.
fn unusable(dir: &Path, dry_run: bool) -> Option<String> {
    match std::fs::metadata(dir) {
        Ok(m) if !m.is_dir() => Some(format!("{} is not a directory", dir.display())),
        Ok(m) if m.permissions().readonly() => Some(format!("{} is read-only", dir.display())),
        Ok(_) if dry_run => ticad_platform::check_dir_writable(dir).err().map(|e| format!("{} cannot be written ({e})", dir.display())),
        Ok(_) => check_editable(&PrettyLibrary::open(dir)).err().map(|e| e.to_string()),
        Err(e) => Some(format!("{}: {e}", dir.display())),
    }
}

/// The footprint files of a library in name order, the legacy `.mod` files among them.
fn files_of(dir: &Path) -> Result<Vec<(String, PathBuf)>, LibError> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let name = match path.extension().and_then(|e| e.to_str()) {
            Some("kicad_mod") => path.file_stem(),
            Some("mod") => path.file_name(),
            _ => continue,
        };
        if let Some(name) = name.and_then(|n| n.to_str())
            && path.is_file()
        {
            files.push((name.to_owned(), path.clone()));
        }
    }
    files.sort();
    Ok(files)
}

/// Upgrade the libraries in one batch, one task per file; with `dry_run` only report.
pub fn upgrade(targets: &[Target], dry_run: bool, ctx: &dyn TaskCtx) -> UpgradeReport {
    let mut libraries = Vec::with_capacity(targets.len());
    // (library index, name, file)
    let mut work: Vec<(usize, String, PathBuf)> = Vec::new();
    let mut seen: Vec<(PathBuf, &str)> = Vec::new();
    for (i, t) in targets.iter().enumerate() {
        let skipped = match &t.location {
            Err(why) => Some(why.clone()),
            Ok(dir) => {
                let real = dir.canonicalize().unwrap_or_else(|_| dir.clone());
                if let Some((_, first)) = seen.iter().find(|(d, _)| *d == real) {
                    Some(format!("the same directory as library {first}"))
                } else {
                    seen.push((real, &t.nickname));
                    unusable(dir, dry_run).or_else(|| match files_of(dir) {
                        Ok(files) => {
                            work.extend(files.into_iter().map(|(name, path)| (i, name, path)));
                            None
                        }
                        Err(e) => Some(e.to_string()),
                    })
                }
            }
        };
        libraries.push(LibraryResult { nickname: t.nickname.clone(), skipped, files: Vec::new() });
    }

    let slots: Vec<Mutex<Option<Outcome>>> = work.iter().map(|_| Mutex::new(None)).collect();
    ctx.run_tasks(work.len(), &|i| {
        let (_, name, path) = &work[i];
        let outcome = upgrade_file(name, path, dry_run).unwrap_or_else(Outcome::Failed);
        *slots[i].lock().unwrap_or_else(|e| e.into_inner()) = Some(outcome);
    });
    for ((library, name, _), slot) in work.into_iter().zip(slots) {
        let outcome = slot.into_inner().unwrap_or_else(|e| e.into_inner()).unwrap_or_else(|| Outcome::Failed("cancelled".to_owned()));
        libraries[library].files.push(FileResult { name, outcome });
    }
    UpgradeReport { dry_run, libraries }
}

fn upgrade_file(name: &str, path: &Path, dry_run: bool) -> Result<Outcome, String> {
    if path.extension().is_some_and(|e| e == "mod") {
        return Err("legacy .mod format, for which ticad has no reader".to_owned());
    }
    let io = |e: std::io::Error| e.to_string();
    let source = std::fs::read_to_string(path).map_err(io)?;
    let Some((text, expected)) = upgraded_text(name, &source)? else { return Ok(Outcome::Unchanged) };
    let meta = std::fs::symlink_metadata(path).map_err(io)?;
    if meta.file_type().is_symlink() {
        return Err("the file is a symbolic link, which is not replaced".to_owned());
    }
    if meta.permissions().readonly() {
        return Err("the file is read-only".to_owned());
    }
    if dry_run {
        verify(&text, &expected)?;
    } else {
        replace(path, &text, &expected, meta.permissions())?;
    }
    Ok(Outcome::Upgraded)
}

/// Put `text` in the place of `path`, atomically, once the file written reads as `expected`.
fn replace(path: &Path, text: &str, expected: &Footprint, permissions: std::fs::Permissions) -> Result<(), String> {
    let tmp = temp_beside(path);
    let result = (|| {
        let io = |e: std::io::Error| e.to_string();
        let mut file = std::fs::File::create_new(&tmp).map_err(io)?;
        file.write_all(text.as_bytes()).map_err(io)?;
        file.set_permissions(permissions).map_err(io)?;
        ticad_platform::sync_file(&file).map_err(io)?;
        drop(file);
        verify(&std::fs::read_to_string(&tmp).map_err(io)?, expected)?;
        std::fs::rename(&tmp, path).map_err(io)?;
        match path.parent() {
            Some(dir) => ticad_platform::sync_dir(dir).map_err(io),
            None => Ok(()),
        }
    })();
    if result.is_err() {
        // Gone already when the rename was done.
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn verify(text: &str, expected: &Footprint) -> Result<(), String> {
    if read(text)? == *expected { Ok(()) } else { Err("the upgraded file would not read as the same footprint".to_owned()) }
}

/// A footprint file's footprint, without what an upgrade may spell differently: identifiers
/// (`tstamp` becomes `uuid`), the name (the file's), and the Reference and Value fields, which old
/// versions have as texts only (their text and place are compared as graphics).
fn read(text: &str) -> Result<Footprint, String> {
    let (mut f, _) = ticad_model::read::read_footprint_file(text).map_err(|e| e.to_string())?;
    f.uuid.clear();
    f.lib_id.clear();
    f.fields.retain(|x| x.name != "Reference" && x.name != "Value");
    let clear = |g: &mut ticad_model::Graphic| {
        g.uuid.clear();
        if let GraphicGeom::Text { item, .. } = &mut g.geom {
            item.uuid.clear();
        }
    };
    f.graphics.iter_mut().for_each(clear);
    for p in &mut f.pads {
        p.uuid.clear();
        if let PadShape::Custom { prims, .. } = &mut p.shape {
            prims.iter_mut().for_each(clear);
        }
    }
    f.zones.iter_mut().for_each(|z| z.uuid.clear());
    Ok(f)
}

/// The current form of a footprint file and the footprint it must read as, or `None` when the
/// file is current (or newer) already. `name` is the item's name, which the file gets.
pub(crate) fn upgraded_text(name: &str, source: &str) -> Result<Option<(String, Footprint)>, String> {
    let mut tree = ticad_sexpr::parse(source).map_err(|e| e.to_string())?;
    let module = tree.is("module");
    if !module && !tree.is("footprint") {
        return Err("not a footprint file".to_owned());
    }
    let version = tree.child_str("version").and_then(|v| v.parse::<u32>().ok());
    if !module && version.is_some_and(|v| v >= KICAD_MOD_VERSION) {
        return Ok(None);
    }
    let Some(list) = tree.as_list_mut().filter(|l| l.len() > 1) else { return Err("a footprint without a name".to_owned()) };
    list[0] = Sexpr::atom("footprint");
    // KiCad takes a footprint file without a version to be older than every change.
    make_explicit(&mut tree, version.unwrap_or(0));
    let expected = read(&ticad_sexpr::to_kicad_string(&tree, FormatMode::Normal))?;
    modernise(&mut tree, name);
    Ok(Some((ticad_sexpr::to_kicad_string(&tree, FormatMode::Normal), expected)))
}

fn atom(s: &str) -> Sexpr {
    Sexpr::atom(s)
}

fn node(head: &str, args: Vec<Sexpr>) -> Sexpr {
    let mut v = vec![atom(head)];
    v.extend(args);
    Sexpr::list(v)
}

/// `(head yes)`.
fn yes(head: &str) -> Sexpr {
    node(head, vec![atom("yes")])
}

/// Remove the bare word `flag` from a list, from element `from` on; whether it was there.
fn take_flag(e: &mut Sexpr, flag: &str, from: usize) -> bool {
    let Some(list) = e.as_list_mut() else { return false };
    let found = list.iter().skip(from).position(|c| matches!(c, Sexpr::Atom(a) if a == flag));
    if let Some(i) = found {
        list.remove(i + from);
    }
    found.is_some()
}

fn push(e: &mut Sexpr, child: Sexpr) {
    if let Some(list) = e.as_list_mut() {
        list.push(child);
    }
}

/// Add `(fill yes)` where the old format filled a shape without saying so.
fn fill_implied(e: &mut Sexpr) {
    if e.child("fill").is_none() {
        push(e, yes("fill"));
    }
}

/// KiCad's conversion of the old overbar notation: `~` started and ended a bar (which a space, `}`
/// or `)` ended too) and `~~` was a tilde; a bar is now `~{...}`. As KiCad does, it leaves alone a
/// lone `~` and a text that has `~{` in it.
fn new_overbar(old: &str) -> String {
    if old == "~" {
        return old.to_owned();
    }
    let mut out = String::with_capacity(old.len());
    let mut bar = false;
    let mut chars = old.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '~' {
            match chars.peek() {
                Some('~') => {
                    chars.next();
                    if chars.peek() == Some(&'{') {
                        return old.to_owned();
                    }
                    out.push('~');
                }
                Some('{') => return old.to_owned(),
                _ => {
                    out.push_str(if bar { "}" } else { "~{" });
                    bar = !bar;
                }
            }
            continue;
        }
        if bar && matches!(c, ' ' | '}' | ')') {
            out.push('}');
            bar = false;
        }
        out.push(c);
    }
    if bar {
        out.push('}');
    }
    out
}

/// Before KiCad 8 a footprint's properties were not fields: KiCad hides them, and reads the
/// reserved names as other things.
fn legacy_properties(tree: &mut Sexpr) {
    let layer = if tree.child_str("layer") == Some("B.Cu") { "B.Fab" } else { "F.Fab" };
    let described = tree.children("property").any(|p| p.arg(0).and_then(Sexpr::as_str) == Some("Description"));
    let Some(list) = tree.as_list_mut() else { return };
    list.retain_mut(|c| {
        if !c.is("property") {
            return true;
        }
        let (Some(name), Some(value)) = (c.arg(0).and_then(Sexpr::as_str), c.arg(1).and_then(Sexpr::as_str)) else { return true };
        let (sheet, renamed) = match name {
            "ki_keywords" | "ki_locked" => return false,
            "ki_description" if described => return false,
            "ki_description" => (None, true),
            "Sheetfile" | "Sheet file" => (Some("sheetfile"), false),
            "Sheetname" | "Sheet name" => (Some("sheetname"), false),
            _ => (None, false),
        };
        if let Some(head) = sheet {
            let value = value.to_owned();
            let keep = !value.is_empty();
            *c = node(head, vec![Sexpr::string(value)]);
            return keep;
        }
        // A custom field goes on the footprint's side; the Description stays where KiCad has it.
        let layer = if renamed || name == "Description" { "F.Fab" } else { layer };
        let says_hide = |e: &Sexpr| e.has_flag("hide") || e.child("hide").is_some();
        let said = says_hide(c) || c.child("effects").is_some_and(says_hide);
        let (no_at, no_layer) = (c.child("at").is_none(), c.child("layer").is_none());
        let Some(parts) = c.as_list_mut() else { return true };
        if renamed {
            parts[1] = Sexpr::string("Description");
        }
        if no_layer {
            parts.insert(3, node("layer", vec![Sexpr::string(layer)]));
        }
        if no_at {
            parts.insert(3, node("at", vec![atom("0"), atom("0"), atom("0")]));
        }
        if !said {
            parts.push(yes("hide"));
        }
        true
    });
}

/// Remove the margins and clearance of zero, which in old files mean that there is none.
fn drop_zero_margins(e: &mut Sexpr) {
    const MARGINS: [&str; 5] = ["clearance", "solder_mask_margin", "solder_paste_margin", "solder_paste_margin_ratio", "solder_paste_ratio"];
    if let Some(list) = e.as_list_mut() {
        list.retain(|c| !(MARGINS.iter().any(|h| c.is(h)) && c.arg(0).and_then(Sexpr::as_f64) == Some(0.0)));
    }
}

/// Say what old files leave unsaid, or say in a form the current reader does not see, so that the
/// footprint of a file of `version` reads as KiCad reads it.
fn make_explicit(tree: &mut Sexpr, version: u32) {
    // Before KiCad 6 polygons are filled and a footprint is through-hole unless it says otherwise.
    let legacy = version < ATTR_SINCE;
    if version < FIELDS_SINCE {
        legacy_properties(tree);
    }
    if version <= ZERO_INHERITS_UNTIL {
        drop_zero_margins(tree);
    }
    let Some(list) = tree.as_list_mut() else { return };
    for c in list.iter_mut().skip(2) {
        let Some(head) = c.head().map(str::to_owned) else { continue };
        if head == "fp_text" {
            // Elements 1 and 2 are the kind and the text, but old files may put the bare word
            // `locked` between them. The text may be that word or `hide` itself.
            if let Some(parts) = c.as_list_mut()
                && parts.len() > 3
                && matches!(&parts[2], Sexpr::Atom(a) if a == "locked")
                && !matches!(parts[3], Sexpr::List(_))
            {
                parts.remove(2);
                parts.push(yes("locked"));
            }
            let mut hidden = take_flag(c, "hide", 3);
            if let Some(effects) = c.child_mut("effects") {
                hidden |= take_flag(effects, "hide", 1);
            }
            if hidden {
                push(c, yes("hide"));
            }
            if c.child_mut("at").is_some_and(|at| take_flag(at, "unlocked", 1)) {
                push(c, yes("unlocked"));
            }
        } else if head == "fp_poly" && legacy {
            fill_implied(c);
        } else if head == "pad" {
            if version <= ZERO_INHERITS_UNTIL {
                drop_zero_margins(c);
            }
            if version <= SPOKES_90_UNTIL
                && c.arg(2).and_then(Sexpr::as_str) == Some("custom")
                && c.child("options").and_then(|o| o.child_str("anchor")) == Some("circle")
                && c.child("thermal_bridge_angle").is_none()
            {
                push(c, node("thermal_bridge_angle", vec![atom("90")]));
            }
            if legacy && let Some(prims) = c.child_mut("primitives").and_then(Sexpr::as_list_mut) {
                for p in prims.iter_mut() {
                    if p.is("gr_poly") || (p.is("gr_circle") && p.child_f64("width") == Some(0.0)) {
                        fill_implied(p);
                    }
                }
            }
        }
        // The text of a text and the value of a property; KiCad converts those with effects.
        if version < OVERBAR_SINCE
            && matches!(head.as_str(), "fp_text" | "property")
            && c.child("effects").is_some()
            && let Some(text) = c.as_list_mut().and_then(|l| l.get_mut(2))
            && let Some(old) = text.as_str()
        {
            let new = new_overbar(old);
            if new != old {
                *text = Sexpr::string(new);
            }
        }
    }

    if let Some(attr) = tree.child_mut("attr").and_then(Sexpr::as_list_mut) {
        if let Some(i) = attr.iter().position(|a| a.as_str() == Some("virtual")) {
            attr.splice(i..=i, [atom("exclude_from_pos_files"), atom("exclude_from_bom")]);
        }
    } else if legacy {
        push(tree, node("attr", vec![atom("through_hole")]));
    }

    if version <= KEYWORD_NET_TIES_UNTIL
        && tree.child_str("tags").is_some_and(|t| t.starts_with("net tie"))
        && tree.child("net_tie_pad_groups").is_none()
    {
        let pads: Vec<&str> = tree.children("pad").filter_map(|p| p.arg(0).and_then(Sexpr::as_str)).filter(|n| !n.is_empty()).collect();
        if !pads.is_empty() {
            let group = Sexpr::string(pads.join(", "));
            push(tree, node("net_tie_pad_groups", vec![group]));
        }
    }
}

/// Quote element `i` of a list, which current files write as a string.
fn quote(e: &mut Sexpr, i: usize) {
    if let Some(a) = e.as_list_mut().and_then(|l| l.get_mut(i))
        && let Sexpr::Atom(s) = a
    {
        *a = Sexpr::Str(std::mem::take(s));
    }
}

/// A KiCad 5 time stamp as the uuid KiCad makes of it; `None` for the empty stamp.
fn stamp_uuid(stamp: &str) -> Option<String> {
    match u32::from_str_radix(stamp, 16) {
        Ok(0) => None,
        Ok(n) if stamp.len() <= 8 => Some(format!("00000000-0000-0000-0000-0000{n:08x}")),
        _ => Some(stamp.to_owned()),
    }
}

/// The spellings that are the same wherever they are in a footprint.
fn modernise_tokens(e: &mut Sexpr) {
    let Some(list) = e.as_list_mut() else { return };
    list.retain(|c| !c.is("tedit") && !(c.is("tstamp") && c.arg(0).and_then(|a| a.as_str()).and_then(stamp_uuid).is_none()));
    for c in list.iter_mut() {
        modernise_tokens(c);
    }
    match e.head() {
        Some("tstamp") => {
            let id = e.arg(0).and_then(|a| a.as_str()).and_then(stamp_uuid).unwrap_or_default();
            *e = node("uuid", vec![Sexpr::string(id)]);
        }
        Some("layers") => {
            let n = e.args().len();
            (1..=n).for_each(|i| quote(e, i));
        }
        Some("layer" | "descr" | "tags" | "path" | "face" | "sheetname" | "sheetfile" | "model") => quote(e, 1),
        Some("solder_paste_ratio") => rename(e, "solder_paste_margin_ratio"),
        Some("thermal_width") => rename(e, "thermal_bridge_width"),
        Some("font") => {
            for flag in ["bold", "italic"] {
                if take_flag(e, flag, 1) {
                    push(e, yes(flag));
                }
            }
        }
        _ => {}
    }
}

fn rename(e: &mut Sexpr, head: &str) {
    if let Some(first) = e.as_list_mut().and_then(|l| l.first_mut()) {
        *first = atom(head);
    }
}

fn point(e: &Sexpr) -> Option<Point> {
    Some(Point::new(parse_mm(e.arg(0)?.as_str()?)?, parse_mm(e.arg(1)?.as_str()?)?))
}

/// The old arc, `(start centre) (end first-point) (angle deg)`, as start, mid and end.
fn modernise_arc(e: &mut Sexpr) {
    let (Some(centre), Some(first), Some(angle)) = (e.child("start").and_then(point), e.child("end").and_then(point), e.child_f64("angle")) else { return };
    if e.child("mid").is_some() {
        return;
    }
    // The arithmetic of the board reader, so that the new file reads to the same nanometre.
    let turned = |deg: f64| (first - centre).rotated(-deg) + centre;
    let at = |head: &str, p: Point| node(head, vec![atom(&fmt_mm(p.x)), atom(&fmt_mm(p.y))]);
    let points = [at("start", first), at("mid", turned(angle / 2.0)), at("end", turned(angle))];
    let Some(list) = e.as_list_mut() else { return };
    list.retain(|c| !["start", "mid", "end", "angle"].iter().any(|h| c.is(h)));
    list.splice(1..1, points);
}

/// A footprint graphic: the `stroke` and `fill` of the current format.
fn modernise_shape(e: &mut Sexpr) {
    modernise_arc(e);
    if let Some(fill) = e.child_mut("fill").and_then(Sexpr::as_list_mut)
        && let Some(word) = fill.get_mut(1)
    {
        match word.as_str() {
            Some("none") => *word = atom("no"),
            Some("solid") => *word = atom("yes"),
            _ => {}
        }
    }
    let Some(list) = e.as_list_mut() else { return };
    if let Some(i) = list.iter().position(|c| c.is("width")) {
        let width = list[i].clone();
        list[i] = node("stroke", vec![width, node("type", vec![atom("solid")])]);
    }
}

/// The old model placement is in inches under `at`; the current one is in mm under `offset`.
fn modernise_model(e: &mut Sexpr) {
    let Some(at) = e.child_mut("at") else { return };
    rename(at, "offset");
    let Some(xyz) = at.child_mut("xyz").and_then(Sexpr::as_list_mut) else { return };
    for v in xyz.iter_mut().skip(1) {
        if let Some(inches) = v.as_str().and_then(|s| s.parse::<f64>().ok()) {
            let mm = format!("{:.6}", inches * 25.4);
            let mm = mm.trim_end_matches('0').trim_end_matches('.');
            *v = atom(if mm == "-0" { "0" } else { mm });
        }
    }
}

/// Rewrite a footprint tree in the current format.
fn modernise(tree: &mut Sexpr, name: &str) {
    modernise_tokens(tree);
    let Some(list) = tree.as_list_mut() else { return };
    list[1] = Sexpr::string(name);
    let gone = ["version", "generator", "generator_version", "autoplace_cost90", "autoplace_cost180"];
    list.retain(|c| !gone.iter().any(|h| c.is(h)));
    list.splice(
        2..2,
        [node("version", vec![atom(&KICAD_MOD_VERSION.to_string())]), node("generator", vec![Sexpr::string("ticad")])],
    );
    if take_flag(tree, "locked", 2) {
        push(tree, yes("locked"));
    }
    // Old versions have Reference and Value as texts; keep any property the file has already.
    let has: Vec<String> = tree.children("property").filter_map(|p| p.arg(0).and_then(|a| a.as_str()).map(str::to_owned)).collect();
    let Some(list) = tree.as_list_mut() else { return };
    for c in list.iter_mut().skip(2) {
        let Some(head) = c.head().map(str::to_owned) else { continue };
        match head.as_str() {
            "fp_text" => {
                quote(c, 2);
                if take_flag(c, "locked", 3) {
                    push(c, yes("locked"));
                }
                let field = match c.arg(0).and_then(|a| a.as_str()) {
                    Some("reference") => "Reference",
                    Some("value") => "Value",
                    _ => continue,
                };
                if !has.iter().any(|h| h == field)
                    && let Some(l) = c.as_list_mut()
                    && l.len() > 2
                {
                    l[0] = atom("property");
                    l[1] = Sexpr::string(field);
                }
            }
            "fp_line" | "fp_arc" | "fp_circle" | "fp_rect" | "fp_poly" | "fp_curve" => modernise_shape(c),
            "pad" => {
                quote(c, 1);
                if let Some(prims) = c.child_mut("primitives").and_then(Sexpr::as_list_mut) {
                    prims.iter_mut().skip(1).for_each(modernise_arc);
                }
            }
            "property" => {
                quote(c, 1);
                quote(c, 2);
            }
            "model" => modernise_model(c),
            _ => {}
        }
    }
}
