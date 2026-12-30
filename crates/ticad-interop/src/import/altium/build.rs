//! Translate a decoded [`AltiumBoardDoc`] into a native [`Board`] and [`ImportReport`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use super::{
    ALTIUM_BOARD_RULE_PREFIX, ALTIUM_CLEARANCE_KEYS_PREFIX, ALTIUM_RULE_SCOPE_PREFIX, ALTIUM_FILL_ZONE_MARK, ALTIUM_LAYER_PREFIX, ALTIUM_PLANE_FILL_MARK,
    ALTIUM_PLANE_NET_PREFIX, ALTIUM_PLANE_OUTLINE_MARK, ALTIUM_PLANE_PRIM_PREFIX, ALTIUM_PLANE_VOID_MARK, ALTIUM_PULLBACK_PREFIX,
    ALTIUM_REGION_GRAPHIC_PREFIX, ALTIUM_REGION_ZONE_PREFIX, ALTIUM_VIA_MASK,
};

use ticad_model::annot::{DimKind, Dimension, HAlign, TextItem, TextStyle, VAlign};
use ticad_model::footprint::{Field, Footprint, Height, Heights};
use ticad_model::pad::{MaskPaste, Pad};
use ticad_model::padstack::{LayerShape, Padstack, PadstackMode, Protection, SideProtection};
use ticad_model::stack::{LayerStack, Slab, StackKind, StackLayer};
use ticad_model::{
    Board, Drill, Graphic, GraphicGeom, Keepout, LayerDef, LayerId, LayerSet, NetClass, NetId, Nm,
    PadKind, PadShape, Point, Shape, Track, TrackGeom, UnusedLayers, Via, Zone, ZoneConnection,
};
use ticad_rules::model::{LayerSel, LayerValues, MinOptMax, Rule, RuleKind, RuleSet, Severity};
use ticad_rules::scope::Expr;

use super::records::{
    get_prop, layer_id_to_name, parse_ascii_coord_to_nm, AltiumArc, AltiumBoardDoc, AltiumFill,
    AltiumPad, AltiumPropertyRecord, AltiumRegion, AltiumText, AltiumTrack, AltiumVia,
    PropertyList, RegionArc, RegionVertex,
};
use super::keepout::{
    keepout_from_restrictions, KeepoutPrim, ALTIUM_KEEPOUT_PRIM_PREFIX, KEEPOUT_FLAG, RESTRICT_ALL, R_COPPER,
};
use super::identity;
use super::{read_pcbdoc_bytes, CFB_MAGIC};
use crate::import::layermap::{auto_map, ForeignLayer, LayerFunction, LayerMap};
use crate::import::report::ImportReport;
use crate::import::{ImportError, ImportOptions, Importer, LayerPreview};
use crate::loss::SourceLocation;

/// Board importer for Altium Designer `.PcbDoc` files (binary CFB and ASCII).
pub struct AltiumImporter;

impl Importer for AltiumImporter {
    fn id(&self) -> &'static str {
        "altium"
    }

    fn name(&self) -> &'static str {
        "Altium Designer PcbDoc"
    }

    fn probe(&self, head: &[u8]) -> bool {
        if head.starts_with(&CFB_MAGIC) {
            return true;
        }
        let s = String::from_utf8_lossy(head);
        s.contains("|RECORD=Board|")
            || s.contains("RECORD=Board|")
            || s.contains("|KIND=Protel_Advanced_PCB|")
    }

    fn import(
        &self,
        path: &Path,
        options: &ImportOptions,
    ) -> Result<(Board, ImportReport), ImportError> {
        let bytes = std::fs::read(path)
            .map_err(|e| ImportError(format!("{}: {e}", path.display())))?;
        let doc = read_pcbdoc_bytes(&bytes)
            .map_err(|e| ImportError(format!("{}: {e}", path.display())))?;
        let label = path.display().to_string();
        build_board(&doc, options, Some(&label)).map_err(|e| ImportError(format!("{label}: {e}")))
    }

    fn layers(&self, path: &Path) -> Result<Vec<LayerPreview>, ImportError> {
        let bytes = std::fs::read(path)
            .map_err(|e| ImportError(format!("{}: {e}", path.display())))?;
        let doc = read_pcbdoc_bytes(&bytes)
            .map_err(|e| ImportError(format!("{}: {e}", path.display())))?;
        Ok(layer_previews(&doc))
    }
}

struct UuidGen(u64);

impl UuidGen {
    fn new() -> Self {
        Self(1)
    }

    fn next(&mut self) -> String {
        let id = format!("00000000-0000-4000-8000-{:012x}", self.0);
        self.0 += 1;
        id
    }

    /// The UUIDs handed out since the counter stood at `from`.
    fn since(&self, from: u64) -> impl Iterator<Item = String> {
        (from..self.0).map(|n| format!("00000000-0000-4000-8000-{n:012x}"))
    }
}

/// The items made from each union's primitives, by union index (see [`super::unions`]).
#[derive(Default)]
struct UnionMembers(BTreeMap<u32, Vec<String>>);

impl UnionMembers {
    /// Note the UUIDs handed out since `from` as made from a primitive of union `index`.
    fn note(&mut self, index: u32, uuids: &UuidGen, from: u64) {
        if index != 0 {
            self.0.entry(index).or_default().extend(uuids.since(from));
        }
    }
}

/// Convert an Altium `(x_nm, y_nm)` point (Y-up) into ticad board coordinates (Y-down).
#[inline]
fn to_board_pt(x_nm: i64, y_nm: i64) -> Point {
    Point::new(x_nm, y_nm.saturating_neg())
}

fn loc(source: Option<&str>, item_path: &str) -> SourceLocation {
    let mut l = SourceLocation::with_path(item_path);
    if let Some(s) = source {
        l = l.in_file(s);
    }
    l
}

fn all_copper_layers(board: &Board) -> LayerSet {
    let mut ls = LayerSet::EMPTY;
    for l in &board.layers {
        if l.id.is_copper() {
            ls.insert(l.id);
        }
    }
    if ls.is_empty() {
        ls.insert(LayerId::F_CU);
        ls.insert(LayerId::B_CU);
    }
    ls
}

/// Build a native [`Board`] and [`ImportReport`] from a decoded [`AltiumBoardDoc`].
pub fn build_board(
    doc: &AltiumBoardDoc,
    options: &ImportOptions,
    source: Option<&str>,
) -> Result<(Board, ImportReport), ImportError> {
    let mut board = Board::new();
    let mut report = ImportReport::new("altium");
    if let Some(s) = source {
        report = report.with_source(s);
    }
    let mut uuids = UuidGen::new();

    // 1. Collect layers, build LayerMap and LayerStack.
    let (layer_map, stack_layers, layer_names_summary) =
        build_layers_and_stack(doc, options, &mut board, &mut report, source);
    if !layer_names_summary.is_empty() {
        board
            .vars
            .user
            .insert("altium:layers".to_owned(), layer_names_summary);
    }
    let mut stack = LayerStack::default();
    stack.layers = stack_layers;
    board.stack = stack;

    // 2. Store board-level Altium properties verbatim under `altium:board.*`.
    if let Some(brd) = doc.board.first() {
        for (k, v) in &brd.properties {
            if !v.is_empty() {
                board
                    .vars
                    .user
                    .insert(format!("altium:board.{k}"), v.clone());
            }
        }
        if let Some(title) = brd.get("TITLE").filter(|s| !s.is_empty()) {
            board.vars.title = title.to_owned();
        }
        // Altium's board origin (the user origin all coordinates are shown relative to) maps to
        // the auxiliary origin, which the Altium writer saves back as `ORIGINX`/`ORIGINY`.
        if let (Some(ox), Some(oy)) = (brd.get("ORIGINX"), brd.get("ORIGINY"))
            && let (Ok(ox), Ok(oy)) = (parse_ascii_coord_to_nm(ox), parse_ascii_coord_to_nm(oy))
        {
            board.origins.aux = to_board_pt(ox, oy);
        }
    }

    // 3. Populate nets (index 0 is always "").
    let mut net_names: Vec<String> = vec![String::new()];
    let mut net_index: HashMap<String, NetId> = HashMap::new();
    net_index.insert(String::new(), NetId(0));
    let mut altium_net_to_id: Vec<NetId> = Vec::with_capacity(doc.nets.len());
    for net_rec in &doc.nets {
        let name = net_rec.get("NAME").unwrap_or("").trim().to_owned();
        if name.is_empty() {
            altium_net_to_id.push(NetId(0));
            continue;
        }
        let id = if let Some(&existing) = net_index.get(&name) {
            existing
        } else {
            let id = NetId(net_names.len() as u32);
            net_names.push(name.clone());
            net_index.insert(name, id);
            id
        };
        altium_net_to_id.push(id);
    }
    let net_index_arc = Arc::new(net_index);
    board.nets = Arc::new(net_names);
    board.net_index = Arc::clone(&net_index_arc);
    // Each net's own Altium keys (UNIQUEID, colour, per-layer routing widths, ...).
    for net_rec in &doc.nets {
        let name = net_rec.get("NAME").unwrap_or("").trim();
        let extras = identity::encode_props(identity::extra_props(
            &net_rec.properties,
            identity::NET_OWN_KEYS,
        ));
        if !name.is_empty() && !extras.is_empty() {
            board
                .vars
                .user
                .insert(format!("{}{name}", identity::ALTIUM_NET_PREFIX), extras);
        }
    }

    // 3b. Differential pairs -> explicit pairs (with their Altium keys).
    for dp in &doc.differential_pairs {
        let name = dp.get("NAME").unwrap_or("").trim();
        let pos = dp.get("POSITIVENETNAME").unwrap_or("").trim();
        let neg = dp.get("NEGATIVENETNAME").unwrap_or("").trim();
        match ticad_model::diffpair::define_pair(&mut board, name, pos, neg) {
            Ok(()) => {
                let extras = identity::encode_props(identity::extra_props(
                    &dp.properties,
                    &["RECORD", "INDEXFORSAVE", "NAME", "POSITIVENETNAME", "NEGATIVENETNAME"],
                ));
                board
                    .vars
                    .user
                    .insert(format!("{}{name}", identity::ALTIUM_DIFFPAIR_PREFIX), extras);
                report.imported_objects += 1;
            }
            Err(e) => report.drop_object(
                format!("diffpair:{name}"),
                loc(source, &format!("diffpair/{name}")),
                format!("differential pair not kept: {e}"),
            ),
        }
    }

    let resolve_net_idx = |idx: Option<i16>| -> NetId {
        match idx {
            Some(i) if i >= 0 => altium_net_to_id.get(i as usize).copied().unwrap_or(NetId(0)),
            _ => NetId(0),
        }
    };
    let resolve_net_name = |name: &str| -> NetId {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return NetId(0);
        }
        net_index_arc.get(trimmed).copied().unwrap_or(NetId(0))
    };

    // 4. Board outline from BoardRegion records.
    import_board_regions(doc, &mut board, &mut report, &mut uuids, source);

    // 5. Classes -> NetClasses and ComponentClasses.
    let mut comp_classes: HashMap<String, Vec<String>> = HashMap::new();
    import_classes(doc, &mut board, &mut comp_classes, &mut report, source);

    // 5b. Rules -> Board::rules + Board::custom_rules + ImportReport + verbatim untranslated rules.
    // Run before pads/fills/polygons/regions so board.rules defaults (e.g. clearance) are populated.
    import_rules(doc, &mut board, &mut report, source);

    // 6. Components -> Footprints (with hidden altium:UNIQUEID and altium:SOURCE* fields).
    // Altium keeps a component's comment in its COMMENT=True text, not on the
    // Component record, so look it up to fill in the footprint value.
    let mut comment_texts: HashMap<usize, &str> = HashMap::new();
    for txt in doc.texts.iter().filter(|t| t.is_comment) {
        if let Some(ci) = txt.common.component_index
            && ci >= 0
        {
            comment_texts.entry(ci as usize).or_insert(txt.text.as_str());
        }
    }
    // The designator shown on the board (e.g. `R1_CH2` in a multi-channel design, where the
    // schematic's SOURCEDESIGNATOR is `R1`) is the component's designator Text.
    let mut designator_texts: HashMap<usize, &str> = HashMap::new();
    for txt in doc.texts.iter().filter(|t| t.is_designator) {
        if let Some(ci) = txt.common.component_index
            && ci >= 0
            && !txt.text.trim().is_empty()
            && !txt.text.trim().starts_with('.')
        {
            designator_texts.entry(ci as usize).or_insert(txt.text.as_str());
        }
    }
    let mut footprints: Vec<Footprint> = Vec::with_capacity(doc.components.len());
    for (idx, comp) in doc.components.iter().enumerate() {
        let fp = build_footprint(
            comp,
            idx,
            comment_texts.get(&idx).copied(),
            designator_texts.get(&idx).copied(),
            &layer_map,
            &comp_classes,
            &mut uuids,
        );
        footprints.push(fp);
        report.imported_objects += 1;
    }
    // ticad keeps component classes on footprints only, so a class with no member on the
    // board (an empty class, or one listing schematic-only parts) cannot be kept.
    let classes_on_board: BTreeSet<&str> = footprints
        .iter()
        .filter_map(|fp| comp_classes.get(&fp.reference))
        .flatten()
        .map(String::as_str)
        .collect();
    for cls in &doc.classes {
        let name = cls.get("NAME").unwrap_or("").trim();
        if cls.get("KIND").unwrap_or("0").trim() == "1"
            && !cls.get("SUPERCLASS").is_some_and(|v| v.eq_ignore_ascii_case("TRUE"))
            && !name.is_empty()
            && !classes_on_board.contains(name)
        {
            report.drop_object(
                format!("class:1:{name}"),
                loc(source, &format!("class/{name}")),
                "component class has no member on the board; ticad stores component classes \
                 on footprints only",
            );
        }
    }

    // 7. Pads -> attach to owning Footprint (or synthetic free-pad footprint) in absolute board coords.
    let board_copper = all_copper_layers(&board);
    let mut free_pads: Vec<Pad> = Vec::new();
    for (idx, pad) in doc.pads.iter().enumerate() {
        let net = resolve_net_idx(pad.common.net_index);
        // A surface pad goes with its layer when the mapping drops it.
        if !pad.common.layer.eq_ignore_ascii_case("MULTILAYER")
            && layer_map.is_dropped(&canonical_layer_name(&pad.common.layer))
        {
            report.drop_object(
                format!("pad:{}", pad.common.layer),
                loc(source, "pad"),
                format!("layer '{}' dropped by layer mapping", pad.common.layer),
            );
            continue;
        }
        let built = build_pad(pad, net, board_copper, &layer_map, &mut report, &mut uuids, source);
        if let Some(ci) = pad.common.component_index
            && ci >= 0
            && (ci as usize) < footprints.len()
        {
            footprints[ci as usize].pads.push(built);
        } else {
            free_pads.push(built);
        }
        let _ = idx;
        report.imported_objects += 1;
    }
    if !free_pads.is_empty() {
        footprints.push(Footprint {
            lib_id: "altium:free_pads".to_owned(),
            reference: "FREE_PADS".to_owned(),
            value: String::new(),
            pos: Point::ZERO,
            angle: 0.0,
            layer: LayerId::F_CU,
            locked: false,
            pads: free_pads,
            graphics: Vec::new(),
            barcodes: Vec::new(),
            mask_paste: MaskPaste::default(),
            zones: Vec::new(),
            private_layers: Vec::new(),
            net_tie_groups: Vec::new(),
            jumper_groups: Vec::new(),
            attrs: Default::default(),
            description: String::new(),
            keywords: String::new(),
            datasheet: String::new(),
            fields: Vec::new(),
            component_class: Vec::new(),
            heights: Heights::default(),
            embed_orientation: None,
            overrides: Default::default(),
            sheet_path: String::new(),
            symbol_path: String::new(),
            uuid: uuids.next(),
        });
    }

    // 8. Vias -> board.vias.
    let mut via_masks: BTreeMap<String, usize> = BTreeMap::new();
    let mut unions = UnionMembers::default();
    for via in &doc.vias {
        let net = resolve_net_idx(via.common.net_index);
        let from = uuids.0;
        let v = build_via(via, net, &layer_map, &mut uuids);
        unions.note(via.common.union_index, &uuids, from);
        let p = v.padstack.protection;
        if [p.top, p.bottom].iter().flatten().any(|s| s.open) {
            *via_masks.entry(via_mask_setting(via)).or_default() += 1;
        }
        board.vias.push(v);
        report.imported_objects += 1;
    }
    if let Some((setting, n)) = via_masks.iter().max_by_key(|(s, n)| (**n, std::cmp::Reverse(*s))) {
        let others: usize = via_masks.values().sum::<usize>() - n;
        if others > 0 {
            report.approx_object(
                "vias:solder_mask".to_owned(),
                loc(source, "Vias6"),
                format!(
                    "{others} open via(s) have another solder mask expansion than the board's most common \
                     ({setting}); ticad keeps one for all vias"
                ),
            );
        }
        board.vars.user.insert(ALTIUM_VIA_MASK.to_owned(), setting.clone());
    }

    // 9. Tracks -> board.tracks (free copper) or Graphic (non-copper / footprint).
    for trk in &doc.tracks {
        let net = resolve_net_idx(trk.common.net_index);
        let from = uuids.0;
        import_track(
            trk,
            net,
            &layer_map,
            &mut board,
            &mut footprints,
            &mut report,
            &mut uuids,
            source,
        );
        unions.note(trk.common.union_index, &uuids, from);
    }

    // 10. Arcs -> board.tracks (free copper) or Graphic (non-copper / footprint).
    for arc in &doc.arcs {
        let net = resolve_net_idx(arc.common.net_index);
        let from = uuids.0;
        import_arc(
            arc,
            net,
            &layer_map,
            &mut board,
            &mut footprints,
            &mut report,
            &mut uuids,
            source,
        );
        unions.note(arc.common.union_index, &uuids, from);
    }

    // 11. Fills -> Zone (free copper) or Graphic (non-copper / footprint).
    for fill in &doc.fills {
        let net = resolve_net_idx(fill.common.net_index);
        let from = uuids.0;
        import_fill(
            fill,
            net,
            &layer_map,
            &mut board,
            &mut footprints,
            &mut report,
            &mut uuids,
            source,
        );
        unions.note(fill.common.union_index, &uuids, from);
    }

    // 12. Polygons -> Zone. Split planes on internal planes are zones too.
    let plane_settings = PlaneSettings::from_rules(&doc.rules);
    let mut polygon_zones: Vec<Option<usize>> = Vec::with_capacity(doc.polygons.len());
    for (idx, poly) in doc.polygons.iter().enumerate() {
        let zone = import_polygon(
            poly,
            idx,
            &plane_settings,
            &resolve_net_idx,
            &resolve_net_name,
            &layer_map,
            &mut board,
            &mut report,
            &mut uuids,
            source,
        );
        polygon_zones.push(zone);
    }
    // 12b. Altium's own pour of each Polygon (its pour fragments) becomes the zone's fill, so
    // the board shows and checks the copper Altium poured, and exports it unchanged.
    import_pour_fills(doc, &polygon_zones, &layer_map, &mut board);

    order_split_planes(&mut board);
    let first_split = board
        .zones
        .iter()
        .find(|z| z.keepout.is_none() && z.layers.iter().any(|l| board.layers.iter().any(|d| d.id == l && d.kind == "power")))
        .map(super::plane_zone_settings);
    if let Some(text) = first_split {
        board.vars.user.insert(super::ALTIUM_PLANE_SETTINGS.to_owned(), text);
    }

    // 13. Regions (excluding BoardRegion). A binary PcbDoc stores every region twice, in
    // `Regions6` and again in `ShapeBasedRegions6`; import one copy, preferring the shape-based
    // stream when it has records.
    let regions = if doc.shape_based_regions.is_empty() {
        &doc.regions
    } else {
        &doc.shape_based_regions
    };
    for region in regions {
        if get_prop(&region.properties, "OBJECTKIND")
            .is_some_and(|k| k.eq_ignore_ascii_case("BoardRegion"))
        {
            continue;
        }
        let net = resolve_net_idx(region.common.net_index);
        let from = uuids.0;
        import_region(
            region,
            net,
            &layer_map,
            &mut board,
            &mut footprints,
            &mut report,
            &mut uuids,
            source,
        );
        unions.note(region.common.union_index, &uuids, from);
    }

    // 13b. Rules scoped to Altium's poured polygons cannot tell them from static copper zones.
    untranslate_in_polygon_rules(doc, &mut board, &mut report, source);

    // 14. Texts -> board.texts or fp.graphics.
    for txt in &doc.texts {
        let from = uuids.0;
        import_text(
            txt,
            &layer_map,
            &mut board,
            &mut footprints,
            &mut report,
            &mut uuids,
            source,
        );
        unions.note(txt.common.union_index, &uuids, from);
    }

    // 15. Dimensions -> board.dimensions (or report).
    for (idx, dim) in doc.dimensions.iter().enumerate() {
        import_dimension(dim, idx, &doc.arcs, &layer_map, &mut board, &mut report, &mut uuids, source);
    }

    // 16. Component bodies -> footprint heights, and each body record kept on its footprint
    // for the Altium writer (moved with the footprint). ticad shows no 3D shape for them.
    for body in &doc.component_bodies {
        let owner = body
            .common
            .component_index
            .filter(|&ci| ci >= 0 && (ci as usize) < footprints.len())
            .map(|ci| ci as usize);
        let Some(ci) = owner else {
            report.drop_object(
                format!("body:{}", body.name),
                loc(source, "component_bodies"),
                "3D body without a component is not kept",
            );
            continue;
        };
        let fp = &mut footprints[ci];
        if body.overall_height_nm > 0 {
            let h = body.overall_height_nm;
            let cur_max = fp.heights.footprint.as_ref().map_or(0, |x| x.max);
            fp.heights.footprint = Some(Height {
                min: 0,
                max: cur_max.max(h),
            });
        }
        let n = fp
            .fields
            .iter()
            .filter(|f| f.name.starts_with(identity::ALTIUM_BODY_FIELD_PREFIX))
            .count();
        let fab = if fp.layer == LayerId::B_CU { LayerId::B_FAB } else { LayerId::F_FAB };
        let mut f = Field::user(
            &format!("{}{n}", identity::ALTIUM_BODY_FIELD_PREFIX),
            &identity::body_record(body),
        );
        f.layer = fab;
        fp.fields.push(f);
        let embedded = body
            .properties
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("MODEL.EMBED") && v.eq_ignore_ascii_case("TRUE"));
        if embedded {
            let name = get_prop(&body.properties, "MODEL.NAME").unwrap_or("").trim();
            report.approx_object(
                format!("body:{}:{name}", fp.reference),
                loc(source, "component_bodies"),
                "3D body kept for Altium export; its embedded model is not imported, so an \
                 ASCII export refers to a model the file does not carry",
            );
        }
        report.imported_objects += 1;
    }

    // Commit footprints to board.
    board.footprints = footprints.into_iter().collect();

    // 16b. Unions -> tuning patterns (length tunings) or groups of the items their primitives
    // became.
    super::unions::add_unions(
        &mut board,
        unions.0,
        &doc.union_names,
        &doc.smart_unions,
        |name| resolve_layer(&layer_map, name),
        || uuids.next(),
    );

    // 17. Ensure every LayerId referenced on the board exists in board.layers.
    ensure_referenced_layers(&mut board);

    // 19. Report any unknown records from the parser.
    for unk in &doc.unknown_records {
        report.drop_object(
            format!("unknown:{}", unk.record_type),
            loc(source, &unk.source),
            format!("unknown Altium record type '{}'", unk.record_type),
        );
    }

    // What the board defaults were on import, so the writer can tell which ones changed. Kinds
    // the source has a board-wide rule of are not recorded: that rule goes back while it is
    // there, and without it (deleted in ticad) the writer compares with ticad's defaults.
    let board_wide = board_wide_rule_kinds(&doc.rules);
    for (kind, value) in super::board_default_values(&board) {
        if !board_wide.contains(kind) {
            board.vars.user.insert(format!("{}{kind}", super::ALTIUM_BOARD_DEFAULT_PREFIX), value);
        }
    }
    Ok((board, report))
}

/// The kinds of the enabled rules that apply to the whole board (both scopes `All`). A
/// disabled rule is not imported, so it does not stand in for the board's setting.
fn board_wide_rule_kinds(rules: &[AltiumPropertyRecord]) -> BTreeSet<&str> {
    rules
        .iter()
        .filter(|r| r.get("ENABLED").is_none_or(|v| !v.trim().eq_ignore_ascii_case("FALSE")))
        .filter(|r| {
            let all = |k: &str| r.get(k).unwrap_or("All").trim().eq_ignore_ascii_case("All");
            all("SCOPE1EXPRESSION") && all("SCOPE2EXPRESSION")
        })
        .filter_map(|r| r.get("RULEKIND").map(str::trim))
        .collect()
}

/// The ticad layer function of an Altium layer. `inner` gives the inner copper slot of each
/// Mid layer and internal plane (`MID2`, `INTERNALPLANE1`), in stack order.
fn canonical_altium_layer_function(name: &str, inner: &BTreeMap<String, u8>) -> Option<LayerFunction> {
    let upper = name.trim().to_ascii_uppercase();
    match upper.as_str() {
        "TOP" => Some(LayerFunction::TopCopper),
        "BOTTOM" => Some(LayerFunction::BottomCopper),
        "TOPOVERLAY" => Some(LayerFunction::TopSilkscreen),
        "BOTTOMOVERLAY" => Some(LayerFunction::BottomSilkscreen),
        "TOPSOLDER" => Some(LayerFunction::TopSolderMask),
        "BOTTOMSOLDER" => Some(LayerFunction::BottomSolderMask),
        "TOPPASTE" => Some(LayerFunction::TopPaste),
        "BOTTOMPASTE" => Some(LayerFunction::BottomPaste),
        "KEEPOUT" => Some(LayerFunction::Margin),
        "DRILLGUIDE" | "DRILLDRAWING" => Some(LayerFunction::Drawings),
        _ => {
            if let Some(&n) = inner.get(&upper) {
                return Some(LayerFunction::InnerCopper(n));
            }
            if upper.starts_with("MECHANICAL") {
                return Some(LayerFunction::Mechanical);
            }
            None
        }
    }
}

/// The names a board gives its mechanical layers, by layer number, leaving out Altium's
/// default "Mechanical N". Legacy `LAYER{56+N}NAME` keys cover layers 1 to 16; the V7
/// (`LAYERV7_k`) and V9 (`V9_CACHE_LAYERk_`) layer lists, read in that order, cover all of them.
fn mechanical_layer_names(props: &PropertyList) -> BTreeMap<u32, String> {
    const V7_MECHANICAL_BASE: u32 = 0x0102_0000;
    let mut names = BTreeMap::new();
    let get = |k: &str| props.iter().find(|(key, _)| key == k).map(|(_, v)| v.trim());
    for n in 1..=16u32 {
        if let Some(v) = get(&format!("LAYER{}NAME", 56 + n)) {
            names.insert(n, v.to_owned());
        }
    }
    for (prefix, sep) in [("LAYERV7_", ""), ("V9_CACHE_LAYER", "_")] {
        for (key, value) in props.iter() {
            let Some(idx) = key.strip_prefix(prefix).and_then(|r| r.strip_suffix(&format!("{sep}LAYERID"))) else {
                continue;
            };
            let Some(n) = value.trim().parse::<u32>().ok().and_then(|id| id.checked_sub(V7_MECHANICAL_BASE)) else {
                continue;
            };
            if (1..=1024).contains(&n)
                && let Some(name) = get(&format!("{prefix}{idx}{sep}NAME"))
            {
                names.insert(n, name.to_owned());
            }
        }
    }
    names.retain(|n, name| !name.is_empty() && !name.eq_ignore_ascii_case(&format!("Mechanical {n}")));
    names
}

/// The Altium layers of `doc` (canonical names), its V9 stack entries, and the layers as
/// [`auto_map`] takes them.
fn foreign_layers(
    doc: &AltiumBoardDoc,
) -> (BTreeSet<String>, BTreeMap<u32, V9StackEntry>, Vec<ForeignLayer>) {
    let mut seen_names: BTreeSet<String> = BTreeSet::new();
    for base in [
        "TOP",
        "BOTTOM",
        "TOPOVERLAY",
        "BOTTOMOVERLAY",
        "TOPSOLDER",
        "BOTTOMSOLDER",
        "TOPPASTE",
        "BOTTOMPASTE",
        "KEEPOUT",
    ] {
        seen_names.insert(base.to_owned());
    }

    // Collect layer names used by primitives.
    let mut push_layer = |l: &str| {
        let up = canonical_layer_name(l);
        if !up.is_empty() && up != "UNKNOWN" && up != "MULTILAYER" {
            seen_names.insert(up);
        }
    };
    for c in &doc.components {
        if let Some(l) = c.get("LAYER") {
            push_layer(l);
        }
    }
    for p in &doc.pads {
        push_layer(&p.common.layer);
    }
    for t in &doc.tracks {
        push_layer(&t.common.layer);
    }
    for a in &doc.arcs {
        push_layer(&a.common.layer);
    }
    for v in &doc.vias {
        push_layer(&v.start_layer);
        push_layer(&v.end_layer);
    }
    for f in &doc.fills {
        push_layer(&f.common.layer);
    }
    for p in &doc.polygons {
        if let Some(l) = p.get("LAYER") {
            push_layer(l);
        }
    }
    for r in doc.regions.iter().chain(doc.shape_based_regions.iter()) {
        push_layer(&r.common.layer);
    }
    for t in &doc.texts {
        push_layer(&t.common.layer);
    }
    for d in &doc.dimensions {
        if let Some(l) = d.get("DIMENSIONLAYER").or_else(|| d.get("LAYER")) {
            push_layer(l);
        }
    }

    // Parse V9_STACK_LAYER<N>_* from Board record.
    let mut v9_layers: BTreeMap<u32, V9StackEntry> = BTreeMap::new();
    if let Some(brd) = doc.board.first() {
        for (k, v) in &brd.properties {
            if let Some(rest) = k.strip_prefix("V9_STACK_LAYER")
                && let Some((idx_str, field)) = rest.split_once('_')
                && let Ok(idx) = idx_str.parse::<u32>()
            {
                let entry = v9_layers.entry(idx).or_default();
                match field {
                    "NAME" => entry.name = v.clone(),
                    "LAYERID" => {
                        if let Ok(lid) = v.parse::<u32>() {
                            entry.layer_id = Some(lid);
                        }
                    }
                    "COPTHICK" => entry.cop_thick_nm = parse_ascii_coord_to_nm(v).ok(),
                    "DIELHEIGHT" => entry.diel_height_nm = parse_ascii_coord_to_nm(v).ok(),
                    "DIELCONST" => entry.diel_const = v.parse::<f64>().ok(),
                    "DIELMATERIAL" => entry.diel_material = v.clone(),
                    "DIELTYPE" => entry.diel_type = v.parse::<u8>().ok(),
                    "PULLBACKDISTANCE" => entry.pullback_nm = parse_ascii_coord_to_nm(v).ok(),
                    _ => {}
                }
            }
        }
    }

    // Add copper/mask/overlay/paste layers declared in the V9 stack to seen_names.
    for entry in v9_layers.values() {
        if let Some(lid) = entry.layer_id
            && let Some(cname) = v7_layer_id_to_canonical_name(lid)
            && cname != "MULTILAYER"
        {
            seen_names.insert(cname);
        }
    }

    let inner = inner_copper_slots(&seen_names, &v9_layers);
    let mut foreign_layers = Vec::new();
    for name in &seen_names {
        let mut fl = ForeignLayer::new(name);
        if let Some(func) = canonical_altium_layer_function(name, &inner) {
            fl = fl.with_function(func);
        }
        foreign_layers.push(fl);
    }
    (seen_names, v9_layers, foreign_layers)
}

/// The layer table shown before import: each layer, its automatic match and how many
/// primitives are on it.
fn layer_previews(doc: &AltiumBoardDoc) -> Vec<LayerPreview> {
    let (seen_names, _, foreign) = foreign_layers(doc);
    let matched = auto_map(&foreign);
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut count = |name: &str| *counts.entry(canonical_layer_name(name)).or_default() += 1;
    doc.pads.iter().for_each(|p| count(&p.common.layer));
    doc.tracks.iter().for_each(|t| count(&t.common.layer));
    doc.arcs.iter().for_each(|a| count(&a.common.layer));
    doc.fills.iter().for_each(|f| count(&f.common.layer));
    doc.texts.iter().for_each(|t| count(&t.common.layer));
    // The same choice between the two region lists as the import makes.
    let regions = if doc.shape_based_regions.is_empty() {
        &doc.regions
    } else {
        &doc.shape_based_regions
    };
    regions.iter().for_each(|r| count(&r.common.layer));
    doc.polygons
        .iter()
        .for_each(|p| count(p.get("LAYER").unwrap_or("TOP")));
    doc.dimensions
        .iter()
        .filter_map(|d| d.get("DIMENSIONLAYER").or_else(|| d.get("LAYER")))
        .for_each(&mut count);
    seen_names
        .into_iter()
        .map(|name| LayerPreview {
            matched: matched.resolve(&name),
            objects: counts.get(&name).copied().unwrap_or(0),
            name,
        })
        .collect()
}

fn build_layers_and_stack(
    doc: &AltiumBoardDoc,
    options: &ImportOptions,
    board: &mut Board,
    report: &mut ImportReport,
    source: Option<&str>,
) -> (LayerMap, Vec<StackLayer>, String) {
    let (seen_names, v9_layers, foreign_layers) = foreign_layers(doc);

    let mut resolved = if options.auto_map_unlisted {
        auto_map(&foreign_layers)
    } else {
        LayerMap::new()
    };
    resolved.apply_overrides(&options.layer_map);

    // Populate board.layers for standard + mapped layers.
    let mut defined: BTreeSet<LayerId> = BTreeSet::new();
    let mut planes: BTreeSet<LayerId> = BTreeSet::new();
    defined.insert(LayerId::F_CU);
    defined.insert(LayerId::B_CU);
    defined.insert(LayerId::EDGE_CUTS);
    for name in &seen_names {
        if let Some(id) = resolved.resolve(name) {
            if let Some(n) = name.strip_prefix("INTERNALPLANE")
                && id.is_copper()
            {
                planes.insert(id);
                // The plane's net as Altium recorded it for its own plane number; the key is
                // the ticad layer, so the writer finds it whatever the plane is renumbered to.
                let net = doc
                    .board
                    .first()
                    .and_then(|b| b.get(&format!("PLANE{n}NETNAME")))
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .unwrap_or("(No Net)");
                board.vars.user.insert(format!("{ALTIUM_PLANE_NET_PREFIX}{}", id.name()), net.to_owned());
                report.approx_object(
                    format!("layer:{name}"),
                    loc(source, &format!("layer/{name}")),
                    format!(
                        "internal plane imported as power copper layer {}: each split plane is a \
                         zone of its net, and the split lines and voids drawn on the plane are \
                         copper keep-outs; the zones come in unfilled, so fill zones to pour \
                         the plane",
                        id.name()
                    ),
                );
            }
            // Remember where layers without a fixed ticad counterpart came from, so the
            // writer puts them back (first source layer wins if several share one).
            if (name.starts_with("MECHANICAL") && id.0 >= LayerId::RESCUE.0)
                || name == "DRILLDRAWING"
                || name == "DRILLGUIDE"
            {
                board
                    .vars
                    .user
                    .entry(format!("{ALTIUM_LAYER_PREFIX}{}", id.name()))
                    .or_insert_with(|| name.clone());
            }
            defined.insert(id);
        } else if resolved.is_dropped(name) {
            report.drop_object(
                format!("layer:{name}"),
                loc(source, &format!("layer/{name}")),
                "layer dropped by layer mapping",
            );
        }
    }
    // Altium's names for mechanical layers ("Top Assembly", "Board Shape", ...) become the
    // user names of the layers they map to; the first source layer wins if several share one.
    // Layer names must be unique, so a repeated name gets the layer number added.
    let mech_names = doc.board.first().map(|b| mechanical_layer_names(&b.properties)).unwrap_or_default();
    let mut user_names: BTreeMap<LayerId, String> = BTreeMap::new();
    let mut mech_numbers: Vec<u32> = seen_names
        .iter()
        .filter_map(|name| name.strip_prefix("MECHANICAL")?.parse::<u32>().ok())
        .collect();
    mech_numbers.sort_unstable();
    for n in mech_numbers {
        let (Some(id), Some(user)) = (resolved.resolve(&format!("MECHANICAL{n}")), mech_names.get(&n)) else {
            continue;
        };
        if id.is_copper() || user_names.contains_key(&id) {
            continue;
        }
        // A name is taken by another layer's user name or by another layer's own ticad name
        // ("F.Fab" on mechanical 4 while F.Fab is a layer too).
        let taken = |u: &str| {
            user_names.values().any(|v| v.eq_ignore_ascii_case(u))
                || defined.iter().any(|d| *d != id && d.name().eq_ignore_ascii_case(u))
        };
        if id.name().eq_ignore_ascii_case(user) {
            continue;
        }
        let unique = if taken(user) { format!("{user} (Mechanical {n})") } else { user.clone() };
        user_names.insert(id, unique);
    }
    for id in &defined {
        let kind = if planes.contains(id) {
            "power"
        } else if id.is_copper() {
            "signal"
        } else {
            "user"
        };
        board.layers.push(LayerDef {
            id: *id,
            kind: kind.to_owned(),
            user_name: user_names.remove(id),
            function: None,
        });
    }

    // Build LayerStack from V9 stack entries.
    let mut stack_layers = Vec::new();
    let mut layer_summary_parts = Vec::new();
    for entry in v9_layers.values() {
        let cname_owned = entry
            .layer_id
            .and_then(v7_layer_id_to_canonical_name)
            .unwrap_or_default();
        let cname = cname_owned.as_str();
        if !cname.is_empty() {
            let mapped = resolved
                .resolve(cname)
                .map(|id| id.name())
                .unwrap_or_else(|| "unmapped".to_owned());
            layer_summary_parts.push(format!("{cname}={}->{mapped}", entry.name));
        }

        let (kind, kicad_name, thickness) = if entry.cop_thick_nm.is_some()
            || cname == "TOP"
            || cname == "BOTTOM"
            || cname.starts_with("MID")
            || cname.starts_with("INTERNALPLANE")
        {
            // Keep the Altium copper layer name ("Top", "Signal Layer 1") as the user name,
            // so the layer can be told apart and an Altium export writes the same name back.
            if let Some(id) = resolved.resolve(cname)
                && !entry.name.trim().is_empty()
                && let Some(def) = board.layers.iter_mut().find(|l| l.id == id)
            {
                def.user_name = Some(entry.name.trim().to_owned());
            }
            if let Some(id) = resolved.resolve(cname).filter(|id| planes.contains(id))
                && let Some(pb) = entry.pullback_nm
            {
                board.vars.user.insert(format!("{ALTIUM_PULLBACK_PREFIX}{}", id.name()), pb.to_string());
            }
            let kname = resolved
                .resolve(cname)
                .map(|id| id.name())
                .unwrap_or_else(|| entry.name.clone());
            (
                StackKind::Copper,
                kname,
                entry.cop_thick_nm.unwrap_or(35_000),
            )
        } else if cname == "TOPSOLDER" || cname == "BOTTOMSOLDER" {
            let kname = resolved
                .resolve(cname)
                .map(|id| id.name())
                .unwrap_or_else(|| entry.name.clone());
            (
                StackKind::SolderMask,
                kname,
                entry.diel_height_nm.unwrap_or(10_000),
            )
        } else if cname == "TOPOVERLAY" || cname == "BOTTOMOVERLAY" {
            let kname = resolved
                .resolve(cname)
                .map(|id| id.name())
                .unwrap_or_else(|| entry.name.clone());
            (StackKind::Silkscreen, kname, 0)
        } else if cname == "TOPPASTE" || cname == "BOTTOMPASTE" {
            let kname = resolved
                .resolve(cname)
                .map(|id| id.name())
                .unwrap_or_else(|| entry.name.clone());
            (StackKind::Paste, kname, 0)
        } else {
            (
                StackKind::Dielectric,
                entry.name.clone(),
                entry.diel_height_nm.unwrap_or(200_000),
            )
        };

        stack_layers.push(StackLayer {
            uid: Default::default(),
            name: kicad_name,
            kind,
            sub_type: if kind == StackKind::Dielectric {
                if entry.diel_type == Some(1) {
                    "core".to_owned()
                } else {
                    "prepreg".to_owned()
                }
            } else {
                String::new()
            },
            slab: Slab {
                thickness,
                thickness_locked: false,
                material: entry.diel_material.clone(),
                color: String::new(),
                epsilon_r: entry.diel_const,
                loss_tangent: None,
            },
            sublayers: Vec::new(),
            weight: None,
            roughness: Default::default(),
            cavity_height: None,
        });
    }

    if layer_summary_parts.is_empty() {
        for (k, v) in resolved.entries() {
            if let Some(id) = v {
                layer_summary_parts.push(format!("{k}->{id}"));
            }
        }
    }

    (resolved, stack_layers, layer_summary_parts.join(";"))
}

/// Mid layer or internal plane number of an Altium layer name (`MID3` -> 3, `INTERNALPLANE2`
/// -> 2), with whether it is a plane.
fn altium_inner_copper(name: &str) -> Option<(bool, u8)> {
    if let Some(n) = name.strip_prefix("MID").and_then(|r| r.parse::<u8>().ok()) {
        return (1..=30).contains(&n).then_some((false, n));
    }
    let n = name.strip_prefix("INTERNALPLANE")?.parse::<u8>().ok()?;
    (1..=16).contains(&n).then_some((true, n))
}

/// The inner copper slot (`In<n>.Cu`) of each Altium Mid layer and internal plane: in the
/// order of the V9 layer stack, as ticad numbers inner layers from the top. Layers that only
/// primitives use come after the stack's, Mid layers before planes, each by number.
fn inner_copper_slots(seen_names: &BTreeSet<String>, v9_layers: &BTreeMap<u32, V9StackEntry>) -> BTreeMap<String, u8> {
    let mut order: Vec<String> = v9_layers
        .values()
        .filter_map(|e| v7_layer_id_to_canonical_name(e.layer_id?))
        .filter(|n| altium_inner_copper(n).is_some())
        .collect();
    let mut rest: Vec<&String> = seen_names
        .iter()
        .filter(|n| altium_inner_copper(n).is_some() && !order.contains(n))
        .collect();
    rest.sort_by_key(|n| altium_inner_copper(n));
    order.extend(rest.into_iter().cloned());
    order.into_iter().zip(1..=30u8).collect()
}

#[derive(Default)]
struct V9StackEntry {
    name: String,
    layer_id: Option<u32>,
    cop_thick_nm: Option<Nm>,
    diel_height_nm: Option<Nm>,
    diel_const: Option<f64>,
    diel_material: String,
    diel_type: Option<u8>,
    /// How far an internal plane stops short of the board edge.
    pullback_nm: Option<Nm>,
}

fn v7_layer_id_to_canonical_name(lid: u32) -> Option<String> {
    if lid < 256 {
        let name = layer_id_to_name(lid as u8);
        return (name != "UNKNOWN").then(|| name.to_owned());
    }
    let cat = lid >> 16;
    let sub = lid & 0xFFFF;
    match cat {
        0x0100 => match sub {
            1 => Some("TOP".to_owned()),
            0xFFFF => Some("BOTTOM".to_owned()),
            n @ 2..=31 => Some(format!("MID{}", n - 1)),
            _ => None,
        },
        0x0101 => match sub {
            n @ 1..=16 => Some(format!("INTERNALPLANE{n}")),
            _ => None,
        },
        0x0103 => match sub {
            6 => Some("TOPOVERLAY".to_owned()),
            7 => Some("BOTTOMOVERLAY".to_owned()),
            8 => Some("TOPPASTE".to_owned()),
            9 => Some("BOTTOMPASTE".to_owned()),
            10 => Some("TOPSOLDER".to_owned()),
            11 => Some("BOTTOMSOLDER".to_owned()),
            _ => None,
        },
        _ => None,
    }
}

fn resolve_layer(map: &LayerMap, name: &str) -> Option<LayerId> {
    let up = canonical_layer_name(name);
    map.resolve(&up).or_else(|| map.resolve(name.trim()))
}

/// An Altium layer name as the layer map knows it: upper case, with the "PLANEn" that
/// polygon records keep (primitives are canonicalised when read) as "INTERNALPLANEn".
fn canonical_layer_name(name: &str) -> String {
    let up = name.trim().to_ascii_uppercase();
    match up.strip_prefix("PLANE").and_then(|n| n.parse::<u8>().ok()) {
        Some(n @ 1..=16) => format!("INTERNALPLANE{n}"),
        _ => up,
    }
}

fn ensure_referenced_layers(board: &mut Board) {
    let mut existing: BTreeSet<LayerId> = board.layers.iter().map(|l| l.id).collect();
    let mut needed: BTreeSet<LayerId> = BTreeSet::new();
    for t in &board.tracks {
        needed.insert(t.layer);
    }
    for v in &board.vias {
        needed.insert(v.layers.0);
        needed.insert(v.layers.1);
    }
    for z in &board.zones {
        for l in z.layers.iter() {
            needed.insert(l);
        }
    }
    for g in &board.graphics {
        needed.insert(g.layer);
    }
    for t in &board.texts {
        needed.insert(t.layer);
    }
    for fp in &board.footprints {
        needed.insert(fp.layer);
        for f in &fp.fields {
            needed.insert(f.layer);
        }
        for g in &fp.graphics {
            needed.insert(g.layer);
        }
    }
    for id in needed {
        if existing.insert(id) {
            let kind = if id.is_copper() { "signal" } else { "user" };
            board.layers.push(LayerDef {
                id,
                kind: kind.to_owned(),
                user_name: None,
                function: None,
            });
        }
    }
}

fn import_board_regions(
    doc: &AltiumBoardDoc,
    board: &mut Board,
    report: &mut ImportReport,
    uuids: &mut UuidGen,
    source: Option<&str>,
) {
    // The Board record holds the board shape exactly as drawn; the BoardRegion copies are
    // derived by Altium and can be a few internal units off, so they are only a fallback.
    let mut added_outline = false;
    if let Some(brd) = doc.board.first() {
        let mut verts: BTreeMap<usize, (Option<i64>, Option<i64>)> = BTreeMap::new();
        for (k, v) in &brd.properties {
            if let Some(rest) = k.strip_prefix("VX")
                && let Ok(vi) = rest.parse::<usize>()
                && let Ok(nm) = parse_ascii_coord_to_nm(v)
            {
                verts.entry(vi).or_default().0 = Some(nm);
            } else if let Some(rest) = k.strip_prefix("VY")
                && let Ok(vi) = rest.parse::<usize>()
                && let Ok(nm) = parse_ascii_coord_to_nm(v)
            {
                verts.entry(vi).or_default().1 = Some(nm);
            }
        }
        let arc_of = |vi: usize| -> Option<RegionArc> {
            let p = |k: &str| get_prop(&brd.properties, &format!("{k}{vi}"));
            if p("KIND").is_none_or(|k| k.trim() != "1") {
                return None;
            }
            let c = |k: &str| p(k).and_then(|v| parse_ascii_coord_to_nm(v).ok());
            let a = |k: &str| p(k).and_then(|v| v.trim().parse::<f64>().ok());
            Some(RegionArc { cx_nm: c("CX")?, cy_nm: c("CY")?, radius_nm: c("R")?, start_deg: a("SA")?, end_deg: a("EA")? })
        };
        let verts: Vec<(RegionVertex, Option<RegionArc>)> = verts
            .into_iter()
            .filter_map(|(vi, (x, y))| Some((RegionVertex { x_nm: x?, y_nm: y? }, arc_of(vi))))
            .collect();
        if verts.len() >= 3 {
            push_outline_edges(&verts, board, report, uuids, source, "board");
            added_outline = true;
            report.imported_objects += 1;
        }
    }

    if added_outline {
        return;
    }
    let mut board_regions: Vec<&AltiumRegion> = doc.board_regions.iter().collect();
    if board_regions.is_empty() {
        for r in doc.regions.iter().chain(doc.shape_based_regions.iter()) {
            if get_prop(&r.properties, "OBJECTKIND")
                .is_some_and(|k| k.eq_ignore_ascii_case("BoardRegion"))
            {
                board_regions.push(r);
            }
        }
    }

    for region in board_regions {
        if region.outline.len() < 3 {
            continue;
        }
        let verts: Vec<(RegionVertex, Option<RegionArc>)> = region
            .outline
            .iter()
            .enumerate()
            .map(|(i, v)| (*v, region.arcs.get(i).copied().flatten()))
            .collect();
        push_outline_edges(&verts, board, report, uuids, source, "board_region");
        report.imported_objects += 1;
    }

}

/// Add a closed board outline as Edge.Cuts lines and arcs. An arc vertex's edge runs from it to
/// the next vertex along its circle (Altium stores the arc's CCW angles, whichever way the
/// outline runs).
fn push_outline_edges(
    verts: &[(RegionVertex, Option<RegionArc>)],
    board: &mut Board,
    report: &mut ImportReport,
    uuids: &mut UuidGen,
    source: Option<&str>,
    what: &str,
) {
    let n = verts.len();
    for i in 0..n {
        let (va, arc) = verts[i];
        let vb = verts[(i + 1) % n].0;
        let (a, b) = (to_board_pt(va.x_nm, va.y_nm), to_board_pt(vb.x_nm, vb.y_nm));
        if a == b {
            continue;
        }
        let geom = match arc.filter(|r| r.radius_nm > 0) {
            Some(r) => {
                let span = (r.end_deg - r.start_deg).rem_euclid(360.0);
                let span = if span < 1e-9 { 360.0 } else { span };
                let m = (r.start_deg + span / 2.0).to_radians();
                let rr = r.radius_nm as f64;
                let mid = to_board_pt(r.cx_nm + (rr * m.cos()).round() as i64, r.cy_nm + (rr * m.sin()).round() as i64);
                Shape::Arc { start: a, mid, end: b }
            }
            None => Shape::Segment { a, b },
        };
        if arc.is_some() && matches!(geom, Shape::Segment { .. }) {
            report.approx_object(
                "board_outline",
                loc(source, what),
                "board outline arc with zero radius written as a straight segment",
            );
        }
        board.graphics.push(Graphic {
            geom: GraphicGeom::Simple(geom),
            layer: LayerId::EDGE_CUTS,
            width: 100_000,
            filled: false,
            net: NetId(0),
            uuid: uuids.next(),
        });
    }
}

fn import_classes(
    doc: &AltiumBoardDoc,
    board: &mut Board,
    comp_classes: &mut HashMap<String, Vec<String>>,
    report: &mut ImportReport,
    source: Option<&str>,
) {
    let rules = Arc::make_mut(&mut board.rules);
    for cls in &doc.classes {
        let is_super = cls
            .get("SUPERCLASS")
            .is_some_and(|v| v.eq_ignore_ascii_case("TRUE"));
        if is_super {
            continue;
        }
        let name = cls.get("NAME").unwrap_or("").trim().to_owned();
        if name.is_empty() {
            continue;
        }
        let kind = cls.get("KIND").unwrap_or("0").trim();
        let members = collect_indexed_members(&cls.properties);
        if kind == "0" || kind == "1" {
            // The class's own Altium keys (UNIQUEID, auto-generated class kind, ...).
            let extras = identity::encode_props(
                identity::extra_props(
                    &cls.properties,
                    &["RECORD", "INDEXFORSAVE", "NAME", "KIND", "SUPERCLASS"],
                )
                .into_iter()
                .filter(|(k, _)| {
                    !(k.starts_with('M') && k.len() > 1 && k[1..].bytes().all(|b| b.is_ascii_digit()))
                }),
            );
            board
                .vars
                .user
                .insert(format!("{}{kind}.{name}", identity::ALTIUM_CLASS_PREFIX), extras);
        }

        if kind == "0" {
            // Net class
            let idx = rules.netclasses().len();
            rules.netclasses_mut().push(NetClass {
                name,
                clearance: None,
                track_width: None,
                via_diameter: None,
                via_drill: None,
                diff_pair_gap: None,
                microvia_diameter: None,
                microvia_drill: None,
                diff_pair_width: None,
                diff_pair_via_gap: None,
                priority: None,
                patterns: Vec::new(),
            });
            for m in members {
                rules.net_to_class_mut().entry(m).or_default().push(idx);
            }
        } else if kind == "1" {
            // Component class
            for m in members {
                comp_classes.entry(m).or_default().push(name.clone());
            }
        } else {
            report.drop_object(
                format!("class:{kind}:{name}"),
                loc(source, &format!("class/{name}")),
                format!("unsupported Altium class kind '{kind}' for '{name}'"),
            );
        }
    }
}

fn collect_indexed_members(props: &PropertyList) -> Vec<String> {
    let mut indexed: BTreeMap<usize, String> = BTreeMap::new();
    for (k, v) in props {
        if let Some(rest) = k.strip_prefix('M')
            && !rest.is_empty()
            && rest.bytes().all(|b| b.is_ascii_digit())
            && let Ok(idx) = rest.parse::<usize>()
            && !v.trim().is_empty()
        {
            indexed.insert(idx, v.trim().to_owned());
        }
    }
    indexed.into_values().collect()
}

fn build_footprint(
    comp: &AltiumPropertyRecord,
    idx: usize,
    comment_text: Option<&str>,
    designator_text: Option<&str>,
    layer_map: &LayerMap,
    comp_classes: &HashMap<String, Vec<String>>,
    uuids: &mut UuidGen,
) -> Footprint {
    let x_nm = comp
        .get("X")
        .and_then(|s| parse_ascii_coord_to_nm(s).ok())
        .unwrap_or(0);
    let y_nm = comp
        .get("Y")
        .and_then(|s| parse_ascii_coord_to_nm(s).ok())
        .unwrap_or(0);
    let pos = to_board_pt(x_nm, y_nm);
    let angle = comp
        .get("ROTATION")
        .and_then(|s| s.trim().parse::<f64>().ok())
        .unwrap_or(0.0);
    let layer = comp
        .get("LAYER")
        .and_then(|l| resolve_layer(layer_map, l))
        .filter(|l| *l == LayerId::F_CU || *l == LayerId::B_CU)
        .unwrap_or(LayerId::F_CU);

    let reference = designator_text
        .or_else(|| comp.get("SOURCEDESIGNATOR"))
        .or_else(|| comp.get("DESIGNATOR"))
        .or_else(|| comp.get("NAME"))
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|| format!("U{}", idx + 1));

    let pattern = comp.get("PATTERN").unwrap_or("").trim().to_owned();
    let value = comment_text
        .or_else(|| comp.get("COMMENT"))
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|| pattern.clone());

    let lib_id = if pattern.is_empty() {
        "altium:component".to_owned()
    } else {
        format!("altium:{pattern}")
    };

    let fab_layer = if layer == LayerId::B_CU {
        LayerId::B_FAB
    } else {
        LayerId::F_FAB
    };
    let silk_layer = if layer == LayerId::B_CU {
        LayerId::B_SILKS
    } else {
        LayerId::F_SILKS
    };

    let name_on = comp
        .get("NAMEON")
        .is_none_or(|v| !v.eq_ignore_ascii_case("FALSE"));
    let comment_on = comp
        .get("COMMENTON")
        .is_some_and(|v| v.eq_ignore_ascii_case("TRUE"));

    let mut fields = vec![
        Field {
            name: "Reference".to_owned(),
            text: reference.clone(),
            layer: silk_layer,
            position: Point::ZERO,
            size: (1_000_000, 1_000_000),
            style: Default::default(),
            visible: name_on,
        },
        Field {
            name: "Value".to_owned(),
            text: value.clone(),
            layer: fab_layer,
            position: Point::ZERO,
            size: (1_000_000, 1_000_000),
            style: Default::default(),
            visible: comment_on,
        },
    ];

    // Preserve Altium identities (REQ_LIB_191): UNIQUEID and all SOURCE* properties as hidden fields.
    for (k, v) in &comp.properties {
        let up = k.to_ascii_uppercase();
        if (up == "UNIQUEID" || up.starts_with("SOURCE")) && !v.is_empty() {
            let mut f = Field::user(&format!("altium:{up}"), v);
            f.layer = fab_layer;
            f.visible = false;
            fields.push(f);
        }
    }
    // The other Component keys (CHANNELOFFSET, FOOTPRINTDESCRIPTION, ...) and the pose the
    // kept 3D bodies belong to.
    let extras = identity::component_extras(&comp.properties);
    if !extras.is_empty() {
        let mut f = Field::user(identity::ALTIUM_COMPONENT_FIELD, &extras);
        f.layer = fab_layer;
        fields.push(f);
    }
    let pose = identity::Pose { pos, angle, back: layer == LayerId::B_CU };
    let mut f = Field::user(identity::ALTIUM_POSE_FIELD, &pose.encode());
    f.layer = fab_layer;
    fields.push(f);

    let description = comp
        .get("SOURCEDESCRIPTION")
        .or_else(|| comp.get("DESCRIPTION"))
        .unwrap_or("")
        .to_owned();
    let locked = comp
        .get("LOCKED")
        .is_some_and(|v| v.eq_ignore_ascii_case("TRUE"));

    let cclass = comp_classes.get(&reference).cloned().unwrap_or_default();

    Footprint {
        lib_id,
        reference,
        value,
        pos,
        angle,
        layer,
        locked,
        pads: Vec::new(),
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Default::default(),
        description,
        keywords: String::new(),
        datasheet: String::new(),
        fields,
        component_class: cclass,
        heights: Heights::default(),
        embed_orientation: None,
        overrides: Default::default(),
        sheet_path: comp
            .get("SOURCEHIERARCHICALPATH")
            .unwrap_or("")
            .to_owned(),
        symbol_path: comp.get("SOURCEUNIQUEID").unwrap_or("").to_owned(),
        uuid: uuids.next(),
    }
}

fn map_pad_shape(shape_code: u8, sx: Nm, sy: Nm) -> PadShape {
    match shape_code {
        1 => {
            if sx == sy {
                PadShape::Circle
            } else {
                PadShape::Oval
            }
        }
        2 => PadShape::Rect,
        3 => PadShape::ChamferedRect {
            rratio: 0.25,
            chamfer_ratio: 0.25,
            corners: 0x0F,
        },
        9 => PadShape::RoundRect { rratio: 0.25 },
        _ => PadShape::Rect,
    }
}

fn build_pad(
    pad: &AltiumPad,
    net: NetId,
    board_copper: LayerSet,
    layer_map: &LayerMap,
    report: &mut ImportReport,
    uuids: &mut UuidGen,
    source: Option<&str>,
) -> Pad {
    let pos = to_board_pt(pad.x_nm, pad.y_nm);
    let is_multilayer = pad.common.layer.eq_ignore_ascii_case("MULTILAYER");

    let (kind, layers, drill) = if is_multilayer {
        let k = if pad.plated {
            PadKind::ThruHole
        } else {
            PadKind::NpThruHole
        };
        let mut ls = board_copper;
        ls.insert(LayerId::F_MASK);
        ls.insert(LayerId::B_MASK);
        let d = if pad.hole_size_nm > 0 {
            Some(Drill {
                size: (pad.hole_size_nm, pad.hole_size_nm),
                offset: Point::ZERO,
                info: Default::default(),
            })
        } else {
            None
        };
        (k, ls, d)
    } else {
        let cu = resolve_layer(layer_map, &pad.common.layer).unwrap_or(LayerId::F_CU);
        let mut ls = LayerSet::EMPTY;
        ls.insert(cu);
        if cu == LayerId::F_CU {
            ls.insert(LayerId::F_PASTE);
            ls.insert(LayerId::F_MASK);
        } else if cu == LayerId::B_CU {
            ls.insert(LayerId::B_PASTE);
            ls.insert(LayerId::B_MASK);
        }
        (PadKind::Smd, ls, None)
    };

    let (sx, sy, shape_code) = if pad.common.layer.eq_ignore_ascii_case("BOTTOM") {
        (pad.x_size_bot_nm, pad.y_size_bot_nm, pad.shape_bot)
    } else {
        (pad.x_size_top_nm, pad.y_size_top_nm, pad.shape_top)
    };
    let size = (sx.max(1), sy.max(1));
    let shape = map_pad_shape(shape_code, size.0, size.1);

    if shape_code == 9 {
        report.approx_object(
            format!("pad:{}", pad.name),
            loc(source, &format!("pad/{}", pad.name)),
            "rounded-rectangle pad corner radius approximated as 0.25",
        );
    }
    if pad.hole_size_nm > 0 {
        if let Some(ht) = get_prop(&pad.properties, "HOLETYPE").filter(|v| {
            let t = v.trim();
            !t.is_empty() && t != "0" && !t.eq_ignore_ascii_case("Round")
        }) {
            report.approx_object(
                format!("pad:{}", pad.name),
                loc(source, &format!("pad/{}", pad.name)),
                format!("non-round pad hole shape '{ht}' approximated as round"),
            );
        }
        if get_prop(&pad.properties, "HOLEWIDTH")
            .and_then(|s| parse_ascii_coord_to_nm(s).ok())
            .is_some_and(|w| w > 0)
        {
            report.approx_object(
                format!("pad:{}", pad.name),
                loc(source, &format!("pad/{}", pad.name)),
                "pad slot hole width (HOLEWIDTH) ignored",
            );
        }
    }
    if ["PADXOFFSET0", "PADYOFFSET0"].iter().any(|k| {
        get_prop(&pad.properties, k)
            .and_then(|s| parse_ascii_coord_to_nm(s).ok())
            .is_some_and(|v| v != 0)
    }) {
        report.approx_object(
            format!("pad:{}", pad.name),
            loc(source, &format!("pad/{}", pad.name)),
            "per-layer pad hole offset (PADXOFFSET/PADYOFFSET) ignored",
        );
    }
    let mask_margin = manual_expansion(pad, "SOLDERMASKEXPANSIONMODE", "CSE", "SOLDERMASKEXPANSION_MANUAL");
    let paste_margin = manual_expansion(pad, "PASTEMASKEXPANSIONMODE", "CPE", "PASTEMASKEXPANSION_MANUAL");

    let mut padstack = Padstack {
        uuid: uuids.next(),
        mode: PadstackMode::Normal,
        layers: Vec::new(),
        extra: Vec::new(),
        back_drill: Default::default(),
        post_machining: Vec::new(),
        protection: Default::default(),
        test_point: None,
        library: String::new(),
        applied: String::new(),
        slot: None,
        sizing: Default::default(),
    };

    if is_multilayer {
        let top_s = LayerShape {
            shape: map_pad_shape(pad.shape_top, pad.x_size_top_nm, pad.y_size_top_nm),
            size: (pad.x_size_top_nm.max(1), pad.y_size_top_nm.max(1)),
        };
        let mid_s = LayerShape {
            shape: map_pad_shape(pad.shape_mid, pad.x_size_mid_nm, pad.y_size_mid_nm),
            size: (pad.x_size_mid_nm.max(1), pad.y_size_mid_nm.max(1)),
        };
        let bot_s = LayerShape {
            shape: map_pad_shape(pad.shape_bot, pad.x_size_bot_nm, pad.y_size_bot_nm),
            size: (pad.x_size_bot_nm.max(1), pad.y_size_bot_nm.max(1)),
        };
        if top_s != mid_s || mid_s != bot_s {
            padstack.mode = PadstackMode::FrontInnerBack;
            padstack.layers = vec![
                (LayerId::F_CU, top_s),
                (LayerId::inner(1), mid_s),
                (LayerId::B_CU, bot_s),
            ];
        }
    }

    Pad {
        number: pad.name.clone(),
        kind,
        shape,
        pos,
        angle: pad.rotation_deg,
        size,
        drill,
        layers,
        net,
        clearance: None,
        mask_margin,
        mask_paste: MaskPaste { paste_margin, ..MaskPaste::default() },
        unused: UnusedLayers::default(),
        padstack,
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: Default::default(),
        uuid: uuids.next(),
    }
}

/// A pad's manual mask or paste expansion: the `value_key` (CSE, CPE) the binary form and
/// Altium's ASCII save both carry, else the `*_MANUAL` key (which Altium's ASCII save leaves at
/// 0mil whatever the expansion). `None` when the pad follows the rules.
fn manual_expansion(pad: &AltiumPad, mode_key: &str, value_key: &str, manual_key: &str) -> Option<Nm> {
    let get = |k: &str| get_prop(&pad.properties, k).map(str::trim);
    if !get(mode_key).is_some_and(|m| m.eq_ignore_ascii_case("Manual")) {
        return None;
    }
    let value = get(value_key).or_else(|| get(manual_key)).unwrap_or("0mil");
    Some(parse_ascii_coord_to_nm(value).unwrap_or(0))
}

/// A via's solder mask expansion as [`ALTIUM_VIA_MASK`] text.
fn via_mask_setting(via: &AltiumVia) -> String {
    let get = |k: &str| get_prop(&via.properties, k).map(str::trim);
    let manual = get("SOLDERMASKEXPANSIONMODE").is_some_and(|m| m.eq_ignore_ascii_case("Manual"));
    if !manual {
        return "Rule".to_owned();
    }
    let expansion = get("CSE").or_else(|| get("SOLDERMASKEXPANSION_MANUAL")).unwrap_or("0mil");
    let from_hole = get("SOLDERMASKEXPANSIONFROMHOLEEDGE").is_some_and(|v| v.eq_ignore_ascii_case("TRUE"));
    format!("Manual|{expansion}|{}", if from_hole { "TRUE" } else { "FALSE" })
}

fn build_via(via: &AltiumVia, net: NetId, layer_map: &LayerMap, uuids: &mut UuidGen) -> Via {
    let start = resolve_layer(layer_map, &via.start_layer)
        .filter(|l| l.is_copper())
        .unwrap_or(LayerId::F_CU);
    let end = resolve_layer(layer_map, &via.end_layer)
        .filter(|l| l.is_copper())
        .unwrap_or(LayerId::B_CU);
    Via {
        pos: to_board_pt(via.x_nm, via.y_nm),
        size: via.diameter_nm.max(1),
        drill: via.hole_size_nm.max(1),
        layers: (start, end),
        net,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack {
            uuid: uuids.next(),
            mode: PadstackMode::Normal,
            layers: Vec::new(),
            extra: Vec::new(),
            back_drill: Default::default(),
            post_machining: Vec::new(),
            // Altium tents each side of a via or leaves it open.
            protection: Protection {
                top: Some(SideProtection { open: via.common.flags & 0x0020 == 0, ..Default::default() }),
                bottom: Some(SideProtection { open: via.common.flags & 0x0040 == 0, ..Default::default() }),
            },
            test_point: None,
            library: String::new(),
            applied: String::new(),
            slot: None,
            sizing: Default::default(),
        },
        uuid: uuids.next(),
        drill_info: Default::default(),
    }
}

#[allow(clippy::too_many_arguments)]
fn import_track(
    trk: &AltiumTrack,
    net: NetId,
    layer_map: &LayerMap,
    board: &mut Board,
    footprints: &mut [Footprint],
    report: &mut ImportReport,
    uuids: &mut UuidGen,
    source: Option<&str>,
) {
    let Some(layer) = resolve_layer(layer_map, &trk.common.layer) else {
        report.drop_object(
            format!("track:{}", trk.common.layer),
            loc(source, "track"),
            format!("unmapped layer '{}'", trk.common.layer),
        );
        return;
    };
    let a = to_board_pt(trk.x1_nm, trk.y1_nm);
    let b = to_board_pt(trk.x2_nm, trk.y2_nm);
    let width = trk.width_nm.max(0);

    let plane = is_altium_plane(&trk.common.layer) && layer.is_copper();
    if (trk.common.flags & KEEPOUT_FLAG != 0 || plane) && layer.is_copper() {
        let restrictions = if plane {
            R_COPPER
        } else {
            keepout_restrictions_or_all(&trk.properties, TRACK_RESTRICTIONS_OFFSET, "track", report, source)
        };
        let prim = KeepoutPrim::Track { a, b, width, restrictions };
        let fp = trk.common.component_index.and_then(|ci| usize::try_from(ci).ok());
        let uuid = import_keepout_prim(prim, layer, fp, board, footprints, report, uuids, source);
        if plane && let Some(uuid) = uuid {
            mark_plane_prim(board, &uuid, if trk.common.plane_outline { ALTIUM_PLANE_OUTLINE_MARK } else { ALTIUM_PLANE_VOID_MARK });
        }
        return;
    }

    if let Some(ci) = trk.common.component_index
        && ci >= 0
        && (ci as usize) < footprints.len()
    {
        let fp = &mut footprints[ci as usize];
        fp.graphics.push(Graphic {
            geom: GraphicGeom::Simple(Shape::Segment { a, b }),
            layer,
            width,
            filled: false,
            net,
            uuid: uuids.next(),
        });
        report.imported_objects += 1;
        return;
    }

    if layer.is_copper() {
        board.tracks.push(Track {
            geom: TrackGeom::Segment { a, b },
            width,
            layer,
            net,
            locked: false,
            uuid: uuids.next(),
        });
    } else {
        board.graphics.push(Graphic {
            geom: GraphicGeom::Simple(Shape::Segment { a, b }),
            layer,
            width,
            filled: false,
            net,
            uuid: uuids.next(),
        });
    }
    report.imported_objects += 1;
}

/// Zone priority of static copper (Altium Fills and copper Regions), above every Polygon
/// (priority 0): Altium pours clear primitives, so the pours must not overlap static copper.
const STATIC_COPPER_PRIORITY: u32 = 1;

/// Byte offsets of the keep-out restrictions in binary Arcs6 and Tracks6 records, from the
/// start of the record body (after the type byte and length). Older, shorter records stop
/// before it.
const ARC_RESTRICTIONS_OFFSET: usize = 56;
const TRACK_RESTRICTIONS_OFFSET: usize = 45;

/// A keep-out primitive's KEEPOUTRESTRICTIONS: the ASCII property, else the byte in the binary
/// record. `None` when the record has neither; the caller then uses Altium's default
/// (everything). A value with no known restriction bit is read as everything too.
fn keepout_restrictions(props: &PropertyList, binary_offset: usize) -> Option<u8> {
    let ascii = get_prop(props, "KEEPOUTRESTRICTIONS").and_then(|v| v.trim().parse::<u8>().ok());
    let binary = || {
        let hex = get_prop(props, "RAW_BINARY_RECORD")?;
        let i = binary_offset * 2;
        u8::from_str_radix(hex.get(i..i + 2)?, 16).ok()
    };
    ascii.or_else(binary).map(|r| match r & RESTRICT_ALL {
        0 => RESTRICT_ALL,
        r => r,
    })
}

/// [`keepout_restrictions`], reporting the fallback to "everything" when the record has none.
fn keepout_restrictions_or_all(
    props: &PropertyList,
    binary_offset: usize,
    item: &str,
    report: &mut ImportReport,
    source: Option<&str>,
) -> u8 {
    keepout_restrictions(props, binary_offset).unwrap_or_else(|| {
        report.approx_object(
            item.to_owned(),
            loc(source, item),
            "keep-out record has no restrictions; imported as keeping out everything",
        );
        RESTRICT_ALL
    })
}

/// The Altium layer is an internal plane (`INTERNALPLANE<n>`), where primitives are voids.
fn is_altium_plane(layer: &str) -> bool {
    // Primitives carry the canonical "INTERNALPLANEn"; polygon records keep the file's
    // "PLANEn" (or a display name such as "Internal Plane n").
    let up: String = layer.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_uppercase();
    let rest = up.strip_prefix("INTERNALPLANE").or_else(|| up.strip_prefix("PLANE"));
    rest.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Record that the keep-out zone `uuid` is a void drawn on an Altium internal plane (`mark`:
/// see [`ALTIUM_PLANE_PRIM_PREFIX`]).
fn mark_plane_prim(board: &mut Board, uuid: &str, mark: &str) {
    board.vars.user.insert(format!("{ALTIUM_PLANE_PRIM_PREFIX}{uuid}"), mark.to_owned());
}

/// A copper keep-out zone for a void on an Altium internal plane.
fn plane_void_zone(layer: LayerId, outline: Vec<Vec<Point>>, uuid: String) -> Zone {
    Zone {
        net: NetId(0),
        layers: LayerSet::single(layer),
        name: String::new(),
        priority: 0,
        outline,
        fills: Arc::new(Vec::new()),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: Some(keepout_from_restrictions(R_COPPER)),
        pad_connection: ZoneConnection::None,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid,
    }
}

/// An Altium keep-out track or arc on copper becomes a keep-out area of its stroked shape, on
/// the board or in its footprint, with the primitive kept in a board var for the export.
/// Returns the zone's uuid.
#[allow(clippy::too_many_arguments)]
fn import_keepout_prim(
    prim: KeepoutPrim,
    layer: LayerId,
    footprint: Option<usize>,
    board: &mut Board,
    footprints: &mut [Footprint],
    report: &mut ImportReport,
    uuids: &mut UuidGen,
    source: Option<&str>,
) -> Option<String> {
    let outline = prim.outline();
    if outline.is_empty() {
        report.drop_object(
            "keepout:zero-width",
            loc(source, "keepout"),
            "keep-out track or arc with no width covers no area",
        );
        return None;
    }
    let mut layers = LayerSet::EMPTY;
    layers.insert(layer);
    let uuid = uuids.next();
    let ret = uuid.clone();
    board.vars.user.insert(format!("{ALTIUM_KEEPOUT_PRIM_PREFIX}{uuid}"), prim.encode());
    let zone = Zone {
        net: NetId(0),
        layers,
        name: String::new(),
        priority: 0,
        outline,
        fills: Arc::new(Vec::new()),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: Some(keepout_from_restrictions(prim.restrictions())),
        pad_connection: ZoneConnection::None,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid,
    };
    push_owned_zone(zone, footprint, board, footprints);
    report.imported_objects += 1;
    Some(ret)
}

/// Add `zone` (in board coordinates) to footprint `footprint` when it has one, else to the board.
fn push_owned_zone(zone: Zone, footprint: Option<usize>, board: &mut Board, footprints: &mut [Footprint]) {
    match footprint.and_then(|ci| footprints.get_mut(ci)) {
        Some(fp) => {
            // Footprint zones are in the footprint's own frame.
            let mut zone = zone;
            let (pos, angle) = (fp.pos, fp.angle);
            for ring in &mut zone.outline {
                for p in ring.iter_mut() {
                    *p = Point::new(p.x - pos.x, p.y - pos.y).rotated(-angle);
                }
            }
            fp.zones.push(zone);
        }
        None => {
            board.zones.push(zone);
        }
    }
}

fn arc_point(center: Point, radius: Nm, angle_deg: f64) -> Point {
    let rad = angle_deg.to_radians();
    let dx = (radius as f64 * rad.cos()).round() as Nm;
    let dy = -(radius as f64 * rad.sin()).round() as Nm;
    Point::new(center.x + dx, center.y + dy)
}

#[allow(clippy::too_many_arguments)]
fn import_arc(
    arc: &AltiumArc,
    net: NetId,
    layer_map: &LayerMap,
    board: &mut Board,
    footprints: &mut [Footprint],
    report: &mut ImportReport,
    uuids: &mut UuidGen,
    source: Option<&str>,
) {
    let Some(layer) = resolve_layer(layer_map, &arc.common.layer) else {
        report.drop_object(
            format!("arc:{}", arc.common.layer),
            loc(source, "arc"),
            format!("unmapped layer '{}'", arc.common.layer),
        );
        return;
    };
    let center = to_board_pt(arc.center_x_nm, arc.center_y_nm);
    let r = arc.radius_nm.max(0);
    let width = arc.width_nm.max(0);
    let sweep = (arc.end_angle_deg - arc.start_angle_deg).rem_euclid(360.0);
    let is_full_circle = sweep < 1e-4 || (360.0 - sweep) < 1e-4;

    let plane = is_altium_plane(&arc.common.layer) && layer.is_copper();
    if (arc.common.flags & KEEPOUT_FLAG != 0 || plane) && layer.is_copper() {
        let restrictions = if plane {
            R_COPPER
        } else {
            keepout_restrictions_or_all(&arc.properties, ARC_RESTRICTIONS_OFFSET, "arc", report, source)
        };
        let prim = KeepoutPrim::Arc {
            center,
            radius: r,
            start_deg: arc.start_angle_deg,
            end_deg: arc.end_angle_deg,
            width,
            restrictions,
        };
        let fp = arc.common.component_index.and_then(|ci| usize::try_from(ci).ok());
        let uuid = import_keepout_prim(prim, layer, fp, board, footprints, report, uuids, source);
        if plane && let Some(uuid) = uuid {
            mark_plane_prim(board, &uuid, if arc.common.plane_outline { ALTIUM_PLANE_OUTLINE_MARK } else { ALTIUM_PLANE_VOID_MARK });
        }
        return;
    }

    if let Some(ci) = arc.common.component_index
        && ci >= 0
        && (ci as usize) < footprints.len()
    {
        let fp = &mut footprints[ci as usize];
        let shape = if is_full_circle {
            Shape::Circle { center, radius: r }
        } else {
            let start = arc_point(center, r, arc.start_angle_deg);
            let mid = arc_point(center, r, arc.start_angle_deg + sweep * 0.5);
            let end = arc_point(center, r, arc.end_angle_deg);
            Shape::Arc { start, mid, end }
        };
        fp.graphics.push(Graphic {
            geom: GraphicGeom::Simple(shape),
            layer,
            width,
            filled: false,
            net,
            uuid: uuids.next(),
        });
        report.imported_objects += 1;
        return;
    }

    if layer.is_copper() {
        if is_full_circle {
            let p0 = arc_point(center, r, 0.0);
            let p90 = arc_point(center, r, 90.0);
            let p180 = arc_point(center, r, 180.0);
            let p270 = arc_point(center, r, 270.0);
            for (s, m, e) in [(p0, p90, p180), (p180, p270, p0)] {
                board.tracks.push(Track {
                    geom: TrackGeom::Arc {
                        start: s,
                        mid: m,
                        end: e,
                    },
                    width,
                    layer,
                    net,
                    locked: false,
                    uuid: uuids.next(),
                });
            }
        } else {
            let start = arc_point(center, r, arc.start_angle_deg);
            let mid = arc_point(center, r, arc.start_angle_deg + sweep * 0.5);
            let end = arc_point(center, r, arc.end_angle_deg);
            board.tracks.push(Track {
                geom: TrackGeom::Arc { start, mid, end },
                width,
                layer,
                net,
                locked: false,
                uuid: uuids.next(),
            });
        }
    } else {
        let shape = if is_full_circle {
            Shape::Circle { center, radius: r }
        } else {
            let start = arc_point(center, r, arc.start_angle_deg);
            let mid = arc_point(center, r, arc.start_angle_deg + sweep * 0.5);
            let end = arc_point(center, r, arc.end_angle_deg);
            Shape::Arc { start, mid, end }
        };
        board.graphics.push(Graphic {
            geom: GraphicGeom::Simple(shape),
            layer,
            width,
            filled: false,
            net,
            uuid: uuids.next(),
        });
    }
    report.imported_objects += 1;
}

fn fill_corners(fill: &AltiumFill) -> Vec<Point> {
    let cx = (fill.x1_nm + fill.x2_nm) / 2;
    let cy = (fill.y1_nm + fill.y2_nm) / 2;
    let center = to_board_pt(cx, cy);
    let hx = ((fill.x2_nm - fill.x1_nm) / 2).abs();
    let hy = ((fill.y2_nm - fill.y1_nm) / 2).abs();
    [
        Point::new(-hx, -hy),
        Point::new(hx, -hy),
        Point::new(hx, hy),
        Point::new(-hx, hy),
    ]
    .into_iter()
    .map(|p| p.rotated(fill.rotation_deg) + center)
    .collect()
}

#[allow(clippy::too_many_arguments)]
fn import_fill(
    fill: &AltiumFill,
    net: NetId,
    layer_map: &LayerMap,
    board: &mut Board,
    footprints: &mut [Footprint],
    report: &mut ImportReport,
    uuids: &mut UuidGen,
    source: Option<&str>,
) {
    let Some(layer) = resolve_layer(layer_map, &fill.common.layer) else {
        report.drop_object(
            format!("fill:{}", fill.common.layer),
            loc(source, "fill"),
            format!("unmapped layer '{}'", fill.common.layer),
        );
        return;
    };
    let corners = fill_corners(fill);

    if layer.is_copper() && is_altium_plane(&fill.common.layer) {
        let uuid = uuids.next();
        mark_plane_prim(board, &uuid, ALTIUM_PLANE_FILL_MARK);
        let fp = fill.common.component_index.and_then(|ci| usize::try_from(ci).ok());
        push_owned_zone(plane_void_zone(layer, vec![corners], uuid), fp, board, footprints);
        report.imported_objects += 1;
        return;
    }

    if let Some(ci) = fill.common.component_index
        && ci >= 0
        && (ci as usize) < footprints.len()
    {
        let fp = &mut footprints[ci as usize];
        fp.graphics.push(Graphic {
            geom: GraphicGeom::Poly(corners),
            layer,
            width: 0,
            filled: true,
            net,
            uuid: uuids.next(),
        });
        report.imported_objects += 1;
        return;
    }

    if layer.is_copper() {
        let mut ls = LayerSet::EMPTY;
        ls.insert(layer);
        let uuid = uuids.next();
        // Static copper like a Region; the mark tells the Altium writer to save a Fill again.
        board.vars.user.insert(
            format!("{ALTIUM_REGION_ZONE_PREFIX}{uuid}"),
            ALTIUM_FILL_ZONE_MARK.to_owned(),
        );
        board.zones.push(Zone {
            net,
            layers: ls,
            name: String::new(),
            priority: STATIC_COPPER_PRIORITY,
            outline: vec![corners.clone()],
            fills: Arc::new(vec![(layer, corners)]),
            clearance: board.rules.clearance,
            min_thickness: 100_000,
            thermal_gap: 250_000,
            thermal_bridge_width: 250_000,
            keepout: None,
            pad_connection: ZoneConnection::Thermal,
            island_removal: 0,
            min_island_area: 0.0,
            filled: true,
            teardrop: false,
            smoothing: None,
            uuid,
        });
    } else {
        board.graphics.push(Graphic {
            geom: GraphicGeom::Poly(corners),
            layer,
            width: 0,
            filled: true,
            net,
            uuid: uuids.next(),
        });
    }
    report.imported_objects += 1;
}

/// How split-plane zones connect and keep clear, from the board-wide PlaneConnect and
/// PlaneClearance rules (Altium's defaults without them).
struct PlaneSettings {
    clearance: Nm,
    connection: ZoneConnection,
    thermal_gap: Nm,
    spoke_width: Nm,
}

impl PlaneSettings {
    fn from_rules(rules: &[AltiumPropertyRecord]) -> Self {
        let mut s = PlaneSettings {
            clearance: 508_000,
            connection: ZoneConnection::Thermal,
            thermal_gap: 254_000,
            spoke_width: 254_000,
        };
        // The highest-priority (lowest PRIORITY) enabled board-wide rule of each kind wins.
        let board_wide = |kind: &str| {
            rules
                .iter()
                .filter(|r| r.get("RULEKIND").is_some_and(|k| k.trim() == kind))
                .filter(|r| r.get("ENABLED").is_none_or(|v| !v.eq_ignore_ascii_case("FALSE")))
                .filter(|r| {
                    ["SCOPE1EXPRESSION", "SCOPE2EXPRESSION"]
                        .iter()
                        .all(|k| r.get(k).is_none_or(|v| v.trim().eq_ignore_ascii_case("All")))
                })
                .min_by_key(|r| r.get("PRIORITY").and_then(|p| p.trim().parse::<u32>().ok()).unwrap_or(u32::MAX))
        };
        let nm = |r: &AltiumPropertyRecord, key: &str| r.get(key).and_then(|v| parse_ascii_coord_to_nm(v).ok());
        if let Some(r) = board_wide("PlaneClearance")
            && let Some(c) = nm(r, "CLEARANCE")
        {
            s.clearance = c;
        }
        if let Some(r) = board_wide("PlaneConnect") {
            let style = r.get("PLANECONNECTSTYLE").unwrap_or("Relief").trim();
            s.connection = if style.eq_ignore_ascii_case("Direct") {
                ZoneConnection::Full
            } else if style.eq_ignore_ascii_case("NoConnect") {
                ZoneConnection::None
            } else {
                ZoneConnection::Thermal
            };
            s.thermal_gap = nm(r, "RELIEFAIRGAP").unwrap_or(s.thermal_gap);
            s.spoke_width = nm(r, "RELIEFCONDUCTORWIDTH").unwrap_or(s.spoke_width);
        }
        s
    }
}

/// Altium nests split planes: a split drawn inside another takes its area from it. Give each
/// split-plane zone a priority one above every split on its layer whose bounding box
/// contains its own, so inner splits win in ticad's fill.
fn order_split_planes(board: &mut Board) {
    type Bbox = (Nm, Nm, Nm, Nm);
    let planes: BTreeSet<LayerId> = board.layers.iter().filter(|l| l.kind == "power").map(|l| l.id).collect();
    let bbox = |z: &Zone| -> Option<Bbox> {
        let pts = z.outline.first()?;
        let (mut x0, mut y0, mut x1, mut y1) = (Nm::MAX, Nm::MAX, Nm::MIN, Nm::MIN);
        for p in pts {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        Some((x0, y0, x1, y1))
    };
    let splits: Vec<(usize, LayerId, Bbox)> = board
        .zones
        .iter()
        .enumerate()
        .filter(|(_, z)| z.keepout.is_none())
        .filter_map(|(i, z)| {
            let l = z.layers.iter().next()?;
            (z.layers == LayerSet::single(l) && planes.contains(&l)).then_some((i, l, bbox(z)?))
        })
        .collect();
    for &(i, layer, b) in &splits {
        let depth = splits
            .iter()
            .filter(|&&(j, l, o)| {
                j != i && l == layer && o.0 <= b.0 && o.1 <= b.1 && o.2 >= b.2 && o.3 >= b.3 && o != b
            })
            .count();
        board.zones[i].priority = depth as u32;
    }
}

#[allow(clippy::too_many_arguments)]
fn import_polygon(
    poly: &AltiumPropertyRecord,
    idx: usize,
    plane: &PlaneSettings,
    resolve_net_idx: &dyn Fn(Option<i16>) -> NetId,
    resolve_net_name: &dyn Fn(&str) -> NetId,
    layer_map: &LayerMap,
    board: &mut Board,
    report: &mut ImportReport,
    uuids: &mut UuidGen,
    source: Option<&str>,
) -> Option<usize> {
    let layer_str = poly.get("LAYER").unwrap_or("TOP");
    let Some(layer) = resolve_layer(layer_map, layer_str) else {
        report.drop_object(
            format!("polygon:{idx}"),
            loc(source, &format!("polygon/{idx}")),
            format!("unmapped layer '{layer_str}'"),
        );
        return None;
    };

    let mut verts: BTreeMap<usize, (Option<i64>, Option<i64>)> = BTreeMap::new();
    for (k, v) in &poly.properties {
        if let Some(rest) = k.strip_prefix("VX")
            && let Ok(vi) = rest.parse::<usize>()
            && let Ok(nm) = parse_ascii_coord_to_nm(v)
        {
            verts.entry(vi).or_default().0 = Some(nm);
        } else if let Some(rest) = k.strip_prefix("VY")
            && let Ok(vi) = rest.parse::<usize>()
            && let Ok(nm) = parse_ascii_coord_to_nm(v)
        {
            verts.entry(vi).or_default().1 = Some(nm);
        }
    }
    let pts: Vec<Point> = verts
        .into_values()
        .filter_map(|(x, y)| Some(to_board_pt(x?, y?)))
        .collect();
    if pts.len() < 3 {
        report.drop_object(
            format!("polygon:{idx}"),
            loc(source, &format!("polygon/{idx}")),
            "polygon has fewer than 3 outline vertices",
        );
        return None;
    }

    let net = poly
        .get("NET")
        .map(|raw| {
            let trimmed = raw.trim();
            if let Ok(net_idx) = trimmed.parse::<i16>() {
                resolve_net_idx(Some(net_idx))
            } else {
                resolve_net_name(trimmed)
            }
        })
        .unwrap_or(NetId(0));
    let name = poly.get("NAME").unwrap_or("").to_owned();
    let mut ls = LayerSet::EMPTY;
    ls.insert(layer);

    if is_altium_plane(layer_str) && layer.is_copper() {
        // A split plane: the plane's copper of one net within the outline. Altium draws the
        // plane copper itself; ticad pours it as a zone. The priorities that let an inner
        // split cut into the one around it are set once all polygons are in.
        board.zones.push(Zone {
            net,
            layers: ls,
            name,
            priority: 0,
            outline: vec![pts],
            fills: Arc::new(Vec::new()),
            clearance: plane.clearance.max(board.rules.clearance),
            min_thickness: 100_000,
            thermal_gap: plane.thermal_gap,
            thermal_bridge_width: plane.spoke_width,
            keepout: None,
            pad_connection: plane.connection,
            island_removal: 1,
            min_island_area: 0.0,
            filled: false,
            teardrop: false,
            smoothing: None,
            uuid: uuids.next(),
        });
        report.imported_objects += 1;
        // Split planes carry no pour fragments: the plane zone stays unfilled.
        return None;
    }

    let min_thickness = poly
        .get("NECKWIDTHTHRESHOLD")
        .or_else(|| poly.get("MINPRIMLENGTH"))
        .or_else(|| poly.get("TRACKWIDTH"))
        .and_then(|s| parse_ascii_coord_to_nm(s).ok())
        .filter(|&w| w > 0)
        .unwrap_or(100_000);
    // Zone island removal: 0 removes every island, 1 keeps them, 2 removes small ones.
    let is_true = |key: &str| poly.get(key).is_some_and(|v| v.eq_ignore_ascii_case("TRUE"));
    let (island_removal, min_island_area) = if is_true("REMOVEISLANDSBYAREA") {
        // AREATHRESHOLD is in Altium internal units squared (1 unit = 2.54 nm).
        let area = poly
            .get("AREATHRESHOLD")
            .and_then(|s| s.trim().parse::<f64>().ok())
            .map_or(0.0, |a| a * (2.54e-6 * 2.54e-6));
        (2, area)
    } else if is_true("REMOVEDEAD") {
        (0, 0.0)
    } else {
        (1, 0.0)
    };
    if let Some(hatch) = poly.get("HATCHSTYLE").filter(|h| {
        let t = h.trim();
        !t.is_empty() && !t.eq_ignore_ascii_case("Solid") && !t.eq_ignore_ascii_case("None")
    }) {
        report.approx_object(
            format!("polygon:{idx}"),
            loc(source, &format!("polygon/{idx}")),
            format!("polygon hatch style '{hatch}' approximated as solid fill"),
        );
    }

    board.zones.push(Zone {
        net,
        layers: ls,
        name,
        priority: 0,
        outline: vec![pts],
        fills: Arc::new(Vec::new()),
        clearance: board.rules.clearance,
        min_thickness,
        thermal_gap: board.zone_defaults.thermal_gap,
        thermal_bridge_width: board.zone_defaults.thermal_bridge_width,
        keepout: None,
        pad_connection: board.zone_defaults.pad_connection,
        island_removal,
        min_island_area,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: uuids.next(),
    });
    report.imported_objects += 1;
    Some(board.zones.len() - 1)
}

/// Attach each Polygon's pour fragments (Regions with a `POLYGON` index) to the zone imported
/// from it as its fill, in fragment order, and record the fill's fingerprint so the writer
/// knows it is still Altium's own pour.
fn import_pour_fills(
    doc: &AltiumBoardDoc,
    polygon_zones: &[Option<usize>],
    layer_map: &LayerMap,
    board: &mut Board,
) {
    use ticad_geom::poly::{fracture, union, Polys, Rule};
    use ticad_geom::P;
    let is_pour = |r: &AltiumRegion| r.common.polygon_index.is_some_and(|pi| pi >= 0);
    // A binary file keeps the pour fragments in Regions6; fall back to the shape-based copy.
    let regions = if doc.regions.iter().any(is_pour) {
        &doc.regions
    } else {
        &doc.shape_based_regions
    };
    let mut fills: BTreeMap<usize, Vec<(LayerId, Vec<Point>)>> = BTreeMap::new();
    for region in regions.iter().filter(|r| is_pour(r) && r.outline.len() >= 3) {
        let Some(pi) = region.common.polygon_index.and_then(|pi| usize::try_from(pi).ok()) else {
            continue;
        };
        let Some(zi) = polygon_zones.get(pi).copied().flatten() else {
            continue;
        };
        let Some(layer) = resolve_layer(layer_map, &region.common.layer) else {
            continue;
        };
        if !board.zones[zi].layers.contains(layer) {
            continue;
        }
        let ring = |vs: &[RegionVertex]| -> Vec<P> {
            vs.iter()
                .map(|v| {
                    let p = to_board_pt(v.x_nm, v.y_nm);
                    P::new(p.x as f64, p.y as f64)
                })
                .collect()
        };
        let mut rings = vec![ring(&region.outline)];
        rings.extend(region.holes.iter().filter(|h| h.len() >= 3).map(|h| ring(h)));
        let area = union(Polys::from(rings), Polys::new(), Rule::EvenOdd);
        let out = fills.entry(zi).or_default();
        for r in fracture(&area) {
            out.push((layer, r.into_iter().map(|q| Point::new(q.x.round() as Nm, q.y.round() as Nm)).collect()));
        }
    }
    for (zi, f) in fills {
        let zone = &mut board.zones[zi];
        zone.fills = Arc::new(f);
        zone.filled = true;
        let key = format!("{}{}", super::ALTIUM_POUR_FILL_PREFIX, zone.uuid);
        let print = super::pour_fill_fingerprint(&zone.fills);
        board.vars.user.insert(key, print);
    }
}

/// Largest angle step when an arc edge of a region outline is turned into straight segments.
const REGION_ARC_STEP_DEG: f64 = 10.0;

/// A region outline whose edges are all arcs of one circle, as `(centre, radius)`.
fn region_circle(region: &AltiumRegion) -> Option<(Point, Nm)> {
    let first = region.arcs.first().copied().flatten()?;
    if region.arcs.len() != region.outline.len() || first.radius_nm <= 0 {
        return None;
    }
    let mut span = 0.0;
    for arc in &region.arcs {
        let arc = (*arc)?;
        if (arc.cx_nm, arc.cy_nm, arc.radius_nm) != (first.cx_nm, first.cy_nm, first.radius_nm) {
            return None;
        }
        span += (arc.end_deg - arc.start_deg).rem_euclid(360.0);
    }
    ((span - 360.0).abs() < 0.01).then(|| (to_board_pt(first.cx_nm, first.cy_nm), first.radius_nm))
}

/// Region outline in board coordinates, with arc edges turned into short straight segments.
fn region_points(region: &AltiumRegion) -> Vec<Point> {
    let n = region.outline.len();
    let mut pts = Vec::with_capacity(n);
    for (i, v) in region.outline.iter().enumerate() {
        pts.push(to_board_pt(v.x_nm, v.y_nm));
        let Some(arc) = region.arcs.get(i).copied().flatten() else {
            continue;
        };
        let next = region.outline[(i + 1) % n];
        let angle_of = |x: i64, y: i64| {
            ((y - arc.cy_nm) as f64).atan2((x - arc.cx_nm) as f64).to_degrees()
        };
        let a0 = angle_of(v.x_nm, v.y_nm);
        let a1 = angle_of(next.x_nm, next.y_nm);
        // The arc runs counter-clockwise from SA to EA; this edge may run either way.
        let span = (arc.end_deg - arc.start_deg).rem_euclid(360.0);
        let span = if span < 1e-9 { 360.0 } else { span };
        let ccw = (a1 - a0).rem_euclid(360.0);
        let sweep = if (ccw - span).abs() <= (360.0 - ccw - span).abs() {
            ccw
        } else {
            ccw - 360.0
        };
        let steps = (sweep.abs() / REGION_ARC_STEP_DEG).ceil() as usize;
        for k in 1..steps {
            let a = (a0 + sweep * k as f64 / steps as f64).to_radians();
            let r = arc.radius_nm as f64;
            pts.push(to_board_pt(
                arc.cx_nm + (r * a.cos()).round() as i64,
                arc.cy_nm + (r * a.sin()).round() as i64,
            ));
        }
    }
    pts
}

/// Mark a filled graphic that came from an Altium Region, so the writer saves a Region again.
fn mark_region_graphic(board: &mut Board, uuid: &str) {
    board
        .vars
        .user
        .insert(format!("{ALTIUM_REGION_GRAPHIC_PREFIX}{uuid}"), "1".to_owned());
}

#[allow(clippy::too_many_arguments)]
fn import_region(
    region: &AltiumRegion,
    net: NetId,
    layer_map: &LayerMap,
    board: &mut Board,
    footprints: &mut [Footprint],
    report: &mut ImportReport,
    uuids: &mut UuidGen,
    source: Option<&str>,
) {
    if region.outline.len() < 3 {
        return;
    }
    if region.common.polygon_index.is_some_and(|pi| pi >= 0) {
        // Polygon-owned pour region: the owning Polygon is imported as an unfilled Zone to refill.
        report.imported_objects += 1;
        return;
    }
    if get_prop(&region.properties, "HOLECOUNT")
        .and_then(|s| s.trim().parse::<usize>().ok())
        .is_some_and(|n| n > 0)
    {
        report.approx_object(
            "region",
            loc(source, "region"),
            "region interior holes (HOLECOUNT>0) ignored",
        );
    }
    let pts = region_points(region);

    if region.is_board_cutout {
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            if a != b {
                board.graphics.push(Graphic {
                    geom: GraphicGeom::Simple(Shape::Segment { a, b }),
                    layer: LayerId::EDGE_CUTS,
                    width: 100_000,
                    filled: false,
                    net: NetId(0),
                    uuid: uuids.next(),
                });
            }
        }
        report.imported_objects += 1;
        return;
    }

    // A polygon cut-out (KIND=1) keeps polygon pours out and is not copper itself.
    if region.kind == 1 && !region.is_keepout && !region.common.layer.eq_ignore_ascii_case("KEEPOUT") {
        import_polygon_cutout(region, pts, layer_map, board, footprints, report, uuids, source);
        return;
    }

    let is_multilayer = region.common.layer.eq_ignore_ascii_case("MULTILAYER");
    let layer = if is_multilayer {
        Some(LayerId::F_CU)
    } else {
        resolve_layer(layer_map, &region.common.layer)
    };
    let Some(layer) = layer else {
        report.drop_object(
            format!("region:{}", region.common.layer),
            loc(source, "region"),
            format!("unmapped layer '{}'", region.common.layer),
        );
        return;
    };

    let filled_geom = |pts: Vec<Point>| match region_circle(region) {
        Some((center, radius)) => GraphicGeom::Simple(Shape::Circle { center, radius }),
        None => GraphicGeom::Poly(pts),
    };
    if layer.is_copper() && !region.is_keepout && is_altium_plane(&region.common.layer) {
        let uuid = uuids.next();
        mark_plane_prim(board, &uuid, ALTIUM_PLANE_VOID_MARK);
        let fp = region.common.component_index.and_then(|ci| usize::try_from(ci).ok());
        push_owned_zone(plane_void_zone(layer, vec![pts], uuid), fp, board, footprints);
        report.imported_objects += 1;
        return;
    }
    if let Some(ci) = region.common.component_index
        && ci >= 0
        && (ci as usize) < footprints.len()
    {
        let uuid = uuids.next();
        mark_region_graphic(board, &uuid);
        footprints[ci as usize].graphics.push(Graphic {
            geom: filled_geom(pts),
            layer,
            width: 0,
            filled: true,
            net,
            uuid,
        });
        report.imported_objects += 1;
        return;
    }

    if region.is_keepout || region.common.layer.eq_ignore_ascii_case("KEEPOUT") {
        let ls = if is_multilayer || region.common.layer.eq_ignore_ascii_case("KEEPOUT") {
            all_copper_layers(board)
        } else {
            let mut s = LayerSet::EMPTY;
            s.insert(layer);
            s
        };
        board.zones.push(Zone {
            net: NetId(0),
            layers: ls,
            name: region.name.clone(),
            priority: 0,
            outline: vec![pts],
            fills: Arc::new(Vec::new()),
            clearance: 0,
            min_thickness: 0,
            thermal_gap: 0,
            thermal_bridge_width: 0,
            keepout: Some(Keepout {
                tracks: true,
                vias: true,
                pads: true,
                copperpour: true,
                footprints: false,
                keep_in: None,
                height: None,
                stencil: None,
            }),
            pad_connection: ZoneConnection::None,
            island_removal: 0,
            min_island_area: 0.0,
            filled: false,
            teardrop: false,
            smoothing: None,
            uuid: uuids.next(),
        });
    } else if layer.is_copper() {
        let mut ls = LayerSet::EMPTY;
        ls.insert(layer);
        let uuid = uuids.next();
        // A copper Region is static copper, not a pour: mark the zone so the Altium writer
        // saves it back as a Region rather than as a Polygon that Altium would repour.
        board
            .vars
            .user
            .insert(format!("{ALTIUM_REGION_ZONE_PREFIX}{uuid}"), "1".to_owned());
        board.zones.push(Zone {
            net,
            layers: ls,
            name: region.name.clone(),
            priority: STATIC_COPPER_PRIORITY,
            outline: vec![pts.clone()],
            fills: Arc::new(vec![(layer, pts)]),
            clearance: board.rules.clearance,
            min_thickness: 100_000,
            thermal_gap: 250_000,
            thermal_bridge_width: 250_000,
            keepout: None,
            pad_connection: ZoneConnection::Thermal,
            island_removal: 0,
            min_island_area: 0.0,
            filled: true,
            teardrop: false,
            smoothing: None,
            uuid,
        });
    } else {
        let uuid = uuids.next();
        mark_region_graphic(board, &uuid);
        board.graphics.push(Graphic {
            geom: filled_geom(pts),
            layer,
            width: 0,
            filled: true,
            net,
            uuid,
        });
    }
    report.imported_objects += 1;
}

/// Import an Altium polygon cut-out region as a rule area that keeps copper pours out, on its
/// copper layer or (on the multi-layer) all copper layers; a component's goes to its footprint.
/// Altium also allows them on non-copper layers, where ticad has no pours; those are dropped.
#[allow(clippy::too_many_arguments)]
fn import_polygon_cutout(
    region: &AltiumRegion,
    pts: Vec<Point>,
    layer_map: &LayerMap,
    board: &mut Board,
    footprints: &mut [Footprint],
    report: &mut ImportReport,
    uuids: &mut UuidGen,
    source: Option<&str>,
) {
    let layers = if region.common.layer.eq_ignore_ascii_case("MULTILAYER") {
        all_copper_layers(board)
    } else {
        match resolve_layer(layer_map, &region.common.layer).filter(|l| l.is_copper()) {
            Some(l) => LayerSet::single(l),
            None => {
                report.drop_object(
                    format!("region:{}", region.common.layer),
                    loc(source, "region"),
                    format!("polygon cut-out on non-copper layer '{}' has no ticad equivalent", region.common.layer),
                );
                return;
            }
        }
    };
    let mut zone = Zone {
        net: NetId(0),
        layers,
        name: region.name.trim().to_owned(),
        priority: 0,
        outline: vec![pts],
        fills: Arc::new(Vec::new()),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: Some(Keepout {
            tracks: false,
            vias: false,
            pads: false,
            copperpour: true,
            footprints: false,
            keep_in: None,
            height: None,
            stencil: None,
        }),
        pad_connection: ZoneConnection::None,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: uuids.next(),
    };
    match region.common.component_index.filter(|&ci| ci >= 0).and_then(|ci| footprints.get_mut(ci as usize)) {
        Some(fp) => {
            // Footprint zones are in the footprint's own frame.
            let (pos, angle) = (fp.pos, fp.angle);
            for ring in &mut zone.outline {
                for p in ring.iter_mut() {
                    *p = Point::new(p.x - pos.x, p.y - pos.y).rotated(-angle);
                }
            }
            fp.zones.push(zone);
        }
        None => {
            board.zones.push(zone);
        }
    }
    report.imported_objects += 1;
}

fn import_text(
    txt: &AltiumText,
    layer_map: &LayerMap,
    board: &mut Board,
    footprints: &mut [Footprint],
    report: &mut ImportReport,
    uuids: &mut UuidGen,
    source: Option<&str>,
) {
    let Some(layer) = resolve_layer(layer_map, &txt.common.layer) else {
        report.drop_object(
            format!("text:{}", txt.common.layer),
            loc(source, "text"),
            format!("unmapped layer '{}'", txt.common.layer),
        );
        return;
    };
    let pos = to_board_pt(txt.x_nm, txt.y_nm);
    let height = txt.height_nm.max(100_000);
    let thickness = txt.stroke_width_nm.max(50_000);
    if is_altium_plane(&txt.common.layer) {
        report.approx_object(
            format!("text:{}", txt.text),
            loc(source, "text"),
            format!(
                "text on internal plane {} is copper text in ticad; Altium cuts it out of the plane",
                layer.name()
            ),
        );
    }

    if let Some(ci) = txt.common.component_index
        && ci >= 0
        && (ci as usize) < footprints.len()
    {
        let fp = &mut footprints[ci as usize];
        fp.graphics.push(Graphic {
            geom: GraphicGeom::Text {
                item: TextItem {
                    uuid: uuids.next(),
                    text: txt.text.clone(),
                    at: pos,
                    angle: txt.rotation_deg,
                    layer,
                    size: (height, height),
                    thickness,
                    h: HAlign::Left,
                    v: VAlign::Bottom,
                    style: TextStyle {
                        bold: false,
                        italic: false,
                        mirrored: txt.is_mirrored,
                        knockout: false,
                        keep_upright: true,
                    },
                    frame: None,
                    font: None,
                    outline: None,
                },
                face: None,
            },
            layer,
            width: thickness,
            filled: false,
            net: NetId(0),
            uuid: uuids.next(),
        });
    } else {
        board.texts.push(TextItem {
            uuid: uuids.next(),
            text: txt.text.clone(),
            at: pos,
            angle: txt.rotation_deg,
            layer,
            size: (height, height),
            thickness,
            h: HAlign::Left,
            v: VAlign::Bottom,
            style: TextStyle {
                bold: false,
                italic: false,
                mirrored: txt.is_mirrored,
                knockout: false,
                keep_upright: true,
            },
            frame: None,
            font: None,
            outline: None,
        });
    }
    report.imported_objects += 1;
}

#[allow(clippy::too_many_arguments)]
fn import_dimension(
    dim: &AltiumPropertyRecord,
    idx: usize,
    arcs: &[AltiumArc],
    layer_map: &LayerMap,
    board: &mut Board,
    report: &mut ImportReport,
    uuids: &mut UuidGen,
    source: Option<&str>,
) {
    // An ASCII dimension (an `Embedded` record) has LAYER=MULTILAYER first; DIMENSIONLAYER
    // is the layer it is drawn on.
    let layer_str = dim
        .get("DIMENSIONLAYER")
        .or_else(|| dim.get("LAYER"))
        .unwrap_or("MECHANICAL1");
    let Some(layer) = resolve_layer(layer_map, layer_str) else {
        report.drop_object(
            format!("dimension:{idx}"),
            loc(source, &format!("dimension/{idx}")),
            format!("unmapped layer '{layer_str}'"),
        );
        return;
    };
    let coord = |k: &str| dim.get(k).and_then(|s| parse_ascii_coord_to_nm(s).ok());
    // A linear dimension (DIMENSIONKIND=1) measures between its two reference points along
    // ANGLE; (X1, Y1) is the first reference point moved onto the dimension line.
    if dim.get("DIMENSIONKIND").map(str::trim) == Some("1")
        && let (Some(r0x), Some(r0y), Some(r1x), Some(r1y), Some(lx), Some(ly)) = (
            coord("REFERENCE0POINTX"),
            coord("REFERENCE0POINTY"),
            coord("REFERENCE1POINTX"),
            coord("REFERENCE1POINTY"),
            coord("X1"),
            coord("Y1"),
        )
    {
        let (p, q, line) = (to_board_pt(r0x, r0y), to_board_pt(r1x, r1y), to_board_pt(lx, ly));
        let angle = dim
            .get("ANGLE")
            .and_then(|s| s.trim().parse::<f64>().ok())
            .unwrap_or(0.0)
            .rem_euclid(180.0);
        let (dx, dy) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
        let len = dx.hypot(dy);
        // Measured along the line through the points (in any direction), or along an axis.
        let along_points = len > 0.0 && {
            let dir = (-dy).atan2(dx).to_degrees().rem_euclid(180.0);
            (dir - angle).abs() < 1e-3 || (dir - angle).abs() > 180.0 - 1e-3
        };
        let (kind, height) = if along_points {
            let h = ((line.x - p.x) as f64 * -dy + (line.y - p.y) as f64 * dx) / len;
            (DimKind::Aligned, h.round() as Nm)
        } else if angle.abs() < 1e-3 || (angle - 180.0).abs() < 1e-3 {
            (DimKind::Horizontal, line.y - p.y)
        } else if (angle - 90.0).abs() < 1e-3 {
            (DimKind::Vertical, line.x - p.x)
        } else {
            report.approx_object(
                format!("dimension:{idx}"),
                loc(source, &format!("dimension/{idx}")),
                format!("linear dimension at {angle} degrees imported as aligned"),
            );
            let h = if len > 0.0 {
                ((line.x - p.x) as f64 * -dy + (line.y - p.y) as f64 * dx) / len
            } else {
                0.0
            };
            (DimKind::Aligned, h.round() as Nm)
        };
        board.dimensions.push(Dimension {
            uuid: uuids.next(),
            kind,
            layer,
            height,
            last: [p, q],
            ..Default::default()
        });
        report.imported_objects += 1;
        return;
    }

    // A radial dimension (DIMENSIONKIND=3) gives the radius of the Arc record its first
    // reference names; the second reference point is the end of its leader. It comes in as a
    // ticad radius from the arc centre to the rim point towards the leader, with the leader's
    // length beyond the rim as `height` (ticad does not draw it; the export writes it back).
    if dim.get("DIMENSIONKIND").map(str::trim) == Some("3")
        && dim.get("REFERENCE0OBJECTSTRING").map(str::trim) == Some("Arc")
        && let Some(arc) = dim
            .get("REFERENCE0PRIM")
            .and_then(|s| s.trim().parse::<usize>().ok())
            .and_then(|i| arcs.get(i))
        // The reference point is the arc's centre; a stale index names some other arc.
        && match (coord("REFERENCE0POINTX"), coord("REFERENCE0POINTY")) {
            (Some(x), Some(y)) => ((x - arc.center_x_nm) as f64).hypot((y - arc.center_y_nm) as f64) <= 1_000.0,
            _ => true,
        }
    {
        let centre = to_board_pt(arc.center_x_nm, arc.center_y_nm);
        let leader = match (coord("REFERENCE1POINTX"), coord("REFERENCE1POINTY")) {
            (Some(x), Some(y)) => to_board_pt(x, y),
            _ => centre,
        };
        let (dx, dy) = ((leader.x - centre.x) as f64, (leader.y - centre.y) as f64);
        let dist = dx.hypot(dy);
        let (ux, uy) = if dist > 0.0 { (dx / dist, dy / dist) } else { (1.0, 0.0) };
        let r = arc.radius_nm as f64;
        let rim = Point::new(centre.x + (ux * r).round() as Nm, centre.y + (uy * r).round() as Nm);
        board.dimensions.push(Dimension {
            uuid: uuids.next(),
            kind: DimKind::Radius,
            layer,
            height: (dist - r).round() as Nm,
            last: [centre, rim],
            ..Default::default()
        });
        report.imported_objects += 1;
        return;
    }

    let x1 = dim
        .get("X1")
        .or_else(|| dim.get("LX1"))
        .and_then(|s| parse_ascii_coord_to_nm(s).ok());
    let y1 = dim
        .get("Y1")
        .or_else(|| dim.get("LY1"))
        .and_then(|s| parse_ascii_coord_to_nm(s).ok());
    let x2 = dim
        .get("X2")
        .or_else(|| dim.get("LX2"))
        .and_then(|s| parse_ascii_coord_to_nm(s).ok());
    let y2 = dim
        .get("Y2")
        .or_else(|| dim.get("LY2"))
        .and_then(|s| parse_ascii_coord_to_nm(s).ok());

    if let (Some(x1), Some(y1), Some(x2), Some(y2)) = (x1, y1, x2, y2) {
        let p1 = to_board_pt(x1, y1);
        let p2 = to_board_pt(x2, y2);
        let d = Dimension {
            uuid: uuids.next(),
            kind: DimKind::Aligned,
            layer,
            height: 1_000_000,
            last: [p1, p2],
            ..Default::default()
        };
        board.dimensions.push(d);
        report.imported_objects += 1;
    } else {
        report.approx_object(
            format!("dimension:{idx}"),
            loc(source, &format!("dimension/{idx}")),
            "dimension kind without linear endpoints",
        );
    }
}

fn format_verbatim_record(props: &PropertyList) -> String {
    let mut out = String::new();
    for (k, v) in props {
        out.push('|');
        out.push_str(k);
        out.push('=');
        out.push_str(v);
    }
    out
}

/// Translate an Altium rule scope (query) for `target` (`'A'` or `'B'`): single queries such
/// as `InNet('GND')` and combinations of them with `and`, `or`, `not` and parentheses. `None`
/// is the whole board (`All`); the error holds the scope that has no ticad equivalent.
fn translate_altium_scope(scope: &str, target: char) -> Result<Option<Expr>, String> {
    let s = scope.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("All") {
        return Ok(None);
    }
    let mut p = AltiumQueryParser { s, i: 0, target, depth: 0 };
    match p.or() {
        Some(e) if p.at_end() => Ok(Some(e)),
        _ => Err(s.to_owned()),
    }
}

/// Recursive-descent parser for Altium's query language, as far as ticad can express it.
struct AltiumQueryParser<'a> {
    s: &'a str,
    i: usize,
    target: char,
    /// Nesting of brackets and `not`s, capped at [`MAX_QUERY_DEPTH`].
    depth: usize,
}

/// Deeper Altium queries are left untranslated rather than risk the stack.
const MAX_QUERY_DEPTH: usize = 64;

impl AltiumQueryParser<'_> {
    fn rest(&self) -> &str {
        &self.s[self.i..]
    }

    fn skip_ws(&mut self) {
        let rest = self.rest();
        self.i += rest.len() - rest.trim_start().len();
    }

    fn at_end(&mut self) -> bool {
        self.skip_ws();
        self.i == self.s.len()
    }

    /// Consume the keyword `kw` (any case) when it stands alone as a word.
    fn keyword(&mut self, kw: &str) -> bool {
        self.skip_ws();
        let rest = self.rest();
        let matches = rest.get(..kw.len()).is_some_and(|w| w.eq_ignore_ascii_case(kw))
            && !rest[kw.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
        if matches {
            self.i += kw.len();
        }
        matches
    }

    fn or(&mut self) -> Option<Expr> {
        let mut l = self.and()?;
        while self.keyword("or") {
            l = or_expr(l, self.and()?);
        }
        Some(l)
    }

    fn and(&mut self) -> Option<Expr> {
        let mut l = self.not()?;
        while self.keyword("and") {
            l = and_expr(l, self.not()?);
        }
        Some(l)
    }

    fn not(&mut self) -> Option<Expr> {
        if self.keyword("not") {
            self.depth += 1;
            if self.depth > MAX_QUERY_DEPTH {
                return None;
            }
            let e = Expr::Not(Box::new(self.not()?));
            self.depth -= 1;
            return Some(e);
        }
        self.primary()
    }

    fn primary(&mut self) -> Option<Expr> {
        self.skip_ws();
        if self.rest().starts_with('(') {
            self.i += 1;
            self.depth += 1;
            if self.depth > MAX_QUERY_DEPTH {
                return None;
            }
            let e = self.or()?;
            self.skip_ws();
            self.rest().starts_with(')').then_some(())?;
            self.i += 1;
            self.depth -= 1;
            return Some(e);
        }
        // A query: a name, and its argument list when it has one (quotes may hold brackets).
        let src = self.s;
        let rest = &src[self.i..];
        let mut end = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        if end == 0 {
            return None;
        }
        if rest[end..].starts_with('(') {
            let mut quote = None;
            let mut close = None;
            for (k, c) in rest[end + 1..].char_indices() {
                match (quote, c) {
                    (Some(q), c) if c == q => quote = None,
                    (Some(_), _) => {}
                    (None, '\'' | '"') => quote = Some(c),
                    (None, ')') => {
                        close = Some(end + 1 + k);
                        break;
                    }
                    _ => {}
                }
            }
            end = close? + 1;
        }
        let atom = &rest[..end];
        self.i += end;
        match translate_altium_atom(atom, self.target) {
            Ok(Some(e)) => Some(e),
            Ok(None) => Some(Expr::Bool(true)),
            Err(_) => None,
        }
    }
}

/// Whether the query uses `InPoly`, `InPolygon` or `IsPolygon` outside quotes.
fn query_mentions_polygon(query: &str) -> bool {
    let mut quote = None;
    let mut word = String::new();
    for c in query.chars().chain(std::iter::once(' ')) {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, c) if c.is_alphanumeric() || c == '_' => word.push(c),
            _ => {
                if ["InPoly", "InPolygon", "IsPolygon"].iter().any(|q| word.eq_ignore_ascii_case(q)) {
                    return true;
                }
                word.clear();
            }
        }
    }
    false
}

/// Translate one Altium query such as `InNet('GND')` or `IsVia`.
fn translate_altium_atom(s: &str, target: char) -> Result<Option<Expr>, String> {
    if s.eq_ignore_ascii_case("All") {
        return Ok(None);
    }
    if let Some(inner) = strip_call(s, "InNet") {
        return prop_eq(s, target, "NetName", inner, "");
    }
    if let Some(inner) = strip_call(s, "InNetClass") {
        return prop_eq(s, target, "NetClass", inner, "");
    }
    if let Some(inner) = strip_call(s, "InComponentClass") {
        return prop_eq(s, target, "ComponentClass", inner, "");
    }
    if s.eq_ignore_ascii_case("IsVia") {
        return Expr::parse(&format!("{target}.Type == 'Via'")).map(Some);
    }
    if s.eq_ignore_ascii_case("IsPad") {
        return Expr::parse(&format!("{target}.Type == 'Pad'")).map(Some);
    }
    if s.eq_ignore_ascii_case("IsTrack") {
        return Expr::parse(&format!("{target}.Type == 'Track'")).map(Some);
    }
    if let Some(inner) = strip_call(s, "InComponent") {
        return prop_eq(s, target, "Reference", inner, "");
    }
    // The importer gives each footprint the library id `altium:<PATTERN>`.
    if let Some(inner) = strip_call(s, "HasFootprint") {
        return prop_eq(s, target, "Footprint", inner, "altium:");
    }
    if ["InPoly", "InPolygon", "IsPolygon"].iter().any(|q| s.eq_ignore_ascii_case(q)) {
        return Expr::parse(&format!("{target}.Type == 'Zone'")).map(Some);
    }
    Err(s.to_owned())
}

/// `target.prop == 'value'` for the query `query`. A value with quotes, or with the `*` and `?`
/// that ticad's `==` takes as wildcards, is not translated.
fn prop_eq(query: &str, target: char, prop: &str, value: &str, value_prefix: &str) -> Result<Option<Expr>, String> {
    if value.is_empty() || value.contains(['\'', '"', '*', '?']) {
        return Err(query.to_owned());
    }
    Ok(Some(Expr::Bin(
        Box::new(Expr::Prop(target, prop.to_owned())),
        "==".to_owned(),
        Box::new(Expr::Str(format!("{value_prefix}{value}"))),
    )))
}

fn strip_call<'a>(s: &'a str, fn_name: &str) -> Option<&'a str> {
    let prefix = format!("{fn_name}(");
    if s.len() > prefix.len() + 1
        && s.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(&prefix))
        && s.ends_with(')')
    {
        let inner = s[prefix.len()..s.len() - 1].trim();
        let unquoted = inner.trim_matches('\'').trim_matches('"');
        Some(unquoted)
    } else {
        None
    }
}

fn and_expr(a: Expr, b: Expr) -> Expr {
    Expr::Bin(Box::new(a), "&&".to_owned(), Box::new(b))
}

fn or_expr(a: Expr, b: Expr) -> Expr {
    Expr::Bin(Box::new(a), "||".to_owned(), Box::new(b))
}

pub(crate) fn combine_unary_scopes(s1: &str, s2: &str) -> Result<Option<Expr>, String> {
    let e1 = translate_altium_scope(s1, 'A')?;
    let e2 = translate_altium_scope(s2, 'A')?;
    match (e1, e2) {
        (None, None) => Ok(None),
        (Some(a), None) => Ok(Some(a)),
        (None, Some(b)) => Ok(Some(b)),
        (Some(a), Some(b)) => Ok(Some(and_expr(a, b))),
    }
}

pub(crate) fn combine_binary_scopes(s1: &str, s2: &str) -> Result<Option<Expr>, String> {
    let a1 = translate_altium_scope(s1, 'A')?;
    let a2 = translate_altium_scope(s2, 'A')?;
    let b1 = translate_altium_scope(s1, 'B')?;
    let b2 = translate_altium_scope(s2, 'B')?;
    match (a1, b1, a2, b2) {
        (None, None, None, None) => Ok(None),
        (Some(a1), Some(b1), None, None) => Ok(Some(or_expr(a1, b1))),
        (None, None, Some(a2), Some(b2)) => Ok(Some(or_expr(a2, b2))),
        (Some(a1), Some(b1), Some(a2), Some(b2)) => {
            Ok(Some(or_expr(and_expr(a1, b2), and_expr(a2, b1))))
        }
        _ => unreachable!(),
    }
}

#[allow(clippy::too_many_arguments)]
fn record_untranslated_rule(
    vars: &mut ticad_model::annot::vars::BoardVars,
    report: &mut ImportReport,
    untranslated_idx: &mut usize,
    source: Option<&str>,
    rule: &AltiumPropertyRecord,
    name: &str,
    kind: &str,
    reason: String,
) {
    let verbatim = format_verbatim_record(&rule.properties);
    vars.user.remove(&format!("{ALTIUM_RULE_SCOPE_PREFIX}{name}"));
    vars.user.insert(
        format!("altium:untranslated_rule.{untranslated_idx}"),
        verbatim.clone(),
    );
    *untranslated_idx += 1;
    report.drop_rule(
        format!("{kind}:{name}"),
        loc(source, &format!("rule/{name}")),
        format!("{reason}; source: {verbatim}"),
    );
}

/// Altium's `InPolygon` (and `InPoly`, `IsPolygon`) means a poured Polygon, which ticad's
/// `Type == 'Zone'` also takes for the static copper Regions and Fills that came in as zones. On
/// a board with such zones a rule scoped that way would reach static copper in ticad but not in
/// Altium, so it is kept verbatim (and reported) instead of translated.
fn untranslate_in_polygon_rules(
    doc: &AltiumBoardDoc,
    board: &mut Board,
    report: &mut ImportReport,
    source: Option<&str>,
) {
    if !board.vars.user.keys().any(|k| k.starts_with(ALTIUM_REGION_ZONE_PREFIX)) || board.custom_rules.trim().is_empty() {
        return;
    }
    let mut set = RuleSet::parse(&board.custom_rules);
    let mut untranslated_idx = board
        .vars
        .user
        .keys()
        .filter(|k| k.starts_with("altium:untranslated_rule."))
        .count();
    let mut changed = false;
    for rule in &doc.rules {
        if !["SCOPE1EXPRESSION", "SCOPE2EXPRESSION"]
            .iter()
            .any(|k| rule.get(k).is_some_and(query_mentions_polygon))
        {
            continue;
        }
        let kind = rule.get("RULEKIND").unwrap_or("").trim();
        let name = rule.get("NAME").filter(|s| !s.is_empty()).unwrap_or(kind);
        // A RoutingVias or PlaneConnect rule came in as parts with these suffixes.
        let part_of = |r: &Rule| {
            r.name == name
                || r.name
                    .strip_prefix(name)
                    .is_some_and(|rest| ["_diameter", "_hole", "_gap", "_width"].contains(&rest))
        };
        let before = set.0.len();
        set.0.retain(|r| !part_of(r));
        if set.0.len() == before {
            continue;
        }
        changed = true;
        report.imported_rules = report.imported_rules.saturating_sub(1);
        record_untranslated_rule(
            &mut board.vars,
            report,
            &mut untranslated_idx,
            source,
            rule,
            name,
            kind,
            "InPolygon scope: ticad cannot tell poured polygons from the board's static copper zones".to_owned(),
        );
    }
    if changed {
        board.custom_rules = if set.0.is_empty() { String::new() } else { ticad_rules::file::write_rules(&set) };
    }
}

/// Remember the name of a board-wide Altium rule that was folded into a board setting, so
/// the Altium writer saves that setting under the same name.
fn record_board_rule_name(vars: &mut ticad_model::annot::vars::BoardVars, kind: &str, name: &str) {
    vars.user
        .insert(format!("{ALTIUM_BOARD_RULE_PREFIX}{kind}"), name.to_owned());
}

fn import_rules(
    doc: &AltiumBoardDoc,
    board: &mut Board,
    report: &mut ImportReport,
    source: Option<&str>,
) {
    let mut custom_rules: Vec<Rule> = Vec::new();
    let mut untranslated_idx = 0usize;
    let board_rules = Arc::make_mut(&mut board.rules);

    let mut ordered_rules: Vec<(usize, usize, &AltiumPropertyRecord)> = doc
        .rules
        .iter()
        .enumerate()
        .map(|(idx, rule)| {
            let prio = rule
                .get("PRIORITY")
                .and_then(|s| s.trim().parse::<usize>().ok())
                .unwrap_or(usize::MAX);
            (prio, idx, rule)
        })
        .collect();
    // Altium PRIORITY=1 is highest priority; ticad custom_rules & board defaults are later-wins.
    // Sort descending by Altium priority so PRIORITY=1 is processed last and wins.
    ordered_rules.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));

    for (priority, _idx, rule) in ordered_rules {
        let kind = rule.get("RULEKIND").unwrap_or("").trim();
        let name = rule
            .get("NAME")
            .filter(|s| !s.is_empty())
            .unwrap_or(kind)
            .to_owned();
        let enabled = rule
            .get("ENABLED")
            .is_none_or(|v| !v.eq_ignore_ascii_case("FALSE"));
        if !enabled {
            record_untranslated_rule(
                &mut board.vars,
                report,
                &mut untranslated_idx,
                source,
                rule,
                &name,
                kind,
                "disabled rule (ENABLED=FALSE)".to_owned(),
            );
            continue;
        }
        let s1 = rule.get("SCOPE1EXPRESSION").unwrap_or("All");
        let s2 = rule.get("SCOPE2EXPRESSION").unwrap_or("All");

        let condition = if kind == "Clearance" {
            combine_binary_scopes(s1, s2)
        } else {
            combine_unary_scopes(s1, s2)
        };
        let condition = match condition {
            Ok(Some(c)) => {
                // Keep the scope as written, so the Altium writer can save it unchanged.
                board
                    .vars
                    .user
                    .insert(format!("{ALTIUM_RULE_SCOPE_PREFIX}{name}"), format!("{s1}\u{1f}{s2}"));
                Some(c)
            }
            Ok(None) => None,
            Err(bad_scope) => {
                record_untranslated_rule(
                    &mut board.vars,
                    report,
                    &mut untranslated_idx,
                    source,
                    rule,
                    &name,
                    kind,
                    format!("untranslatable rule scope '{bad_scope}'"),
                );
                continue;
            }
        };

        let parse_opt_nm = |key: &str| -> Option<Nm> {
            rule.get(key)
                .and_then(|s| parse_ascii_coord_to_nm(s).ok())
        };

        let is_board_wide = condition.is_none();

        match kind {
            "Clearance" => {
                let gap = parse_opt_nm("GAP").or_else(|| parse_opt_nm("GENERICCLEARANCE"));
                if let Some(gap) = gap {
                    if is_board_wide {
                        board_rules.clearance = gap;
                    }
                    // Altium's per-object clearances (track to track, anything to a hole, ...)
                    // have no ticad equivalent; keep them for the writer.
                    if let Some(objs) = rule.get("OBJECTCLEARANCES").filter(|v| !v.trim().is_empty()) {
                        let mut value = gap.to_string();
                        for key in ["GENERICCLEARANCE", "IGNOREPADTOPADCLEARANCEINFOOTPRINT"] {
                            if let Some(v) = rule.get(key) {
                                value.push_str(&format!("|{key}={v}"));
                            }
                        }
                        value.push_str(&format!("|OBJECTCLEARANCES={objs}"));
                        board.vars.user.insert(format!("{ALTIUM_CLEARANCE_KEYS_PREFIX}{name}"), value);
                        report.approx_rule(
                            format!("{kind}:{name}"),
                            loc(source, &format!("rule/{name}")),
                            "per-object clearances (OBJECTCLEARANCES) are kept for Altium export only; \
                             ticad checks the rule's gap",
                        );
                    }
                    custom_rules.push(Rule {
                        name,
                        kind: RuleKind::Clearance,
                        condition,
                        values: LayerValues(vec![(
                            LayerSel::Any,
                            MinOptMax {
                                min: Some(gap),
                                opt: None,
                                max: None,
                            },
                        )]),
                        choices: Vec::new(),
                        message: None,
                        severity: Severity::Error,
                        enabled: true,
                        priority,
                    });
                    report.imported_rules += 1;
                } else {
                    record_untranslated_rule(
                        &mut board.vars,
                        report,
                        &mut untranslated_idx,
                        source,
                        rule,
                        &name,
                        kind,
                        "missing GAP value".to_owned(),
                    );
                }
            }
            "Width" => {
                let min = parse_opt_nm("MINLIMIT");
                let opt = parse_opt_nm("PREFEREDWIDTH").or_else(|| parse_opt_nm("PREFERREDWIDTH"));
                let max = parse_opt_nm("MAXLIMIT");
                if min.is_some() || opt.is_some() || max.is_some() {
                    if is_board_wide {
                        if let Some(o) = opt.or(min) {
                            board_rules.track_width = o;
                        }
                        if let Some(m) = min {
                            board_rules.min_track_width = m;
                        }
                    }
                    custom_rules.push(Rule {
                        name,
                        kind: RuleKind::TrackWidth,
                        condition,
                        values: LayerValues(vec![(
                            LayerSel::Any,
                            MinOptMax { min, opt, max },
                        )]),
                        choices: Vec::new(),
                        message: None,
                        severity: Severity::Error,
                        enabled: true,
                        priority,
                    });
                    report.imported_rules += 1;
                } else {
                    record_untranslated_rule(
                        &mut board.vars,
                        report,
                        &mut untranslated_idx,
                        source,
                        rule,
                        &name,
                        kind,
                        "missing width limits".to_owned(),
                    );
                }
            }
            "RoutingVias" => {
                let drill_opt = parse_opt_nm("HOLEWIDTH");
                let drill_min = parse_opt_nm("MINHOLEWIDTH");
                let drill_max = parse_opt_nm("MAXHOLEWIDTH");
                let dia_opt = parse_opt_nm("WIDTH");
                let dia_min = parse_opt_nm("MINWIDTH");
                let dia_max = parse_opt_nm("MAXWIDTH");
                if is_board_wide {
                    if let Some(d) = drill_opt.or(drill_min) {
                        board_rules.via_drill = d;
                    }
                    if let Some(dm) = drill_min {
                        board_rules.min_through_hole = dm;
                    }
                    if let Some(w) = dia_opt.or(dia_min) {
                        board_rules.via_size = w;
                    }
                    if let Some(wm) = dia_min {
                        board_rules.min_via_diameter = wm;
                    }
                }
                if dia_min.is_some() || dia_opt.is_some() || dia_max.is_some() {
                    custom_rules.push(Rule {
                        name: format!("{name}_diameter"),
                        kind: RuleKind::ViaDiameter,
                        condition: condition.clone(),
                        values: LayerValues(vec![(
                            LayerSel::Any,
                            MinOptMax {
                                min: dia_min,
                                opt: dia_opt,
                                max: dia_max,
                            },
                        )]),
                        choices: Vec::new(),
                        message: None,
                        severity: Severity::Error,
                        enabled: true,
                        priority,
                    });
                }
                if drill_min.is_some() || drill_opt.is_some() || drill_max.is_some() {
                    custom_rules.push(Rule {
                        name: format!("{name}_hole"),
                        kind: RuleKind::HoleSize,
                        condition,
                        values: LayerValues(vec![(
                            LayerSel::Any,
                            MinOptMax {
                                min: drill_min,
                                opt: drill_opt,
                                max: drill_max,
                            },
                        )]),
                        choices: Vec::new(),
                        message: None,
                        severity: Severity::Error,
                        enabled: true,
                        priority,
                    });
                }
                report.imported_rules += 1;
            }
            "PlaneConnect" => {
                let style = rule.get("PLANECONNECTSTYLE").unwrap_or("Relief");
                let choice = if style.eq_ignore_ascii_case("Direct") {
                    "solid"
                } else if style.eq_ignore_ascii_case("NoConnect") {
                    "none"
                } else {
                    "thermal"
                };
                custom_rules.push(Rule {
                    name: name.clone(),
                    kind: RuleKind::ZoneConnection,
                    condition: condition.clone(),
                    values: LayerValues::default(),
                    choices: vec![choice.to_owned()],
                    message: None,
                    severity: Severity::Error,
                    enabled: true,
                    priority,
                });
                if let Some(gap) = parse_opt_nm("RELIEFAIRGAP") {
                    custom_rules.push(Rule {
                        name: format!("{name}_gap"),
                        kind: RuleKind::ThermalReliefGap,
                        condition: condition.clone(),
                        values: LayerValues(vec![(
                            LayerSel::Any,
                            MinOptMax {
                                min: Some(gap),
                                opt: Some(gap),
                                max: None,
                            },
                        )]),
                        choices: Vec::new(),
                        message: None,
                        severity: Severity::Error,
                        enabled: true,
                        priority,
                    });
                }
                if let Some(w) = parse_opt_nm("RELIEFCONDUCTORWIDTH") {
                    custom_rules.push(Rule {
                        name: format!("{name}_width"),
                        kind: RuleKind::ThermalSpokeWidth,
                        condition,
                        values: LayerValues(vec![(
                            LayerSel::Any,
                            MinOptMax {
                                min: Some(w),
                                opt: Some(w),
                                max: None,
                            },
                        )]),
                        choices: Vec::new(),
                        message: None,
                        severity: Severity::Error,
                        enabled: true,
                        priority,
                    });
                }
                if is_board_wide
                    && let Some(entries) = rule
                        .get("RELIEFENTRIES")
                        .and_then(|s| s.parse::<u32>().ok())
                {
                    board_rules.min_resolved_spokes = entries;
                }
                report.imported_rules += 1;
            }
            "SolderMaskExpansion" => {
                if let Some(exp) = parse_opt_nm("EXPANSION") {
                    if is_board_wide {
                        board_rules.pad_to_mask = exp;
                    }
                    custom_rules.push(Rule {
                        name,
                        kind: RuleKind::SolderMaskExpansion,
                        condition,
                        values: LayerValues(vec![(
                            LayerSel::Any,
                            MinOptMax {
                                min: None,
                                opt: Some(exp),
                                max: None,
                            },
                        )]),
                        choices: Vec::new(),
                        message: None,
                        severity: Severity::Error,
                        enabled: true,
                        priority,
                    });
                    report.imported_rules += 1;
                } else {
                    record_untranslated_rule(
                        &mut board.vars,
                        report,
                        &mut untranslated_idx,
                        source,
                        rule,
                        &name,
                        kind,
                        "missing EXPANSION value".to_owned(),
                    );
                }
            }
            "PasteMaskExpansion" => {
                if let Some(exp) = parse_opt_nm("EXPANSION") {
                    if is_board_wide {
                        board_rules.pad_to_paste = exp;
                    }
                    custom_rules.push(Rule {
                        name,
                        kind: RuleKind::SolderPasteAbsMargin,
                        condition,
                        values: LayerValues(vec![(
                            LayerSel::Any,
                            MinOptMax {
                                min: None,
                                opt: Some(exp),
                                max: None,
                            },
                        )]),
                        choices: Vec::new(),
                        message: None,
                        severity: Severity::Error,
                        enabled: true,
                        priority,
                    });
                    report.imported_rules += 1;
                } else {
                    record_untranslated_rule(
                        &mut board.vars,
                        report,
                        &mut untranslated_idx,
                        source,
                        rule,
                        &name,
                        kind,
                        "missing EXPANSION value".to_owned(),
                    );
                }
            }
            "HoleToHoleClearance" => {
                if !is_board_wide {
                    record_untranslated_rule(
                        &mut board.vars,
                        report,
                        &mut untranslated_idx,
                        source,
                        rule,
                        &name,
                        kind,
                        "scoped HoleToHoleClearance rule is not supported".to_owned(),
                    );
                } else if let Some(gap) = parse_opt_nm("GAP") {
                    board_rules.min_hole_to_hole = gap;
                    record_board_rule_name(&mut board.vars, kind, &name);
                    report.imported_rules += 1;
                } else {
                    record_untranslated_rule(
                        &mut board.vars,
                        report,
                        &mut untranslated_idx,
                        source,
                        rule,
                        &name,
                        kind,
                        "missing GAP value".to_owned(),
                    );
                }
            }
            "PolygonConnect" if is_board_wide => {
                // The board-wide polygon connect style is ticad's zone default.
                let zd = &mut board.zone_defaults;
                zd.pad_connection = match rule.get("CONNECTSTYLE").map(str::trim) {
                    Some(s) if s.eq_ignore_ascii_case("Direct") => ZoneConnection::Full,
                    Some(s) if s.eq_ignore_ascii_case("NoConnect") => ZoneConnection::None,
                    _ => ZoneConnection::Thermal,
                };
                if let Some(gap) = parse_opt_nm("AIRGAPWIDTH") {
                    zd.thermal_gap = gap;
                }
                if let Some(w) = parse_opt_nm("RELIEFCONDUCTORWIDTH") {
                    zd.thermal_bridge_width = w;
                }
                record_board_rule_name(&mut board.vars, kind, &name);
                report.imported_rules += 1;
            }
            "MinimumSolderMaskSliver" => {
                if !is_board_wide {
                    record_untranslated_rule(
                        &mut board.vars,
                        report,
                        &mut untranslated_idx,
                        source,
                        rule,
                        &name,
                        kind,
                        "scoped MinimumSolderMaskSliver rule is not supported".to_owned(),
                    );
                } else if let Some(w) = parse_opt_nm("MINSOLDERMASKWIDTH") {
                    board_rules.min_mask_web = w;
                    record_board_rule_name(&mut board.vars, kind, &name);
                    report.imported_rules += 1;
                } else {
                    record_untranslated_rule(
                        &mut board.vars,
                        report,
                        &mut untranslated_idx,
                        source,
                        rule,
                        &name,
                        kind,
                        "missing MINSOLDERMASKWIDTH value".to_owned(),
                    );
                }
            }
            "SilkToSilkClearance" => {
                if !is_board_wide {
                    record_untranslated_rule(
                        &mut board.vars,
                        report,
                        &mut untranslated_idx,
                        source,
                        rule,
                        &name,
                        kind,
                        "scoped SilkToSilkClearance rule is not supported".to_owned(),
                    );
                } else if let Some(gap) = parse_opt_nm("GAP") {
                    board_rules.min_silk_clearance = gap;
                    record_board_rule_name(&mut board.vars, kind, &name);
                    report.imported_rules += 1;
                } else {
                    record_untranslated_rule(
                        &mut board.vars,
                        report,
                        &mut untranslated_idx,
                        source,
                        rule,
                        &name,
                        kind,
                        "missing GAP value".to_owned(),
                    );
                }
            }
            "BoardOutlineClearance" => {
                if !is_board_wide {
                    record_untranslated_rule(
                        &mut board.vars,
                        report,
                        &mut untranslated_idx,
                        source,
                        rule,
                        &name,
                        kind,
                        "scoped BoardOutlineClearance rule is not supported".to_owned(),
                    );
                } else if let Some(gap) = parse_opt_nm("GAP") {
                    board_rules.min_copper_edge_clearance = gap;
                    record_board_rule_name(&mut board.vars, kind, &name);
                    report.imported_rules += 1;
                } else {
                    record_untranslated_rule(
                        &mut board.vars,
                        report,
                        &mut untranslated_idx,
                        source,
                        rule,
                        &name,
                        kind,
                        "missing GAP value".to_owned(),
                    );
                }
            }
            _ => {
                record_untranslated_rule(
                    &mut board.vars,
                    report,
                    &mut untranslated_idx,
                    source,
                    rule,
                    &name,
                    kind,
                    format!("unsupported Altium rule kind '{kind}'"),
                );
            }
        }
    }

    if !custom_rules.is_empty() {
        let rs = RuleSet(custom_rules, Default::default());
        board.custom_rules = ticad_rules::file::write_rules(&rs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(len: usize, at: usize, byte: u8) -> PropertyList {
        let mut data = vec![0u8; len];
        if at < len {
            data[at] = byte;
        }
        let hex: String = data.iter().map(|b| format!("{b:02X}")).collect();
        vec![("RAW_BINARY_RECORD".to_owned(), hex)]
    }

    /// Scope text the translator cannot take is kept as it is: non-ASCII text next to a query
    /// name, values with quotes or wildcards, and nesting past the depth cap.
    #[test]
    fn altium_scope_translation_rejects_unsafe_text() {
        for scope in [
            "InNet\u{e9}X('a')",
            "\u{fc}InNet('a')",
            "InComponent('U?')",
            "InNet('GND*')",
            "InNet(\"x' || A.NetName == 'y\")",
            &format!("{}IsVia{}", "(".repeat(100), ")".repeat(100)),
            &format!("{}IsVia", "not ".repeat(100)),
        ] {
            assert_eq!(translate_altium_scope(scope, 'A'), Err(scope.to_owned()), "{scope}");
        }
        let net = |v: &str| Expr::Bin(Box::new(Expr::Prop('A', "NetName".into())), "==".into(), Box::new(Expr::Str(v.into())));
        assert_eq!(translate_altium_scope("InNet('\u{dc}ber')", 'A'), Ok(Some(net("\u{dc}ber"))));
        assert_eq!(
            translate_altium_scope("not (InNet('A') or InNet('B (2)'))", 'A'),
            Ok(Some(Expr::Not(Box::new(or_expr(net("A"), net("B (2)"))))))
        );
        assert!(query_mentions_polygon("IsVia and not InPolygon"));
        assert!(!query_mentions_polygon("InNet('InPolygon')"));
    }

    #[test]
    fn board_wide_rule_kinds_skip_disabled_and_scoped_rules() {
        let rule = |props: &[(&str, &str)]| AltiumPropertyRecord {
            kind: crate::import::altium::records::PropertyRecordKind::Rule,
            properties: props.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
        };
        let rules = [
            rule(&[("RULEKIND", "Clearance"), ("ENABLED", "FALSE")]),
            rule(&[("RULEKIND", "Width"), ("ENABLED", "TRUE"), ("SCOPE1EXPRESSION", "All")]),
            rule(&[("RULEKIND", "PlaneConnect")]),
            rule(&[("RULEKIND", "RoutingVias"), ("SCOPE1EXPRESSION", "InNet('GND')")]),
        ];
        let kinds: Vec<&str> = board_wide_rule_kinds(&rules).into_iter().collect();
        assert_eq!(kinds, ["PlaneConnect", "Width"]);
    }

    #[test]
    fn keepout_restrictions_from_binary_tracks_and_arcs() {
        // Record body layouts from KiCad's ATRACK6 and AARC6 parsers (altium_parser_pcb.cpp):
        // layer 0, flags 1..3, net 3, polygon 5, component 7, 4 unknown bytes 9, then a track's
        // start 13, end 21, width 29, subpolyindex 33, 1 byte 35, unionindex 36, 1 byte 40,
        // V7 layer 41, restrictions 45; an arc's centre 13, radius 21, angles 25 and 33,
        // width 41, subpolyindex 45, 1 byte 47, unionindex 48, V7 layer 52, restrictions 56.
        assert_eq!(keepout_restrictions(&raw(46, 45, 0x06), TRACK_RESTRICTIONS_OFFSET), Some(6));
        assert_eq!(keepout_restrictions(&raw(60, 56, 0x1e), ARC_RESTRICTIONS_OFFSET), Some(30));
        // A short (older) record has no restrictions byte.
        assert_eq!(keepout_restrictions(&raw(45, 99, 0), TRACK_RESTRICTIONS_OFFSET), None);
        // The ASCII property wins; no known bit means everything.
        let mut p = raw(46, TRACK_RESTRICTIONS_OFFSET, 0x06);
        p.push(("KEEPOUTRESTRICTIONS".to_owned(), "3".to_owned()));
        assert_eq!(keepout_restrictions(&p, TRACK_RESTRICTIONS_OFFSET), Some(3));
        assert_eq!(keepout_restrictions(&raw(46, TRACK_RESTRICTIONS_OFFSET, 0x20), TRACK_RESTRICTIONS_OFFSET), Some(RESTRICT_ALL));

        let mut report = ImportReport::default();
        assert_eq!(keepout_restrictions_or_all(&raw(45, 99, 0), TRACK_RESTRICTIONS_OFFSET, "track", &mut report, None), RESTRICT_ALL);
        assert_eq!(report.losses.entries().len(), 1);
    }
}
