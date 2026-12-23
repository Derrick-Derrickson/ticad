//! The XML layer of IDX files: a small namespace-aware element tree with a deterministic writer.
//!
//! Namespaces are resolved on reading, so a file may use any prefixes. In the tree every name
//! carries the usual EDMD prefix for its namespace (`foundation:`, `pdm:`, `d2:` ...), as do the
//! type names in `xsi:type` values. Comments and processing instructions are dropped. A DTD is
//! refused, so no entity is ever defined or expanded beyond the five predefined ones and
//! character references.

use std::fmt;

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

/// Deepest element nesting accepted.
const MAX_DEPTH: usize = 64;
/// Most distinct namespaces accepted in one file.
const MAX_NAMESPACES: usize = 64;
/// Most attributes accepted on one element. Checking them for repeats is quadratic.
const MAX_ATTRIBUTES: usize = 256;

const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

/// Why a file could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdxError {
    /// 1-based line of the input.
    pub line: usize,
    pub message: String,
}

impl fmt::Display for IdxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "IDX line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for IdxError {}

/// One element. It holds either child elements or text, never both.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Element>,
    pub text: String,
}

impl Element {
    pub fn new(name: impl Into<String>) -> Element {
        Element { name: name.into(), ..Element::default() }
    }

    pub fn leaf(name: impl Into<String>, text: impl Into<String>) -> Element {
        Element { name: name.into(), text: text.into(), ..Element::default() }
    }

    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// A namespace declaration of the root element. An empty prefix never occurs.
pub type Namespace = (String, String);

/// The prefixes the tree keeps for the XSI and EDMD namespaces.
const PREFIXES: [&str; 13] = [
    "xsi",
    "foundation",
    "pdm",
    "d2",
    "property",
    "computational",
    "administration",
    "external",
    "annotation",
    "grouping",
    "material",
    "text",
    "d3part",
];

/// The prefix for the XSI or a ProSTEP namespace, from the last segment of its URI, such as
/// `http://www.prostep.org/ecad-mcad/edmd/4.0/geometry.d2`. Every EDMD version has the same ones.
fn usual_prefix(uri: &str) -> Option<&'static str> {
    if uri == XSI {
        return Some("xsi");
    }
    let path = uri.strip_prefix("http://www.prostep.org/").or_else(|| uri.strip_prefix("https://www.prostep.org/"))?;
    let last = path.trim_end_matches(['/', '#']).rsplit('/').next()?;
    let last = match last {
        "geometry.d2" => "d2",
        "3dpart" => "d3part",
        name => name,
    };
    PREFIXES.iter().find(|p| **p == last).copied()
}

fn is_name_part(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn split_name(name: &str) -> Option<(&str, &str)> {
    let (prefix, local) = match name.split_once(':') {
        Some((p, l)) if is_name_part(p) => (p, l),
        Some(_) => return None,
        None => ("", name),
    };
    is_name_part(local).then_some((prefix, local))
}

fn is_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r') || (c >= ' ' && c != '\u{fffe}' && c != '\u{ffff}')
}

#[derive(Default)]
struct Parser {
    namespaces: Vec<Namespace>,
    /// Declarations in force: the file's prefix and the namespace URI.
    scope: Vec<(String, String)>,
    /// Open elements, each with the scope length to return to.
    stack: Vec<(Element, usize)>,
    root: Option<Element>,
}

impl Parser {
    fn register(&mut self, prefix: &str, uri: &str) -> Result<(), String> {
        if uri.is_empty() || uri == XML_NS || self.namespaces.iter().any(|(_, u)| u == uri) {
            return Ok(());
        }
        if self.namespaces.len() >= MAX_NAMESPACES {
            return Err(format!("more than {MAX_NAMESPACES} namespaces"));
        }
        // An official ProSTEP sample declares the prefix `3dpart`, which is not a name, so a bad
        // prefix is only an error where a name uses it.
        let taken = !is_name_part(prefix) || matches!(prefix, "xml" | "xmlns") || PREFIXES.contains(&prefix);
        let own = if taken { "ns" } else { prefix };
        let wanted = usual_prefix(uri).unwrap_or(own);
        let mut chosen = wanted.to_string();
        let mut n = 1;
        while self.namespaces.iter().any(|(p, _)| *p == chosen) {
            n += 1;
            chosen = format!("{wanted}{n}");
        }
        self.namespaces.push((chosen, uri.to_string()));
        Ok(())
    }

    /// `name` with the file's prefix replaced by the one the tree uses.
    fn resolve(&self, name: &str, is_attribute: bool) -> Result<String, String> {
        let (prefix, local) = split_name(name).ok_or_else(|| format!("invalid name {name:?}"))?;
        if prefix == "xml" {
            return Ok(name.to_string());
        }
        // An unprefixed attribute is in no namespace.
        if prefix.is_empty() && is_attribute {
            return Ok(local.to_string());
        }
        let uri = self.scope.iter().rev().find(|(p, _)| p == prefix).map(|(_, u)| u.as_str());
        match uri {
            Some(u) if !u.is_empty() => match self.namespaces.iter().find(|(_, x)| x == u) {
                Some((p, _)) => Ok(format!("{p}:{local}")),
                None => Ok(name.to_string()),
            },
            _ if prefix.is_empty() => Ok(local.to_string()),
            _ => Err(format!("undeclared namespace prefix {prefix:?}")),
        }
    }

    fn open(&mut self, start: &BytesStart<'_>) -> Result<(), String> {
        if self.stack.len() >= MAX_DEPTH {
            return Err(format!("elements nested deeper than {MAX_DEPTH}"));
        }
        if self.stack.is_empty() && self.root.is_some() {
            return Err("more than one root element".into());
        }
        let utf8 = |b: &[u8]| std::str::from_utf8(b).map(str::to_string).map_err(|e| e.to_string());
        let mark = self.scope.len();
        let mut attributes = Vec::new();
        for (i, a) in start.attributes().enumerate() {
            if i >= MAX_ATTRIBUTES {
                return Err(format!("more than {MAX_ATTRIBUTES} attributes on one element"));
            }
            let a = a.map_err(|e| format!("bad attribute: {e}"))?;
            let key = utf8(a.key.as_ref())?;
            let value = a.normalized_value(XmlVersion::Implicit1_0).map_err(|e| format!("bad attribute value: {e}"))?;
            if !value.chars().all(is_xml_char) {
                return Err("character not allowed in XML".into());
            }
            let declared = if key == "xmlns" { Some("") } else { key.strip_prefix("xmlns:") };
            match declared {
                Some(prefix) => {
                    // Only `xml` may name this namespace, and the writer declares no other prefix for it.
                    if value == XML_NS && prefix != "xml" {
                        return Err("the XML namespace is bound to another prefix".into());
                    }
                    self.register(prefix, &value)?;
                    self.scope.push((prefix.to_string(), value.into_owned()));
                }
                None => attributes.push((key, value.into_owned())),
            }
        }
        let name = self.resolve(&utf8(start.name().as_ref())?, false)?;
        let mut element = Element::new(name);
        for (key, value) in attributes {
            let key = self.resolve(&key, true)?;
            if element.attribute(&key).is_some() {
                return Err(format!("attribute {key} given twice"));
            }
            // The value of xsi:type is itself a prefixed name.
            let value = if key == "xsi:type" { self.resolve(value.trim(), false)? } else { value };
            element.attributes.push((key, value));
        }
        self.stack.push((element, mark));
        Ok(())
    }

    fn close(&mut self) -> Result<(), String> {
        let (mut element, mark) = self.stack.pop().ok_or("unexpected closing tag")?;
        self.scope.truncate(mark);
        if !element.children.is_empty() {
            if !element.text.trim().is_empty() {
                return Err(format!("{} holds both text and elements", element.name));
            }
            element.text.clear();
        }
        match self.stack.last_mut() {
            Some((parent, _)) => parent.children.push(element),
            None => self.root = Some(element),
        }
        Ok(())
    }

    fn text(&mut self, text: &str) -> Result<(), String> {
        if !text.chars().all(is_xml_char) {
            return Err("character not allowed in XML".into());
        }
        match self.stack.last_mut() {
            Some((element, _)) => element.text.push_str(text),
            None if text.trim().is_empty() => {}
            None => return Err("text outside the root element".into()),
        }
        Ok(())
    }

    fn event(&mut self, event: Event<'_>) -> Result<(), String> {
        match event {
            Event::Start(e) => self.open(&e),
            Event::Empty(e) => {
                self.open(&e)?;
                self.close()
            }
            Event::End(_) => self.close(),
            Event::Text(t) => self.text(&t.xml_content(XmlVersion::Implicit1_0).map_err(|e| e.to_string())?),
            Event::CData(t) => self.text(&t.xml_content(XmlVersion::Implicit1_0).map_err(|e| e.to_string())?),
            Event::GeneralRef(r) => {
                let c = match r.resolve_char_ref().map_err(|e| e.to_string())? {
                    Some(c) => c,
                    None => match &*r {
                        b"amp" => '&',
                        b"lt" => '<',
                        b"gt" => '>',
                        b"quot" => '"',
                        b"apos" => '\'',
                        _ => return Err("reference to an undefined entity".into()),
                    },
                };
                if self.stack.is_empty() {
                    return Err("text outside the root element".into());
                }
                self.text(c.encode_utf8(&mut [0; 4]))
            }
            Event::DocType(_) => Err("document type definitions are not accepted".into()),
            Event::Decl(d) => match d.encoding() {
                Some(Ok(name))
                    if !name.eq_ignore_ascii_case(b"utf-8") && !name.eq_ignore_ascii_case(b"us-ascii") =>
                {
                    Err("only UTF-8 files are read".into())
                }
                _ => Ok(()),
            },
            _ => Ok(()),
        }
    }
}

/// Read a file into its namespace declarations and root element.
pub fn parse(input: &[u8]) -> Result<(Vec<Namespace>, Element), IdxError> {
    let line_at = |offset: usize| input[..offset.min(input.len())].iter().filter(|&&b| b == b'\n').count() + 1;
    let fail = |offset: usize, message: String| IdxError { line: line_at(offset), message };
    let source = std::str::from_utf8(input).map_err(|e| fail(e.valid_up_to(), "not valid UTF-8".into()))?;
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut reader = Reader::from_str(source);
    let mut parser = Parser::default();
    loop {
        let offset = usize::try_from(reader.buffer_position()).unwrap_or(usize::MAX);
        match reader.read_event() {
            Err(e) => return Err(fail(offset, e.to_string())),
            Ok(Event::Eof) => break,
            Ok(event) => parser.event(event).map_err(|m| fail(offset, m))?,
        }
    }
    match parser.root {
        Some(root) if parser.stack.is_empty() => Ok((parser.namespaces, root)),
        _ => Err(fail(input.len(), "the file ends before the root element is closed".into())),
    }
}

fn escape(out: &mut String, text: &str, in_attribute: bool) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if in_attribute => out.push_str("&quot;"),
            '\r' => out.push_str("&#13;"),
            '\n' if in_attribute => out.push_str("&#10;"),
            '\t' if in_attribute => out.push_str("&#9;"),
            c => out.push(c),
        }
    }
}

fn write_attribute(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    escape(out, value, true);
    out.push('"');
}

fn write_element(out: &mut String, element: &Element, namespaces: &[Namespace], depth: usize) {
    let indent = |out: &mut String, depth: usize| out.extend(std::iter::repeat_n("  ", depth));
    indent(out, depth);
    out.push('<');
    out.push_str(&element.name);
    for (prefix, uri) in namespaces {
        write_attribute(out, &format!("xmlns:{prefix}"), uri);
    }
    for (name, value) in &element.attributes {
        write_attribute(out, name, value);
    }
    if element.children.is_empty() && element.text.is_empty() {
        out.push_str("/>\n");
        return;
    }
    out.push('>');
    if element.children.is_empty() {
        escape(out, &element.text, false);
    } else {
        out.push('\n');
        for child in &element.children {
            write_element(out, child, &[], depth + 1);
        }
        indent(out, depth);
    }
    out.push_str("</");
    out.push_str(&element.name);
    out.push_str(">\n");
}

/// Write a tree as UTF-8 XML. Equal trees give equal bytes.
pub fn write(namespaces: &[Namespace], root: &Element) -> Vec<u8> {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    write_element(&mut out, root, namespaces, 0);
    out.into_bytes()
}
