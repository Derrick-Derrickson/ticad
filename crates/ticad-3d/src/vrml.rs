//! VRML 2.0 (`.wrl`) component models.
//!
//! The scene graph and its conversion to a [`Mesh`] live here too and are shared with
//! [`crate::x3d`], which is the XML encoding of the same nodes.
//!
//! Read: grouping nodes, `Transform`, `Switch`, `LOD` (first level), `Shape`, `IndexedFaceSet`,
//! `Material` diffuse colour and transparency, `DEF`/`USE`. Other nodes (primitives, lines,
//! textures, per-vertex colours, `Inline`) are skipped; `PROTO` is an error.
//!
//! The input is untrusted: size, node count, nesting, output size and total work are all limited.

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use crate::mesh::{Material, Mesh};

/// Scale for models in the KiCad library convention (one unit is 0.1 inch), giving millimetres.
pub const KICAD_SCALE: f64 = 2.54;

pub(crate) const MAX_BYTES: usize = 64 << 20;
pub(crate) const MAX_DEPTH: usize = 64;
const MAX_NODES: usize = 1 << 20;
const MAX_OUTPUT: usize = 4 << 20;
const MAX_WORK: usize = 100_000_000;
const MAX_CONCAVE: usize = 4096;

/// How to read a model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoadOptions {
    /// Factor applied to every coordinate, after the model's own transforms.
    pub scale: f64,
}

impl Default for LoadOptions {
    /// Coordinates as written in the file.
    fn default() -> Self {
        LoadOptions { scale: 1.0 }
    }
}

/// Why a model could not be read. `line` is 1-based; 0 means no line applies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelError {
    pub line: u32,
    pub message: String,
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            0 => f.write_str(&self.message),
            line => write!(f, "line {line}: {}", self.message),
        }
    }
}

impl std::error::Error for ModelError {}

pub(crate) fn error(line: u32, message: impl Into<String>) -> ModelError {
    ModelError { line, message: message.into() }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Group,
    Transform,
    Switch,
    Lod,
    Shape,
    Appearance,
    Material,
    IndexedFaceSet,
    IndexedTriangleSet,
    TriangleSet,
    Coordinate,
    Other,
}

impl Kind {
    pub(crate) fn from_name(name: &str) -> Kind {
        match name {
            "Group" | "Anchor" | "Billboard" | "Collision" | "StaticGroup" | "X3D" | "Scene" => Kind::Group,
            "Transform" => Kind::Transform,
            "Switch" => Kind::Switch,
            "LOD" => Kind::Lod,
            "Shape" => Kind::Shape,
            "Appearance" => Kind::Appearance,
            "Material" => Kind::Material,
            "IndexedFaceSet" => Kind::IndexedFaceSet,
            "IndexedTriangleSet" => Kind::IndexedTriangleSet,
            "TriangleSet" => Kind::TriangleSet,
            "Coordinate" => Kind::Coordinate,
            _ => Kind::Other,
        }
    }
}

/// The fields that are kept; all others are read and dropped. Booleans are stored as 0 or 1.
pub(crate) fn known_field(name: &str) -> Option<&'static str> {
    const FIELDS: [&str; 13] = [
        "point", "coordIndex", "index", "diffuseColor", "transparency", "translation", "rotation", "scale",
        "center", "scaleOrientation", "whichChoice", "ccw", "convex",
    ];
    FIELDS.into_iter().find(|f| *f == name)
}

struct Node {
    kind: Kind,
    line: u32,
    fields: BTreeMap<&'static str, (u32, Vec<f64>)>,
    children: Vec<usize>,
}

/// Nodes in an arena. A `USE` is a second reference to an index. Names are bound when their node
/// is complete, so the graph has no cycles.
#[derive(Default)]
pub(crate) struct Scene {
    nodes: Vec<Node>,
    names: HashMap<String, usize>,
    pub(crate) roots: Vec<usize>,
}

impl Scene {
    pub(crate) fn add(&mut self, kind: Kind, line: u32) -> Result<usize, ModelError> {
        if self.nodes.len() >= MAX_NODES {
            return Err(error(line, "too many nodes"));
        }
        self.nodes.push(Node { kind, line, fields: BTreeMap::new(), children: Vec::new() });
        Ok(self.nodes.len() - 1)
    }

    pub(crate) fn set(&mut self, node: usize, field: &'static str, line: u32, values: Vec<f64>) {
        self.nodes[node].fields.insert(field, (line, values));
    }

    pub(crate) fn attach(&mut self, parent: usize, child: usize) {
        self.nodes[parent].children.push(child);
    }

    pub(crate) fn define(&mut self, name: &str, node: usize) {
        self.names.insert(name.to_owned(), node);
    }

    pub(crate) fn lookup(&self, name: &str, line: u32) -> Result<usize, ModelError> {
        self.names.get(name).copied().ok_or_else(|| error(line, format!("USE of undefined name '{}'", name.chars().take(32).collect::<String>())))
    }

    fn child(&self, node: usize, kinds: &[Kind]) -> Option<usize> {
        self.nodes[node].children.iter().copied().find(|&c| kinds.contains(&self.nodes[c].kind))
    }

    fn values(&self, node: usize, field: &str) -> Option<(u32, &[f64])> {
        self.nodes[node].fields.get(field).map(|(line, v)| (*line, v.as_slice()))
    }

    /// A field of exactly `N` numbers, or `default` when absent.
    fn fixed<const N: usize>(&self, node: usize, field: &str, default: [f64; N]) -> Result<[f64; N], ModelError> {
        match self.values(node, field) {
            None => Ok(default),
            Some((line, v)) => v.try_into().map_err(|_| error(line, format!("{field} needs {N} values"))),
        }
    }

    fn flag(&self, node: usize, field: &str) -> Result<bool, ModelError> {
        Ok(self.fixed(node, field, [1.0])?[0] != 0.0)
    }
}

pub(crate) fn number(text: &str, line: u32) -> Result<f64, ModelError> {
    match text {
        "TRUE" | "true" => Ok(1.0),
        "FALSE" | "false" => Ok(0.0),
        _ => match text.parse::<f64>() {
            Ok(v) if v.is_finite() => Ok(v),
            _ => Err(error(line, format!("invalid number '{}'", text.chars().take(32).collect::<String>()))),
        },
    }
}

/// Reads a VRML 2.0 model.
pub fn load(bytes: &[u8], options: &LoadOptions) -> Result<Mesh, ModelError> {
    check_size(bytes)?;
    let text = String::from_utf8_lossy(bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    if !text.starts_with("#VRML V2.0") {
        return Err(error(1, "not a VRML 2.0 file (missing '#VRML V2.0' header)"));
    }
    let mut parser = Parser { lexer: Lexer { rest: text, line: 1 }, scene: Scene::default(), peeked: None };
    parser.file()?;
    build(&parser.scene, options)
}

pub(crate) fn check_size(bytes: &[u8]) -> Result<(), ModelError> {
    if bytes.len() > MAX_BYTES { Err(error(0, "model file is too large")) } else { Ok(()) }
}

#[derive(Clone, Copy)]
enum Token<'a> {
    Open,
    Close,
    ListOpen,
    ListClose,
    Str,
    Word(&'a str),
    End,
}

struct Lexer<'a> {
    rest: &'a str,
    line: u32,
}

fn is_separator(c: char) -> bool {
    c.is_whitespace() || c == ',' || c == '\0'
}

impl<'a> Lexer<'a> {
    fn next(&mut self) -> Result<(Token<'a>, u32), ModelError> {
        loop {
            let c = self.rest.chars().next();
            match c {
                Some('#') => {
                    let end = self.rest.find(['\n', '\r']).unwrap_or(self.rest.len());
                    self.rest = &self.rest[end..];
                }
                Some(c) if is_separator(c) => {
                    self.line += u32::from(c == '\n');
                    self.rest = &self.rest[c.len_utf8()..];
                }
                _ => break,
            }
        }
        let line = self.line;
        let (token, len) = match self.rest.chars().next() {
            None => (Token::End, 0),
            Some('{') => (Token::Open, 1),
            Some('}') => (Token::Close, 1),
            Some('[') => (Token::ListOpen, 1),
            Some(']') => (Token::ListClose, 1),
            Some('"') => (Token::Str, self.string_len()?),
            Some(_) => {
                let end = self.rest.find(|c| is_separator(c) || "{}[]\"#".contains(c)).unwrap_or(self.rest.len());
                (Token::Word(&self.rest[..end]), end)
            }
        };
        self.rest = &self.rest[len..];
        Ok((token, line))
    }

    /// Length of the quoted string at the start of `rest`, counting its newlines.
    fn string_len(&mut self) -> Result<usize, ModelError> {
        let start = self.line;
        let mut escaped = false;
        for (i, c) in self.rest.char_indices().skip(1) {
            self.line += u32::from(c == '\n');
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => return Ok(i + 1),
                _ => {}
            }
        }
        Err(error(start, "unterminated string"))
    }
}

fn is_number(word: &str) -> bool {
    matches!(word, "TRUE" | "FALSE") || word.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c))
}

struct Parser<'a> {
    lexer: Lexer<'a>,
    scene: Scene,
    peeked: Option<(Token<'a>, u32)>,
}

impl<'a> Parser<'a> {
    fn next(&mut self) -> Result<(Token<'a>, u32), ModelError> {
        match self.peeked.take() {
            Some(t) => Ok(t),
            None => self.lexer.next(),
        }
    }

    fn peek(&mut self) -> Result<(Token<'a>, u32), ModelError> {
        let t = self.next()?;
        self.peeked = Some(t);
        Ok(t)
    }

    fn word(&mut self) -> Result<(&'a str, u32), ModelError> {
        match self.next()? {
            (Token::Word(w), line) => Ok((w, line)),
            (Token::End, line) => Err(error(line, "unexpected end of file")),
            (_, line) => Err(error(line, "expected a name")),
        }
    }

    fn file(&mut self) -> Result<(), ModelError> {
        loop {
            match self.next()? {
                (Token::End, _) => return Ok(()),
                (Token::Word("ROUTE"), _) => self.route()?,
                (Token::Word(w), line) => {
                    let node = self.node(w, line, 0)?;
                    self.scene.roots.push(node);
                }
                (_, line) => return Err(error(line, "expected a node")),
            }
        }
    }

    /// `ROUTE a.out TO b.in`: animation wiring, ignored.
    fn route(&mut self) -> Result<(), ModelError> {
        for _ in 0..3 {
            self.word()?;
        }
        Ok(())
    }

    /// A node statement whose first word has been read.
    fn node(&mut self, first: &'a str, line: u32, depth: usize) -> Result<usize, ModelError> {
        if depth >= MAX_DEPTH {
            return Err(error(line, "nodes are nested too deeply"));
        }
        let (name, type_name) = match first {
            "USE" => {
                let (name, line) = self.word()?;
                return self.scene.lookup(name, line);
            }
            "DEF" => (Some(self.word()?.0), self.word()?.0),
            "PROTO" | "EXTERNPROTO" => return Err(error(line, "PROTO is not supported")),
            other => (None, other),
        };
        match self.next()? {
            (Token::Open, _) => {}
            (_, line) => return Err(error(line, format!("expected '{{' after '{}'", type_name.chars().take(32).collect::<String>()))),
        }
        let node = self.scene.add(Kind::from_name(type_name), line)?;
        loop {
            match self.next()? {
                (Token::Close, _) => break,
                (Token::Word("ROUTE"), _) => self.route()?,
                (Token::Word(field), line) => self.value(node, field, line, depth)?,
                (Token::End, line) => return Err(error(line, "unexpected end of file")),
                (_, line) => return Err(error(line, "expected a field name or '}'")),
            }
        }
        if let Some(name) = name {
            self.scene.define(name, node);
        }
        Ok(node)
    }

    fn value(&mut self, node: usize, field: &str, line: u32, depth: usize) -> Result<(), ModelError> {
        // A Collision proxy is collision geometry, not something to draw.
        let keep = field != "proxy";
        let known = known_field(field);
        let mut numbers = Vec::new();
        match self.next()? {
            (Token::ListOpen, _) => loop {
                match self.next()? {
                    (Token::ListClose, _) => break,
                    (Token::Str, _) => {}
                    (Token::Word(w), line) if is_number(w) => {
                        if known.is_some() {
                            numbers.push(number(w, line)?);
                        }
                    }
                    (Token::Word(w), line) => {
                        let child = self.node(w, line, depth + 1)?;
                        if keep {
                            self.scene.attach(node, child);
                        }
                    }
                    (Token::End, line) => return Err(error(line, "unexpected end of file")),
                    (_, line) => return Err(error(line, "unexpected bracket in list")),
                }
            },
            (Token::Word("NULL"), _) => return Ok(()),
            (Token::Word(w), line) if is_number(w) => {
                let mut next = Some((w, line));
                while let Some((w, line)) = next {
                    if known.is_some() {
                        numbers.push(number(w, line)?);
                    }
                    next = match self.peek()? {
                        (Token::Word(w), line) if is_number(w) => {
                            self.next()?;
                            Some((w, line))
                        }
                        _ => None,
                    };
                }
            }
            (Token::Word(w), line) => {
                let child = self.node(w, line, depth + 1)?;
                if keep {
                    self.scene.attach(node, child);
                }
                return Ok(());
            }
            (Token::Str, _) => return Ok(()),
            (Token::End, line) => return Err(error(line, "unexpected end of file")),
            (_, line) => return Err(error(line, format!("field has no value: '{}'", field.chars().take(32).collect::<String>()))),
        }
        if let Some(field) = known {
            self.scene.set(node, field, line, numbers);
        }
        Ok(())
    }
}

/// An affine transform: three rows of a 3x3 matrix and a translation column.
type Affine = [[f64; 4]; 3];

const IDENTITY: Affine = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

fn then(outer: &Affine, inner: &Affine) -> Affine {
    let mut out = [[0.0; 4]; 3];
    for r in 0..3 {
        for c in 0..4 {
            out[r][c] = (0..3).map(|k| outer[r][k] * inner[k][c]).sum();
        }
        out[r][3] += outer[r][3];
    }
    out
}

fn apply(m: &Affine, p: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3])
}

fn determinant(m: &Affine) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

fn translation(t: [f64; 3]) -> Affine {
    let mut m = IDENTITY;
    for r in 0..3 {
        m[r][3] = t[r];
    }
    m
}

/// Rotation by `angle` radians about `(x, y, z)`; identity for a zero axis.
fn rotation([x, y, z, angle]: [f64; 4]) -> Affine {
    let len = (x * x + y * y + z * z).sqrt();
    if len == 0.0 || !len.is_finite() {
        return IDENTITY;
    }
    let (x, y, z) = (x / len, y / len, z / len);
    let (s, c) = angle.sin_cos();
    let t = 1.0 - c;
    [
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y, 0.0],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x, 0.0],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c, 0.0],
    ]
}

/// The matrix of a `Transform` node: T C R SR S -SR -C, as the VRML specification gives it.
fn local_transform(scene: &Scene, node: usize) -> Result<Affine, ModelError> {
    let t = scene.fixed(node, "translation", [0.0; 3])?;
    let c = scene.fixed(node, "center", [0.0; 3])?;
    let r = scene.fixed(node, "rotation", [0.0, 0.0, 1.0, 0.0])?;
    let s = scene.fixed(node, "scale", [1.0; 3])?;
    let so = scene.fixed(node, "scaleOrientation", [0.0, 0.0, 1.0, 0.0])?;
    let mut scaling = IDENTITY;
    for i in 0..3 {
        scaling[i][i] = s[i];
    }
    let parts = [
        translation(t),
        translation(c),
        rotation(r),
        rotation(so),
        scaling,
        rotation([so[0], so[1], so[2], -so[3]]),
        translation([-c[0], -c[1], -c[2]]),
    ];
    Ok(parts.iter().fold(IDENTITY, |m, p| then(&m, p)))
}

struct Builder<'a> {
    scene: &'a Scene,
    scale: f64,
    mesh: Mesh,
    materials: HashMap<[u32; 4], u32>,
    work: usize,
}

/// Flattens a scene to a mesh. Vertex order follows the traversal, then each coordinate list.
pub(crate) fn build(scene: &Scene, options: &LoadOptions) -> Result<Mesh, ModelError> {
    if !(options.scale.is_finite() && options.scale > 0.0) {
        return Err(error(0, "scale must be a positive number"));
    }
    let mut builder = Builder { scene, scale: options.scale, mesh: Mesh::default(), materials: HashMap::new(), work: 0 };
    for &root in &scene.roots {
        builder.visit(root, &IDENTITY, 0)?;
    }
    Ok(builder.mesh)
}

impl Builder<'_> {
    fn charge(&mut self, amount: usize, line: u32) -> Result<(), ModelError> {
        self.work = self.work.saturating_add(amount);
        if self.work > MAX_WORK { Err(error(line, "model is too complex")) } else { Ok(()) }
    }

    fn visit(&mut self, index: usize, transform: &Affine, depth: usize) -> Result<(), ModelError> {
        let scene = self.scene;
        let node = &scene.nodes[index];
        self.charge(1 + node.children.len(), node.line)?;
        // USE can chain nodes deeper than the parser's nesting limit.
        if depth >= MAX_DEPTH {
            return Err(error(node.line, "nodes are nested too deeply"));
        }
        let mut transform = *transform;
        let children: &[usize] = match node.kind {
            Kind::Group => &node.children,
            Kind::Transform => {
                transform = then(&transform, &local_transform(scene, index)?);
                &node.children
            }
            Kind::Lod => node.children.get(..1).unwrap_or_default(),
            Kind::Switch => {
                let choice = scene.fixed(index, "whichChoice", [-1.0])?[0];
                let chosen = if choice >= 0.0 { node.children.get(choice as usize..) } else { None };
                chosen.and_then(|c| c.get(..1)).unwrap_or_default()
            }
            Kind::Shape => return self.shape(index, &transform),
            _ => return Ok(()),
        };
        for &child in children {
            self.visit(child, &transform, depth + 1)?;
        }
        Ok(())
    }

    fn material(&mut self, shape: usize) -> Result<u32, ModelError> {
        let scene = self.scene;
        let mut material = Material::default();
        let appearance = scene.child(shape, &[Kind::Appearance]);
        if let Some(a) = appearance {
            self.charge(scene.nodes[a].children.len(), scene.nodes[a].line)?;
        }
        let found = appearance.and_then(|a| scene.child(a, &[Kind::Material]));
        if let Some(m) = found {
            let unit = |v: f64| v.clamp(0.0, 1.0) as f32;
            material.diffuse = scene.fixed(m, "diffuseColor", [0.8; 3])?.map(unit);
            material.transparency = unit(scene.fixed(m, "transparency", [0.0])?[0]);
        }
        let [r, g, b] = material.diffuse.map(f32::to_bits);
        let next = self.mesh.materials.len() as u32;
        let id = *self.materials.entry([r, g, b, material.transparency.to_bits()]).or_insert(next);
        if id == next {
            self.mesh.materials.push(material);
        }
        Ok(id)
    }

    fn shape(&mut self, shape: usize, transform: &Affine) -> Result<(), ModelError> {
        let scene = self.scene;
        let kinds = [Kind::IndexedFaceSet, Kind::IndexedTriangleSet, Kind::TriangleSet];
        let Some(geometry) = scene.child(shape, &kinds) else { return Ok(()) };
        let node = &scene.nodes[geometry];
        // Charged before the search: a long child list may hold no coordinates and be used often.
        self.charge(node.children.len(), node.line)?;
        let Some(coordinate) = scene.child(geometry, &[Kind::Coordinate]) else { return Ok(()) };
        let (point_line, points) = scene.values(coordinate, "point").unwrap_or((node.line, &[]));
        if points.len() % 3 != 0 {
            return Err(error(point_line, "point count is not a multiple of 3"));
        }
        let count = points.len() / 3;
        let index_field = if node.kind == Kind::IndexedFaceSet { "coordIndex" } else { "index" };
        let (line, indices) = scene.values(geometry, index_field).unwrap_or((node.line, &[]));
        self.charge(count + indices.len(), line)?;

        let checked = |v: f64| -> Result<usize, ModelError> {
            if v >= 0.0 && v.fract() == 0.0 && v < count as f64 {
                Ok(v as usize)
            } else {
                Err(error(line, format!("index {v} is outside the {count} points")))
            }
        };
        // How many more triangles the mesh may take. Checked before each list grows.
        let room = MAX_OUTPUT.saturating_sub(self.mesh.triangles.len());
        let full = || error(line, "model has too many triangles");
        let mut triangles: Vec<[usize; 3]> = Vec::new();
        match node.kind {
            Kind::IndexedFaceSet => {
                let convex = scene.flag(geometry, "convex")?;
                for face in indices.split(|&v| v == -1.0) {
                    // A face of n vertices gives at most n - 2 triangles.
                    if face.len().saturating_sub(2) > room - triangles.len() {
                        return Err(full());
                    }
                    let face = face.iter().map(|&v| checked(v)).collect::<Result<Vec<_>, _>>()?;
                    if face.len() < 3 {
                        continue;
                    }
                    if convex || face.len() == 3 {
                        triangles.extend((1..face.len() - 1).map(|i| [face[0], face[i], face[i + 1]]));
                    } else {
                        self.clip_ears(face, points, line, &mut triangles)?;
                    }
                }
            }
            Kind::IndexedTriangleSet => {
                if indices.len() / 3 > room {
                    return Err(full());
                }
                for t in indices.as_chunks::<3>().0 {
                    triangles.push([checked(t[0])?, checked(t[1])?, checked(t[2])?]);
                }
            }
            _ => {
                if count / 3 > room {
                    return Err(full());
                }
                triangles.extend((0..count / 3).map(|i| [3 * i, 3 * i + 1, 3 * i + 2]));
            }
        }
        if triangles.is_empty() {
            return Ok(());
        }

        // Only the referenced points are emitted: shapes often share one large coordinate list.
        let mut remap = vec![u32::MAX; count];
        for &i in triangles.iter().flatten() {
            remap[i] = 0;
        }
        let used = remap.iter().filter(|&&r| r == 0).count();
        if self.mesh.positions.len() + used > MAX_OUTPUT {
            return Err(full());
        }
        for (i, slot) in remap.iter_mut().enumerate() {
            if *slot == 0 {
                let p = apply(transform, [points[3 * i], points[3 * i + 1], points[3 * i + 2]]).map(|v| v * self.scale);
                if !p.iter().all(|v| v.is_finite()) {
                    return Err(error(point_line, "coordinate is out of range"));
                }
                *slot = self.mesh.positions.len() as u32;
                self.mesh.positions.push(p);
            }
        }
        let flip = !scene.flag(geometry, "ccw")? ^ (determinant(transform) < 0.0);
        let material = self.material(shape)?;
        for [a, b, c] in triangles {
            let (b, c) = if flip { (c, b) } else { (b, c) };
            self.mesh.triangles.push([remap[a], remap[b], remap[c]]);
            self.mesh.triangle_materials.push(material);
        }
        Ok(())
    }

    /// Triangulates a concave polygon, keeping its winding.
    fn clip_ears(
        &mut self,
        mut face: Vec<usize>,
        points: &[f64],
        line: u32,
        out: &mut Vec<[usize; 3]>,
    ) -> Result<(), ModelError> {
        if face.len() > MAX_CONCAVE {
            return Err(error(line, "concave face has too many vertices"));
        }
        let at = |i: usize| [points[3 * i], points[3 * i + 1], points[3 * i + 2]];
        // Newell's normal picks the axis to drop and the polygon's orientation in that plane.
        let mut normal = [0.0; 3];
        for (k, &i) in face.iter().enumerate() {
            let (a, b) = (at(i), at(face[(k + 1) % face.len()]));
            for (axis, sum) in normal.iter_mut().enumerate() {
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                *sum += (a[u] - b[u]) * (a[v] + b[v]);
            }
        }
        let drop = (0..3).max_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs())).unwrap_or(2);
        let (u, v) = ((drop + 1) % 3, (drop + 2) % 3);
        let sign = normal[drop].signum();
        let turn = |a: usize, b: usize, c: usize| {
            let (a, b, c) = (at(a), at(b), at(c));
            sign * ((b[u] - a[u]) * (c[v] - a[v]) - (b[v] - a[v]) * (c[u] - a[u]))
        };
        while face.len() > 3 {
            let n = face.len();
            let mut ear = None;
            for k in 0..n {
                self.charge(n, line)?;
                let (a, b, c) = (face[(k + n - 1) % n], face[k], face[(k + 1) % n]);
                let empty = || {
                    face.iter().all(|&p| {
                        p == a || p == b || p == c || turn(a, b, p) < 0.0 || turn(b, c, p) < 0.0 || turn(c, a, p) < 0.0
                    })
                };
                if turn(a, b, c) > 0.0 && empty() {
                    out.push([a, b, c]);
                    ear = Some(k);
                    break;
                }
            }
            // A self-intersecting or degenerate polygon has no ear: fan what is left.
            let Some(k) = ear else { break };
            face.remove(k);
        }
        out.extend((1..face.len() - 1).map(|i| [face[0], face[i], face[i + 1]]));
        Ok(())
    }
}
