//! X3D (`.x3d`, XML encoding) component models.
//!
//! Elements are the VRML nodes of [`crate::vrml`], so both formats share the conversion to a
//! [`Mesh`] and its limits. `IndexedTriangleSet` and `TriangleSet` are read as well. No external
//! file or DTD is ever opened.

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

use crate::mesh::Mesh;
use crate::vrml::{self, Kind, LoadOptions, MAX_DEPTH, ModelError, Scene, error};

/// Reads an X3D model.
pub fn load(bytes: &[u8], options: &LoadOptions) -> Result<Mesh, ModelError> {
    vrml::check_size(bytes)?;
    let text = String::from_utf8_lossy(bytes);
    let mut reader = Reader::from_str(&text);
    let mut lines = Lines { text: text.as_bytes(), offset: 0, line: 1 };
    let mut scene = Scene::default();
    // Open elements: node and DEF name.
    let mut open: Vec<(usize, Option<String>)> = Vec::new();
    loop {
        let start = lines.at(reader.buffer_position());
        let event = match reader.read_event() {
            Ok(event) => event,
            Err(e) => return Err(error(lines.at(reader.error_position()), format!("malformed XML: {e}"))),
        };
        match event {
            Event::Start(e) => {
                if open.len() >= MAX_DEPTH {
                    return Err(error(start, "nodes are nested too deeply"));
                }
                let element = element(&mut scene, &e, start, open.last().map(|o| o.0))?;
                match element {
                    Some(node) => open.push(node),
                    // A USE element: its content is ignored.
                    None => {
                        if let Err(e) = reader.read_to_end(e.name()) {
                            return Err(error(start, format!("malformed XML: {e}")));
                        }
                    }
                }
            }
            Event::Empty(e) => {
                if let Some((node, Some(name))) = element(&mut scene, &e, start, open.last().map(|o| o.0))? {
                    scene.define(&name, node);
                }
            }
            Event::End(_) => {
                if let Some((node, Some(name))) = open.pop() {
                    scene.define(&name, node);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let end = lines.at(text.len() as u64);
    if !open.is_empty() {
        return Err(error(end, "unexpected end of file"));
    }
    if scene.roots.is_empty() {
        return Err(error(end, "no <X3D> element"));
    }
    vrml::build(&scene, options)
}

/// Line numbers for increasing byte offsets, counted once over the file.
struct Lines<'a> {
    text: &'a [u8],
    offset: usize,
    line: u32,
}

impl Lines<'_> {
    fn at(&mut self, offset: u64) -> u32 {
        let offset = usize::try_from(offset).unwrap_or(usize::MAX).min(self.text.len());
        if offset > self.offset {
            self.line += self.text[self.offset..offset].iter().filter(|&&b| b == b'\n').count() as u32;
            self.offset = offset;
        }
        self.line
    }
}

/// Adds one element to the scene and its parent. `None` for a `USE`, which has no content.
fn element(
    scene: &mut Scene,
    start: &BytesStart,
    line: u32,
    parent: Option<usize>,
) -> Result<Option<(usize, Option<String>)>, ModelError> {
    let tag = String::from_utf8_lossy(start.name().as_ref()).into_owned();
    if parent.is_none() && (tag != "X3D" || !scene.roots.is_empty()) {
        return Err(error(line, "the root element must be a single <X3D>"));
    }
    let mut attributes = Vec::new();
    let (mut def, mut used, mut proxy) = (None, None, false);
    // The duplicate-name check is quadratic in the number of attributes; a repeat just wins.
    for attribute in start.attributes().with_checks(false) {
        let attribute = attribute.map_err(|e| error(line, format!("malformed attribute: {e}")))?;
        let value = attribute
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|e| error(line, format!("malformed attribute: {e}")))?;
        match attribute.key.as_ref() {
            b"DEF" => def = Some(value.into_owned()),
            b"USE" => used = Some(value.into_owned()),
            b"containerField" => proxy = value == "proxy",
            key => {
                if let Some(field) = std::str::from_utf8(key).ok().and_then(vrml::known_field) {
                    let numbers = value
                        .split(|c: char| c.is_whitespace() || c == ',')
                        .filter(|word| !word.is_empty())
                        .map(|word| vrml::number(word, line))
                        .collect::<Result<Vec<_>, _>>()?;
                    attributes.push((field, numbers));
                }
            }
        }
    }
    let node = match &used {
        Some(name) => scene.lookup(name, line)?,
        None => {
            let node = scene.add(Kind::from_name(&tag), line)?;
            for (field, numbers) in attributes {
                scene.set(node, field, line, numbers);
            }
            node
        }
    };
    match parent {
        Some(parent) if !proxy => scene.attach(parent, node),
        Some(_) => {}
        None => scene.roots.push(node),
    }
    Ok(used.is_none().then_some((node, def)))
}
