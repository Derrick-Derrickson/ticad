//! Foreign-to-native layer mapping and automatic layer matching (`ARCH_IO_003`).

use std::collections::{BTreeMap, BTreeSet};
use ticad_model::LayerId;

/// Physical or logical function of a foreign board layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LayerFunction {
    TopCopper,
    BottomCopper,
    InnerCopper(u8),
    TopSolderMask,
    BottomSolderMask,
    TopSilkscreen,
    BottomSilkscreen,
    TopPaste,
    BottomPaste,
    TopAdhesive,
    BottomAdhesive,
    TopCourtyard,
    BottomCourtyard,
    TopFab,
    BottomFab,
    Outline,
    Margin,
    Drawings,
    Comments,
    Eco1,
    Eco2,
    Mechanical,
    Other,
}

/// Description of a layer in a foreign board file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignLayer {
    pub name: String,
    pub function: Option<LayerFunction>,
    pub stack_order: Option<u8>,
}

impl ForeignLayer {
    /// Create a foreign layer descriptor with just its name.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            function: None,
            stack_order: None,
        }
    }

    /// Attach a layer function.
    pub fn with_function(mut self, function: LayerFunction) -> Self {
        self.function = Some(function);
        self
    }

    /// Attach a 1-based stack order.
    pub fn with_stack_order(mut self, order: u8) -> Self {
        self.stack_order = Some(order);
        self
    }
}

/// Mapping from foreign layer names to native [`LayerId`]s (`None` means drop the layer).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LayerMap {
    entries: BTreeMap<String, Option<LayerId>>,
}

impl LayerMap {
    /// Create an empty layer map.
    pub fn new() -> Self {
        Self::default()
    }

    /// Map `foreign_name` to `target`.
    pub fn map(&mut self, foreign_name: impl Into<String>, target: LayerId) {
        self.entries.insert(foreign_name.into(), Some(target));
    }

    /// Mark `foreign_name` as explicitly dropped on import.
    pub fn drop_layer(&mut self, foreign_name: impl Into<String>) {
        self.entries.insert(foreign_name.into(), None);
    }

    /// Look up the mapping entry for `foreign_name`.
    /// Returns `None` if unlisted, `Some(None)` if dropped, `Some(Some(id))` if mapped.
    pub fn get(&self, foreign_name: &str) -> Option<Option<LayerId>> {
        self.entries.get(foreign_name).copied()
    }

    /// Resolve `foreign_name` to a native [`LayerId`], returning `None` if unlisted or dropped.
    pub fn resolve(&self, foreign_name: &str) -> Option<LayerId> {
        self.entries.get(foreign_name).copied().flatten()
    }

    /// Returns `true` if `foreign_name` is explicitly mapped to a native layer.
    pub fn is_mapped(&self, foreign_name: &str) -> bool {
        matches!(self.entries.get(foreign_name), Some(Some(_)))
    }

    /// Returns `true` if `foreign_name` is explicitly marked as dropped.
    pub fn is_dropped(&self, foreign_name: &str) -> bool {
        matches!(self.entries.get(foreign_name), Some(None))
    }

    /// All entries in deterministic key order.
    pub fn entries(&self) -> &BTreeMap<String, Option<LayerId>> {
        &self.entries
    }

    /// Merge `overrides` on top of `self`.
    pub fn apply_overrides(&mut self, overrides: &LayerMap) {
        for (k, v) in &overrides.entries {
            self.entries.insert(k.clone(), *v);
        }
    }

    /// Write the map in the form [`LayerMap::parse_spec`] reads. Fails for a foreign name that
    /// the form cannot hold.
    pub fn to_spec(&self) -> Result<String, String> {
        let mut items = Vec::with_capacity(self.entries.len());
        for (name, target) in &self.entries {
            if name.trim() != name || name.is_empty() || name.contains([',', ';', '=']) {
                return Err(format!("layer name '{name}' cannot be written in a layer mapping"));
            }
            let native = target.map_or_else(|| "-".to_owned(), LayerId::name);
            items.push(format!("{name}={native}"));
        }
        Ok(items.join(","))
    }

    /// Parse a comma- or semicolon-separated `foreign=native` mapping specification.
    ///
    /// Use `-` or `drop` on the right-hand side to drop a layer (e.g. `TopLayer=F.Cu,KeepOut=-`).
    pub fn parse_spec(spec: &str) -> Result<Self, String> {
        let mut map = Self::new();
        for raw in spec.split([',', ';']) {
            let item = raw.trim();
            if item.is_empty() {
                continue;
            }
            let Some((lhs, rhs)) = item.split_once('=') else {
                return Err(format!("invalid layer mapping '{item}': expected FOREIGN=NATIVE"));
            };
            let foreign = lhs.trim();
            let native = rhs.trim();
            if foreign.is_empty() || native.is_empty() {
                return Err(format!("invalid layer mapping '{item}': empty layer name"));
            }
            if native == "-" || native.eq_ignore_ascii_case("drop") {
                map.drop_layer(foreign);
            } else if let Some(id) = LayerId::from_name(native) {
                map.map(foreign, id);
            } else {
                return Err(format!("unknown native layer '{native}' in mapping '{item}'"));
            }
        }
        Ok(map)
    }
}

/// Automatically map foreign layers to native [`LayerId`]s by function first, then by name.
pub fn auto_map(foreign_layers: &[ForeignLayer]) -> LayerMap {
    let mut map = LayerMap::new();
    let mut used: BTreeSet<LayerId> = BTreeSet::new();

    for fl in foreign_layers {
        let matched = fl
            .function
            .and_then(|f| match_by_function(f, &used))
            .or_else(|| match_by_name(&fl.name, &used));
        if let Some(id) = matched {
            used.insert(id);
            map.map(fl.name.clone(), id);
        }
    }
    map
}

fn next_free_user_layer(used: &BTreeSet<LayerId>) -> Option<LayerId> {
    (1u8..45)
        .map(LayerId::user)
        .find(|id| !used.contains(id))
}

fn match_by_function(func: LayerFunction, used: &BTreeSet<LayerId>) -> Option<LayerId> {
    match func {
        LayerFunction::TopCopper => Some(LayerId::F_CU),
        LayerFunction::BottomCopper => Some(LayerId::B_CU),
        LayerFunction::InnerCopper(n) if (1..=30).contains(&n) => Some(LayerId::inner(n)),
        LayerFunction::InnerCopper(_) => None,
        LayerFunction::TopSolderMask => Some(LayerId::F_MASK),
        LayerFunction::BottomSolderMask => Some(LayerId::B_MASK),
        LayerFunction::TopSilkscreen => Some(LayerId::F_SILKS),
        LayerFunction::BottomSilkscreen => Some(LayerId::B_SILKS),
        LayerFunction::TopPaste => Some(LayerId::F_PASTE),
        LayerFunction::BottomPaste => Some(LayerId::B_PASTE),
        LayerFunction::TopAdhesive => Some(LayerId::F_ADHES),
        LayerFunction::BottomAdhesive => Some(LayerId::B_ADHES),
        LayerFunction::TopCourtyard => Some(LayerId::F_CRTYD),
        LayerFunction::BottomCourtyard => Some(LayerId::B_CRTYD),
        LayerFunction::TopFab => Some(LayerId::F_FAB),
        LayerFunction::BottomFab => Some(LayerId::B_FAB),
        LayerFunction::Outline => Some(LayerId::EDGE_CUTS),
        LayerFunction::Margin => Some(LayerId::MARGIN),
        LayerFunction::Drawings => Some(LayerId::DWGS_USER),
        LayerFunction::Comments => Some(LayerId::CMTS_USER),
        LayerFunction::Eco1 => Some(LayerId::ECO1_USER),
        LayerFunction::Eco2 => Some(LayerId::ECO2_USER),
        LayerFunction::Mechanical => next_free_user_layer(used),
        LayerFunction::Other => None,
    }
}

fn normalize_name(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn parse_trailing_u8(s: &str, prefixes: &[&str]) -> Option<u8> {
    for p in prefixes {
        if let Some(rest) = s.strip_prefix(p)
            && let Ok(n) = rest.parse::<u8>()
        {
            return Some(n);
        }
    }
    None
}

fn match_by_name(name: &str, used: &BTreeSet<LayerId>) -> Option<LayerId> {
    if let Some(exact) = LayerId::from_name(name.trim()) {
        return Some(exact);
    }
    let norm = normalize_name(name);
    match norm.as_str() {
        "top" | "toplayer" | "topcopper" | "component" | "comp" | "gtl" | "l1" => {
            Some(LayerId::F_CU)
        }
        "bottom" | "bottomlayer" | "bottomcopper" | "solder" | "gbl" => Some(LayerId::B_CU),
        "topmask" | "topsolder" | "topsoldermask" | "tstop" | "gts" => Some(LayerId::F_MASK),
        "bottommask" | "bottomsolder" | "bottomsoldermask" | "bstop" | "gbs" => {
            Some(LayerId::B_MASK)
        }
        "topoverlay" | "topsilk" | "topsilkscreen" | "tplace" | "tnames" | "gto" => {
            Some(LayerId::F_SILKS)
        }
        "bottomoverlay" | "bottomsilk" | "bottomsilkscreen" | "bplace" | "bnames" | "gbo" => {
            Some(LayerId::B_SILKS)
        }
        "toppaste" | "tcream" | "gtp" => Some(LayerId::F_PASTE),
        "bottompaste" | "bcream" | "gbp" => Some(LayerId::B_PASTE),
        "topadhesive" | "topadhes" | "tglue" => Some(LayerId::F_ADHES),
        "bottomadhesive" | "bottomadhes" | "bglue" => Some(LayerId::B_ADHES),
        "topcourtyard" | "topcrtyd" | "fcourtyard" | "tkeepout" => Some(LayerId::F_CRTYD),
        "bottomcourtyard" | "bottomcrtyd" | "bcourtyard" | "bkeepout" => Some(LayerId::B_CRTYD),
        "topassembly" | "topfab" | "tdocu" => Some(LayerId::F_FAB),
        "bottomassembly" | "bottomfab" | "bdocu" => Some(LayerId::B_FAB),
        "outline" | "boardoutline" | "edgecuts" | "dimension" | "profile" | "gko" => {
            Some(LayerId::EDGE_CUTS)
        }
        "margin" => Some(LayerId::MARGIN),
        "drawings" | "dwgs" | "userdrawings" => Some(LayerId::DWGS_USER),
        "comments" | "cmts" | "usercomments" => Some(LayerId::CMTS_USER),
        "eco1" | "usereco1" => Some(LayerId::ECO1_USER),
        "eco2" | "usereco2" => Some(LayerId::ECO2_USER),
        _ => {
            if let Some(n) =
                parse_trailing_u8(&norm, &["inner", "midlayer", "mid", "in", "int", "plane"])
                && (1..=30).contains(&n)
            {
                return Some(LayerId::inner(n));
            }
            if parse_trailing_u8(&norm, &["mechanical", "mech", "gm"]).is_some() {
                return next_free_user_layer(used);
            }
            None
        }
    }
}
