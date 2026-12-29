//! Internationalisation, `.ftl` message catalogue, and runtime language switch (T2.016,
//! ARCH_UI_011, UIG-121, UIG-125, UIG-127; groundwork for REQ_UI_260).

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};
use ticad_edit::CommandSpec;

static EN_FTL: &str = include_str!("../locales/en.ftl");
static QPS_FTL: &str = include_str!("../locales/qps.ftl");

static CATALOGUES: OnceLock<HashMap<&'static str, Catalogue>> = OnceLock::new();

/// The active locale is one per process: every window and worker thread shows the same language.
#[cfg(not(test))]
fn with_active_locale<R>(f: impl FnOnce(&RwLock<String>) -> R) -> R {
    static ACTIVE_LOCALE: OnceLock<RwLock<String>> = OnceLock::new();
    f(ACTIVE_LOCALE.get_or_init(|| RwLock::new("en".to_owned())))
}

/// In this crate's unit tests it is one per thread. They run in parallel, and every shell they
/// build applies its own `ui.language` preference, which would switch the language under a test
/// running beside it.
#[cfg(test)]
fn with_active_locale<R>(f: impl FnOnce(&RwLock<String>) -> R) -> R {
    thread_local!(static ACTIVE_LOCALE: RwLock<String> = RwLock::new("en".to_owned()));
    ACTIVE_LOCALE.with(f)
}

fn catalogues() -> &'static HashMap<&'static str, Catalogue> {
    CATALOGUES.get_or_init(|| {
        let mut map = HashMap::new();
        map.insert("en", Catalogue::parse(EN_FTL));
        map.insert("qps", Catalogue::parse(QPS_FTL));
        map
    })
}

/// Return the currently active UI locale code (for example `"en"` or `"qps"`).
pub fn locale() -> String {
    with_active_locale(|lock| lock.read().unwrap().clone())
}

/// Switch the active UI locale at run time. Returns `true` if `code` is a known locale.
pub fn set_locale(code: &str) -> bool {
    let norm = code.trim().to_ascii_lowercase();
    if !catalogues().contains_key(norm.as_str()) {
        return false;
    }
    with_active_locale(|lock| *lock.write().unwrap() = norm);
    true
}

/// Format an integer according to UIG-125: ASCII minus sign, no digit grouping.
pub fn format_int(value: i64) -> String {
    format!("{value}")
}

/// Format a floating-point number according to UIG-125: `.` decimal mark, no digit grouping,
/// ASCII minus sign.
pub fn format_number(value: f64) -> String {
    if value == 0.0 {
        "0".to_owned()
    } else {
        format!("{value}")
    }
}

/// A named argument passed to [`tr!`] / [`translate`].
#[derive(Clone, Debug)]
pub enum Arg<'a> {
    Str(Cow<'a, str>),
    Int(i64),
    Float(f64),
}

impl<'a> Arg<'a> {
    fn as_str(&self) -> Cow<'_, str> {
        match self {
            Self::Str(s) => Cow::Borrowed(s.as_ref()),
            Self::Int(i) => Cow::Owned(format_int(*i)),
            Self::Float(f) => Cow::Owned(format_number(*f)),
        }
    }

    fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(i) => Some(*i),
            Self::Float(f) if f.fract() == 0.0 => Some(*f as i64),
            Self::Str(s) => s.trim().parse::<i64>().ok(),
            _ => None,
        }
    }
}

impl<'a> From<&'a str> for Arg<'a> {
    fn from(s: &'a str) -> Self {
        Self::Str(Cow::Borrowed(s))
    }
}

impl<'a> From<&'a String> for Arg<'a> {
    fn from(s: &'a String) -> Self {
        Self::Str(Cow::Borrowed(s.as_str()))
    }
}

impl<'a> From<&'a mut String> for Arg<'a> {
    fn from(s: &'a mut String) -> Self {
        Self::Str(Cow::Borrowed(s.as_str()))
    }
}

impl<'a> From<String> for Arg<'a> {
    fn from(s: String) -> Self {
        Self::Str(Cow::Owned(s))
    }
}

macro_rules! impl_int_arg {
    ($($ty:ty),* $(,)?) => {
        $(
            impl<'a> From<$ty> for Arg<'a> {
                fn from(v: $ty) -> Self {
                    Self::Int(v as i64)
                }
            }
        )*
    };
}
impl_int_arg!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);

impl<'a> From<f32> for Arg<'a> {
    fn from(v: f32) -> Self {
        Self::Float(v as f64)
    }
}

impl<'a> From<f64> for Arg<'a> {
    fn from(v: f64) -> Self {
        Self::Float(v)
    }
}

/// Look up `key` in the active locale catalogue (falling back to English, then `key`) and format
/// placeholders and plural selectors with `args`.
pub fn translate(key: &str, args: &[(&str, Arg<'_>)]) -> String {
    let loc = locale();
    let cats = catalogues();
    let msg = cats
        .get(loc.as_str())
        .and_then(|c| c.entries.get(key))
        .or_else(|| cats.get("en").and_then(|c| c.entries.get(key)));
    match msg {
        Some(pattern) => pattern.format(args),
        None => key.to_owned(),
    }
}

/// Return the translated title of a registry command in the active locale.
pub fn command_title(spec: &CommandSpec) -> String {
    let key = format!("cmd-{}-title", spec.id.replace('.', "-"));
    command_lookup(&key, &spec.title)
}

/// Return the translated description of a registry command in the active locale.
pub fn command_description(spec: &CommandSpec) -> String {
    let key = format!("cmd-{}-desc", spec.id.replace('.', "-"));
    command_lookup(&key, &spec.description)
}

fn command_lookup(key: &str, english_fallback: &str) -> String {
    let loc = locale();
    let cats = catalogues();
    if let Some(pattern) = cats.get(loc.as_str()).and_then(|c| c.entries.get(key)) {
        return pattern.format(&[]);
    }
    if loc == "qps" {
        return pseudolocalize(english_fallback);
    }
    english_fallback.to_owned()
}

fn slug(s: &str) -> String {
    s.trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// Return the translated title of an interactive tool (from `ticad-edit`) in the active locale.
pub fn tool_title(raw_title: &str) -> String {
    let key = match raw_title {
        "Vertex Editor" => "tool-vertex".to_owned(),
        "Lasso Select" => "tool-lasso".to_owned(),
        _ => format!("tool-{}", slug(raw_title)),
    };
    command_lookup(&key, raw_title)
}

fn clean_slug(s: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = true;
    for c in s.trim().to_ascii_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    if out.ends_with('-') {
        out.pop();
    }
    out
}

/// Translate a tool status hint or error from `ticad-edit` where shown in the UI.
pub fn tool_hint(hint: &str) -> String {
    if hint.is_empty() {
        return String::new();
    }
    if hint.contains('·') {
        return hint
            .split('·')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(tool_hint_part)
            .collect::<Vec<_>>()
            .join(" · ");
    }
    tool_hint_part(hint)
}

fn tool_hint_part(part: &str) -> String {
    if let Some(refs) = part.strip_prefix("Collides with ") {
        return crate::tr!(
            "tool-hint-collides-with",
            context: "Tool hint while moving: the components the moved one overlaps",
            refs = refs
        );
    }
    if let Some(rest) = part.strip_prefix("Wire bond needs net ") {
        if let Some(need) = rest.strip_suffix(", pad has no net") {
            return crate::tr!(
                "tool-hint-bond-pad-no-net",
                context: "Bonding tool refusal: the finger pad has no net",
                need = need
            );
        }
        if let Some((need, found)) = rest.split_once(", pad is on ") {
            return crate::tr!(
                "tool-hint-bond-wrong-net",
                context: "Bonding tool refusal: the finger pad is on another net",
                need = need,
                found = found
            );
        }
    }
    let key = format!("tool-hint-{}", clean_slug(part));
    command_lookup(&key, part)
}

/// Translate an overlay marker/text label from `ticad-edit` where shown on the canvas.
pub fn overlay_label(label: &str) -> String {
    if label.is_empty() || label.contains('·') {
        return label.to_owned();
    }
    let key = format!("overlay-label-{}", slug(label));
    command_lookup(&key, label)
}

/// Translate the text a tool draws on the canvas, line by line: the uncoupled-length readout of a
/// differential pair leg has words in it; other lines (offsets, measurements) pass unchanged.
pub fn overlay_text(text: &str) -> String {
    text.split('\n').map(overlay_text_line).collect::<Vec<_>>().join("\n")
}

fn overlay_text_line(line: &str) -> String {
    let Some((lengths, max)) = line.strip_prefix("Uncoupled ").and_then(|rest| rest.rsplit_once(" · ")) else {
        return line.to_owned();
    };
    match max.strip_prefix("max ") {
        Some(max) => crate::tr!(
            "overlay-uncoupled-max",
            context: "Readout while routing one leg of a differential pair: uncoupled lengths and the rule maximum",
            lengths = lengths,
            max = max
        ),
        None => crate::tr!(
            "overlay-uncoupled",
            context: "Readout while routing one leg of a differential pair: uncoupled lengths, no rule maximum",
            lengths = lengths
        ),
    }
}

/// Translate a preferences page/section name.
pub fn setting_page(page: &str) -> String {
    let key = format!("prefs-page-{}", slug(page));
    command_lookup(&key, page)
}

/// Translate a preference setting title.
pub fn setting_title(path: &str, fallback: &str) -> String {
    let key = format!("pref-{}-title", slug(path));
    command_lookup(&key, fallback)
}

/// Translate a preference setting description.
pub fn setting_description(path: &str, fallback: &str) -> String {
    if fallback.is_empty() {
        return String::new();
    }
    let key = format!("pref-{}-desc", slug(path));
    command_lookup(&key, fallback)
}

/// Translate an enum option label for a preference setting.
pub fn setting_choice(path: &str, option: &str) -> String {
    let key = format!("pref-{}-opt-{}", slug(path), slug(option));
    command_lookup(&key, option)
}

/// Translate a reflected object property section name.
pub fn property_section(section: &str) -> String {
    let key = format!("prop-section-{}", slug(section));
    command_lookup(&key, section)
}

/// Translate a reflected object property title.
pub fn property_title(name: &str, fallback: &str) -> String {
    let key = format!("prop-{}-title", slug(name));
    command_lookup(&key, fallback)
}

/// Translate an object kind name (for Object List, Query Builder, etc.).
pub fn object_kind(kind: &str) -> String {
    let mut chars = kind.chars();
    let cap = match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
        None => String::new(),
    };
    let key = format!("object-kind-{}", slug(kind));
    command_lookup(&key, &cap)
}

fn accent_qps(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'a' => 'å',
            'A' => 'Å',
            'b' => 'þ',
            'c' => 'č',
            'C' => 'Č',
            'd' => 'đ',
            'D' => 'Đ',
            'e' => 'ē',
            'E' => 'Ē',
            'g' => 'ğ',
            'G' => 'Ğ',
            'h' => 'ħ',
            'H' => 'Ħ',
            'i' => 'ī',
            'I' => 'Ī',
            'j' => 'ĵ',
            'J' => 'Ĵ',
            'k' => 'ķ',
            'K' => 'Ķ',
            'l' => 'ŀ',
            'L' => 'Ŀ',
            'n' => 'ñ',
            'N' => 'Ñ',
            'o' => 'ø',
            'O' => 'Ø',
            'r' => 'ř',
            'R' => 'Ř',
            's' => 'ş',
            'S' => 'Ş',
            't' => 'ŧ',
            'T' => 'Ŧ',
            'u' => 'ŭ',
            'U' => 'Ŭ',
            'w' => 'ŵ',
            'W' => 'Ŵ',
            'y' => 'ŷ',
            'Y' => 'Ŷ',
            'z' => 'ž',
            'Z' => 'Ž',
            other => other,
        })
        .collect()
}

/// Lengthen an English string by ~50 % for pseudo-locale layout checks (UIG-121).
fn pseudolocalize(text: &str) -> String {
    let accented = accent_qps(text);
    let extra = (text.chars().count() / 2).max(3);
    let pad: String = std::iter::repeat_n('·', extra).collect();
    format!("[{accented} {pad}]")
}

/// Translate a user-visible string with translator context and optional named arguments.
///
/// ```ignore
/// tr!("pane-board", context: "Tab title for the main board canvas")
/// tr!("live-extra-lines", context: "Suffix for omitted lines", count = n - 1)
/// ```
#[macro_export]
macro_rules! tr {
    ($key:expr, context: $ctx:expr $(, $arg:ident = $val:expr)* $(,)?) => {{
        let _ = $ctx;
        $crate::i18n::translate($key, &[$( (stringify!($arg), $crate::i18n::Arg::from($val)) ),*])
    }};
    ($key:expr $(, $arg:ident = $val:expr)* $(,)?) => {{
        $crate::i18n::translate($key, &[$( (stringify!($arg), $crate::i18n::Arg::from($val)) ),*])
    }};
}

#[derive(Debug)]
struct Catalogue {
    entries: HashMap<String, Pattern>,
}

#[derive(Debug)]
enum Pattern {
    Text(String),
    Select {
        var: String,
        variants: Vec<(String, String)>,
        default: String,
    },
}

impl Catalogue {
    fn parse(src: &str) -> Self {
        let mut entries = HashMap::new();
        let lines: Vec<&str> = src.lines().collect();
        let mut i = 0;
        while i < lines.len() {
            let line = lines[i];
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                i += 1;
                continue;
            }
            if let Some((raw_key, raw_val)) = line.split_once('=') {
                let key = raw_key.trim().to_owned();
                let val_start = raw_val.strip_prefix(' ').unwrap_or(raw_val).trim_end();
                i += 1;
                let mut body = vec![val_start];
                while i < lines.len() {
                    let next = lines[i];
                    if next.starts_with(' ') || next.starts_with('\t') || next == "}" {
                        body.push(next);
                        i += 1;
                        if next == "}" {
                            break;
                        }
                    } else {
                        break;
                    }
                }
                if !key.is_empty() {
                    entries.insert(key, Pattern::parse(&body));
                }
            } else {
                i += 1;
            }
        }
        Self { entries }
    }
}

impl Pattern {
    fn parse(lines: &[&str]) -> Self {
        let first = lines.first().copied().unwrap_or("");
        if let Some(inner) = first.trim().strip_prefix('{')
            && let Some(var) = inner.strip_suffix("->")
        {
            let var = var.trim().trim_start_matches('$').to_owned();
            let mut variants = Vec::new();
            let mut default = String::new();
            for &line in &lines[1..] {
                let t = line.trim();
                if t == "}" || t.is_empty() {
                    continue;
                }
                let (is_default, rest) = if let Some(r) = t.strip_prefix('*') {
                    (true, r)
                } else {
                    (false, t)
                };
                if let Some(rest) = rest.strip_prefix('[')
                    && let Some((tag, val)) = rest.split_once(']')
                {
                    let val = val.strip_prefix(' ').unwrap_or(val).to_owned();
                    if is_default {
                        default = val.clone();
                    }
                    variants.push((tag.trim().to_owned(), val));
                }
            }
            return Self::Select { var, variants, default };
        }
        Self::Text(lines.join("\n"))
    }

    fn format(&self, args: &[(&str, Arg<'_>)]) -> String {
        match self {
            Self::Text(tmpl) => substitute(tmpl, args),
            Self::Select { var, variants, default } => {
                let arg = args.iter().find(|(k, _)| *k == var).map(|(_, v)| v);
                let chosen = match arg.and_then(Arg::as_int) {
                    Some(n) => {
                        let exact = n.to_string();
                        let category = plural_category(n);
                        variants
                            .iter()
                            .find(|(tag, _)| tag == &exact)
                            .or_else(|| variants.iter().find(|(tag, _)| tag == category))
                            .map(|(_, v)| v.as_str())
                            .unwrap_or(default.as_str())
                    }
                    None => {
                        let s = arg.map(|a| a.as_str()).unwrap_or_default();
                        variants
                            .iter()
                            .find(|(tag, _)| tag == s.as_ref())
                            .map(|(_, v)| v.as_str())
                            .unwrap_or(default.as_str())
                    }
                };
                substitute(chosen, args)
            }
        }
    }
}

fn plural_category(n: i64) -> &'static str {
    if n == 1 { "one" } else { "other" }
}

fn substitute(tmpl: &str, args: &[(&str, Arg<'_>)]) -> String {
    let mut out = String::with_capacity(tmpl.len());
    let mut rest = tmpl;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('}') {
            let expr = after[..end].trim();
            if let Some(name) = expr.strip_prefix('$') {
                if let Some((_, val)) = args.iter().find(|(k, _)| *k == name) {
                    out.push_str(&val.as_str());
                } else {
                    out.push('{');
                    out.push_str(expr);
                    out.push('}');
                }
            } else {
                out.push('{');
                out.push_str(expr);
                out.push('}');
            }
            rest = &after[end + 1..];
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_locale_rejected_and_missing_key_falls_back() {
        assert!(!set_locale("xx"));
        assert_eq!(translate("nonexistent-key-xyz", &[]), "nonexistent-key-xyz");
    }

    #[test]
    fn command_title_falls_back_and_pseudolocalizes() {
        let mut spec = CommandSpec::new("test.example", "Example command");
        spec.description = "Runs an example.".into();
        set_locale("en");
        assert_eq!(command_title(&spec), "Example command");
        assert_eq!(command_description(&spec), "Runs an example.");
        set_locale("qps");
        let qps_title = command_title(&spec);
        assert_ne!(qps_title, "Example command");
        assert!(qps_title.len() > "Example command".len());
        set_locale("en");
    }
}
