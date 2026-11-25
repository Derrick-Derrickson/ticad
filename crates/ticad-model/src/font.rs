//! Outline fonts (REQ_LIB_048): the faces of the platform font directories and of listed files,
//! found by family name and style; text shaped with harfrust; glyph outlines flattened to polygons
//! within [`FLATTEN_ERR`]; and the tessellation of each (face, string, size) cached.
//!
//! A text item holds only the family name, never a file path. A family that is not found, and a
//! knocked-out text, fall back to the stroke font with a note.
//!
//! Determinism: the index is sorted by (family, path), so the face chosen for a family and style
//! does not depend on directory order. Threading: the caches live in the [`FontDb`] the caller
//! owns, not in a global. They are locked for short periods and must not be used from inside a
//! rayon task (ARCH_CORE_009 rule 2): tessellate before a fan-out, or on a worker thread.
//! [`FontDb::prepare`] scans the directories ahead of the first lookup.

use crate::annot::text::{HAlign, TextItem, VAlign};
use crate::units::{Nm, Point};
use std::collections::HashMap;
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Chord tolerance for flattened curves, nm (the arc tolerance of ticad-geom).
pub const FLATTEN_ERR: f64 = 1_000.0;

/// Faces kept parsed at once, and tessellations kept at once (least recently used go first).
const FACE_CACHE: usize = 16;
const OUTLINE_CACHE: usize = 256;

/// The bytes of one font file and its identity.
pub struct FontFace {
    /// The first family name of the face.
    pub family: String,
    id: u64,
    weight: u16,
    italic: bool,
    data: Vec<u8>,
}

impl FontFace {
    fn parse(data: Vec<u8>) -> Option<FontFace> {
        let (family, weight, italic) = {
            let face = ttf_parser::Face::parse(&data, 0).ok()?;
            (family_names(&face).into_iter().next()?, face.weight().to_number(), face.is_italic())
        };
        let id = fnv(&data);
        Some(FontFace { family, id, weight, italic, data })
    }

    /// The OS/2 weight class (400 regular, 700 bold).
    pub fn weight(&self) -> u16 {
        self.weight
    }

    /// Whether the face is an italic (slanted design) rather than upright.
    pub fn is_italic(&self) -> bool {
        self.italic
    }
}

/// One face in the index: its family name (lower case), file and style from the OS/2 table.
struct Entry {
    family: String,
    path: PathBuf,
    weight: u16,
    italic: bool,
}

/// The parsed faces and the tessellations, both bounded.
struct Cache {
    faces: Lru<PathBuf, Arc<FontFace>>,
    outlines: Lru<(u64, String, Nm), Arc<Outline>>,
}

/// The fonts searched by name: files and directories (scanned recursively, four levels deep).
/// The file index is built on the first lookup, or by [`FontDb::prepare`].
pub struct FontDb {
    sources: Vec<PathBuf>,
    index: OnceLock<Vec<Entry>>,
    cache: Mutex<Cache>,
}

impl FontDb {
    pub fn new(sources: Vec<PathBuf>) -> FontDb {
        let cache = Cache { faces: Lru::new(FACE_CACHE), outlines: Lru::new(OUTLINE_CACHE) };
        FontDb { sources, index: OnceLock::new(), cache: Mutex::new(cache) }
    }

    /// A database with no fonts: every outline request falls back to the stroke font.
    pub fn none() -> FontDb {
        FontDb::new(Vec::new())
    }

    /// The fonts of the platform's font directories. The first use scans them, so call
    /// [`FontDb::prepare`] on a worker thread at start-up.
    pub fn system() -> &'static FontDb {
        static DB: OnceLock<FontDb> = OnceLock::new();
        DB.get_or_init(|| FontDb::new(ticad_platform::system_font_dirs()))
    }

    /// Scans the sources now, so that a later lookup on the UI thread does not.
    pub fn prepare(&self) {
        self.index();
    }

    fn index(&self) -> &[Entry] {
        self.index.get_or_init(|| {
            let mut files = Vec::new();
            for s in &self.sources {
                collect(s, 0, &mut files);
            }
            files.sort();
            files.dedup();
            let mut out = Vec::new();
            for f in files {
                let Ok(data) = std::fs::read(&f) else { continue };
                let Ok(face) = ttf_parser::Face::parse(&data, 0) else { continue };
                let (weight, italic) = (face.weight().to_number(), face.is_italic());
                for family in family_names(&face) {
                    out.push(Entry { family: family.to_lowercase(), path: f.clone(), weight, italic });
                }
            }
            out.sort_by(|a, b| (&a.family, &a.path).cmp(&(&b.family, &b.path)));
            out
        })
    }

    /// The face of a family name (case-insensitive) for a bold and/or italic style. Among the
    /// faces of the family the one with the matching italic flag is preferred, then the nearest
    /// OS/2 weight (400 for upright text, 700 for bold), then the first file by path. No slant is
    /// synthesised when the family has no italic face. None when no source has the family.
    pub fn find(&self, family: &str, bold: bool, italic: bool) -> Option<Arc<FontFace>> {
        let key = family.trim().to_lowercase();
        let want = if bold { 700 } else { 400 };
        let path = self
            .index()
            .iter()
            .filter(|e| e.family == key)
            .min_by_key(|e| (e.italic != italic, e.weight.abs_diff(want), e.path.clone()))?
            .path
            .clone();
        if let Some(f) = self.cache.lock().ok()?.faces.get(&path) {
            return Some(f);
        }
        let face = Arc::new(FontFace::parse(std::fs::read(&path).ok()?)?);
        self.cache.lock().ok()?.faces.put(path, face.clone());
        Some(face)
    }

    /// The tessellation of `text` in `face` at `em` nm, computed once per (face, string, size)
    /// while it stays in the bounded cache.
    pub fn tessellate(&self, face: &FontFace, text: &str, em: Nm) -> Option<Arc<Outline>> {
        let key = (face.id, text.to_owned(), em);
        if let Some(o) = self.cache.lock().ok()?.outlines.get(&key) {
            return Some(o);
        }
        let o = Arc::new(shape_outline(face, text, em)?);
        self.cache.lock().ok()?.outlines.put(key, o.clone());
        Some(o)
    }

    /// The number of tessellations held, for tests of the bound.
    pub fn cached_outlines(&self) -> usize {
        self.cache.lock().map(|c| c.outlines.len()).unwrap_or(0)
    }
}

/// A least-recently-used map of at most `cap` entries.
struct Lru<K, V> {
    cap: usize,
    tick: u64,
    map: HashMap<K, (u64, V)>,
}

impl<K: Hash + Eq + Clone, V: Clone> Lru<K, V> {
    fn new(cap: usize) -> Self {
        Lru { cap, tick: 0, map: HashMap::new() }
    }

    fn len(&self) -> usize {
        self.map.len()
    }

    fn get(&mut self, k: &K) -> Option<V> {
        self.tick += 1;
        let t = self.tick;
        let e = self.map.get_mut(k)?;
        e.0 = t;
        Some(e.1.clone())
    }

    fn put(&mut self, k: K, v: V) {
        self.tick += 1;
        if !self.map.contains_key(&k) && self.map.len() >= self.cap {
            let oldest = self.map.iter().min_by_key(|(_, (t, _))| *t).map(|(k, _)| k.clone());
            if let Some(old) = oldest {
                self.map.remove(&old);
            }
        }
        self.map.insert(k, (self.tick, v));
    }
}

fn collect(p: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if p.is_file() {
        if is_font(p) {
            out.push(p.to_path_buf());
        }
        return;
    }
    if depth >= 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(p) else { return };
    for e in rd.flatten() {
        collect(&e.path(), depth + 1, out);
    }
}

fn is_font(p: &Path) -> bool {
    let ext = p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    matches!(ext.as_deref(), Some("ttf" | "otf" | "ttc"))
}

fn family_names(face: &ttf_parser::Face) -> Vec<String> {
    face.names().into_iter().filter(|n| n.name_id == 1 || n.name_id == 16).filter_map(|n| n.to_string()).collect()
}

fn fnv(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// The glyph outlines of one string at one em size, in a local frame: the pen starts at (0, 0)
/// on the baseline and y grows downwards. `advance`, `ascent` and `descent` are in nm.
#[derive(Debug, PartialEq)]
pub struct Outline {
    pub polys: Vec<Vec<Point>>,
    pub advance: Nm,
    pub ascent: Nm,
    pub descent: Nm,
}

fn shape_outline(face: &FontFace, text: &str, em: Nm) -> Option<Outline> {
    let ttf = ttf_parser::Face::parse(&face.data, 0).ok()?;
    let s = em as f64 / ttf.units_per_em() as f64;
    let hb = harfrust::FontRef::new(&face.data).ok()?;
    let data = harfrust::ShaperData::new(&hb);
    let shaper = data.shaper(&hb).build();
    let mut buf = harfrust::UnicodeBuffer::new();
    buf.push_str(text);
    buf.guess_segment_properties();
    let glyphs = shaper.shape(buf, harfrust::ShapeOptions::new());
    let mut polys = Vec::new();
    let mut pen = 0f64;
    for (info, pos) in glyphs.glyph_infos().iter().zip(glyphs.glyph_positions()) {
        let mut fl = Flatten { ox: pen + pos.x_offset as f64, oy: pos.y_offset as f64, s, cur: (0.0, 0.0), ring: Vec::new(), polys: Vec::new() };
        ttf.outline_glyph(ttf_parser::GlyphId(info.glyph_id as u16), &mut fl);
        fl.finish();
        polys.append(&mut fl.polys);
        pen += pos.x_advance as f64;
    }
    let round = |v: f64| v.round() as Nm;
    Some(Outline {
        polys: polys.into_iter().map(|r| r.into_iter().map(|(x, y)| Point::new(round(x), round(y))).collect()).collect(),
        advance: round(pen * s),
        ascent: round(ttf.ascender() as f64 * s),
        descent: round(-(ttf.descender() as f64) * s),
    })
}

/// Collects a glyph's contours as nm polylines, flattening curves to the chord tolerance.
struct Flatten {
    ox: f64,
    oy: f64,
    s: f64,
    cur: (f64, f64),
    ring: Vec<(f64, f64)>,
    polys: Vec<Vec<(f64, f64)>>,
}

impl Flatten {
    fn p(&self, x: f32, y: f32) -> (f64, f64) {
        ((x as f64 + self.ox) * self.s, -(y as f64 + self.oy) * self.s)
    }

    fn close_ring(&mut self) {
        if !self.ring.is_empty() {
            self.polys.push(std::mem::take(&mut self.ring));
        }
    }

    fn finish(&mut self) {
        self.close_ring();
    }
}

fn segments(dev: f64) -> usize {
    ((dev / FLATTEN_ERR).sqrt().ceil() as usize).clamp(1, 64)
}

fn dist(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

impl ttf_parser::OutlineBuilder for Flatten {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close_ring();
        self.cur = self.p(x, y);
        self.ring.push(self.cur);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.cur = self.p(x, y);
        self.ring.push(self.cur);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let p0 = self.cur;
        let c = self.p(x1, y1);
        let e = self.p(x, y);
        // Largest distance of the curve from its chord.
        let dev = (p0.0 - 2.0 * c.0 + e.0).hypot(p0.1 - 2.0 * c.1 + e.1) / 4.0;
        let n = segments(dev);
        for i in 1..=n {
            let t = i as f64 / n as f64;
            let u = 1.0 - t;
            self.ring.push((u * u * p0.0 + 2.0 * u * t * c.0 + t * t * e.0, u * u * p0.1 + 2.0 * u * t * c.1 + t * t * e.1));
        }
        self.cur = e;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let p0 = self.cur;
        let c1 = self.p(x1, y1);
        let c2 = self.p(x2, y2);
        let e = self.p(x, y);
        let dev = dist(p0, c1).max(dist(c1, c2)).max(dist(c2, e)) * 0.75;
        let n = segments(dev);
        for i in 1..=n {
            let t = i as f64 / n as f64;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.ring.push((a * p0.0 + b * c1.0 + c * c2.0 + d * e.0, a * p0.1 + b * c1.1 + c * c2.1 + d * e.1));
        }
        self.cur = e;
    }

    fn close(&mut self) {
        self.close_ring();
    }
}

/// What a text item draws: glyph polygons in board coordinates (non-zero fill, so counters are
/// holes), or the stroke font with a note when an outline font was asked for and not used.
#[derive(Debug, Clone, PartialEq)]
pub enum TextOutline {
    Outline(Vec<Vec<Point>>),
    Stroke { note: Option<String> },
}

/// The drawing of a text item: its outline font when it names one that exists, otherwise the
/// stroke font. The bold and italic options choose the face. A knocked-out text is drawn in the
/// stroke font, since the knockout is built from the stroke layout. `parent_pos` and
/// `parent_angle` place the item as [`TextItem::layout`] does.
pub fn outline_for(db: &FontDb, t: &TextItem, parent_pos: Point, parent_angle: f64) -> TextOutline {
    let Some(family) = t.font.as_deref() else {
        return TextOutline::Stroke { note: None };
    };
    if t.style.knockout {
        return TextOutline::Stroke { note: Some("a knocked-out text is drawn in the stroke font; outline fonts do not knock out".into()) };
    }
    let Some(face) = db.find(family, t.style.bold, t.style.italic) else {
        return TextOutline::Stroke { note: Some(format!("font \"{family}\" not found; drawn in the stroke font")) };
    };
    // KiCad writes (size HEIGHT WIDTH); the em is the height, as in the stroke font.
    match db.tessellate(&face, &t.text, t.size.0.max(1)) {
        Some(o) => TextOutline::Outline(place(&o, t, parent_pos, parent_angle)),
        None => TextOutline::Stroke { note: Some(format!("font \"{family}\" could not be read; drawn in the stroke font")) },
    }
}

/// Moves the local outline to the item's anchor: justified, mirrored, turned by the item's real
/// angle (keep-upright turns it 180 degrees when it would read upside down), then placed.
fn place(o: &Outline, t: &TextItem, parent_pos: Point, parent_angle: f64) -> Vec<Vec<Point>> {
    let angle = t.angle + parent_angle;
    let flip = t.style.keep_upright && {
        let a = angle.rem_euclid(360.0);
        a > 90.0 && a <= 270.0
    };
    let deg = if flip { angle + 180.0 } else { angle };
    let (sn, cs) = deg.to_radians().sin_cos();
    let adv = o.advance as f64;
    let dx = match t.h {
        HAlign::Left => 0.0,
        HAlign::Center => -adv / 2.0,
        HAlign::Right => -adv,
    };
    let dy = match t.v {
        VAlign::Top => o.ascent as f64,
        VAlign::Center => (o.ascent - o.descent) as f64 / 2.0,
        VAlign::Bottom => -(o.descent as f64),
    };
    let mirror = if t.style.mirrored { -1.0 } else { 1.0 };
    let origin = t.at.rotated(parent_angle) + parent_pos;
    o.polys
        .iter()
        .map(|ring| {
            ring.iter()
                .map(|p| {
                    let x = (p.x as f64 + dx) * mirror;
                    let y = p.y as f64 + dy;
                    // Point::rotated turns clockwise on the y-down board.
                    let rx = x * cs + y * sn;
                    let ry = -x * sn + y * cs;
                    Point::new(rx.round() as Nm + origin.x, ry.round() as Nm + origin.y)
                })
                .collect()
        })
        .collect()
}
