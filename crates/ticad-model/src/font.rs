//! Outline fonts (REQ_LIB_048): the faces of the platform font directories and of listed files,
//! found by family name; text shaped with harfrust; glyph outlines flattened to polygons within
//! [`FLATTEN_ERR`]; and the tessellation of each (face, string, size) cached. A text item holds
//! only the family name, never a file path. A family that is not found falls back to the stroke
//! font with a note.

use crate::annot::text::{HAlign, TextItem, VAlign};
use crate::units::{Nm, Point};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Chord tolerance for flattened curves, nm (the arc tolerance of ticad-geom).
pub const FLATTEN_ERR: f64 = 1_000.0;

/// The bytes of one font file and its identity.
pub struct FontFace {
    /// The first family name of the face.
    pub family: String,
    id: u64,
    data: Vec<u8>,
}

impl FontFace {
    fn parse(data: Vec<u8>) -> Option<FontFace> {
        let family = {
            let face = ttf_parser::Face::parse(&data, 0).ok()?;
            family_names(&face).into_iter().next()?
        };
        let id = fnv(&data);
        Some(FontFace { family, id, data })
    }
}

/// The fonts searched by name: files and directories (scanned recursively, four levels deep).
/// The file index is built on the first lookup.
pub struct FontDb {
    sources: Vec<PathBuf>,
    index: OnceLock<Vec<(String, PathBuf)>>,
    loaded: Mutex<HashMap<PathBuf, Arc<FontFace>>>,
}

impl FontDb {
    pub fn new(sources: Vec<PathBuf>) -> FontDb {
        FontDb { sources, index: OnceLock::new(), loaded: Mutex::new(HashMap::new()) }
    }

    /// The fonts of the platform's font directories.
    pub fn system() -> &'static FontDb {
        static DB: OnceLock<FontDb> = OnceLock::new();
        DB.get_or_init(|| FontDb::new(ticad_platform::system_font_dirs()))
    }

    fn index(&self) -> &[(String, PathBuf)] {
        self.index.get_or_init(|| {
            let mut files = Vec::new();
            for s in &self.sources {
                collect(s, 0, &mut files);
            }
            let mut out = Vec::new();
            for f in files {
                let Ok(data) = std::fs::read(&f) else { continue };
                if let Ok(face) = ttf_parser::Face::parse(&data, 0) {
                    for name in family_names(&face) {
                        out.push((name.to_lowercase(), f.clone()));
                    }
                }
            }
            out
        })
    }

    /// The face of a family name (case-insensitive), or None when no source has it.
    pub fn find(&self, family: &str) -> Option<Arc<FontFace>> {
        let key = family.trim().to_lowercase();
        let path = self.index().iter().find(|(n, _)| *n == key)?.1.clone();
        let mut loaded = self.loaded.lock().ok()?;
        if let Some(f) = loaded.get(&path) {
            return Some(f.clone());
        }
        let face = Arc::new(FontFace::parse(std::fs::read(&path).ok()?)?);
        loaded.insert(path, face.clone());
        Some(face)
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

type CacheKey = (u64, String, Nm);

fn cache() -> &'static Mutex<HashMap<CacheKey, Arc<Outline>>> {
    static C: OnceLock<Mutex<HashMap<CacheKey, Arc<Outline>>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The tessellation of `text` in `face` at `em` nm, computed once per (face, string, size).
pub fn tessellate(face: &FontFace, text: &str, em: Nm) -> Option<Arc<Outline>> {
    let key = (face.id, text.to_owned(), em);
    if let Some(o) = cache().lock().ok()?.get(&key) {
        return Some(o.clone());
    }
    let o = Arc::new(shape_outline(face, text, em)?);
    cache().lock().ok()?.insert(key, o.clone());
    Some(o)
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
/// stroke font. `parent_pos` and `parent_angle` place the item as [`TextItem::layout`] does.
pub fn outline_for(db: &FontDb, t: &TextItem, parent_pos: Point, parent_angle: f64) -> TextOutline {
    let Some(family) = t.font.as_deref() else {
        return TextOutline::Stroke { note: None };
    };
    let Some(face) = db.find(family) else {
        return TextOutline::Stroke { note: Some(format!("font \"{family}\" not found; drawn in the stroke font")) };
    };
    match tessellate(&face, &t.text, t.size.0.max(1)) {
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
