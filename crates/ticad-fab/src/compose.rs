//! Per-file layer composition for fabrication outputs (REQ_OUT_010, ARCH_OUT_001).
//!
//! # Draw order within a file
//!
//! Within each composed output file, layers are drawn in a fixed, deterministic order:
//! 1. The file's own `layers` in their configured order (first occurrence wins on duplicates).
//! 2. Any `add_to_all` layers not already present in the file's `layers`, in their configured order.
//!
//! Within each layer, board items are drawn in `work_items` order (deterministic and independent
//! of thread count).

use crate::framework::Settings;
use ticad_model::{Board, LayerId};

/// One output file and its ordered list of board layers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileLayers {
    /// Output file stem (e.g. `"F_Cu"` -> `"{board}-F_Cu.gbr"`).
    pub stem: String,
    /// Ordered board layers to plot into this file.
    pub layers: Vec<LayerId>,
}

/// Per-file layer composition for an output (REQ_OUT_010).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerComposition {
    pub files: Vec<FileLayers>,
    pub add_to_all: Vec<LayerId>,
}

impl LayerComposition {
    /// Default one-layer-per-file composition matching the standard Gerber output set.
    pub fn default_for_board(board: &Board) -> Self {
        let mut files: Vec<FileLayers> = board
            .copper_stack()
            .into_iter()
            .map(|l| FileLayers {
                stem: l.name().replace('.', "_"),
                layers: vec![l],
            })
            .collect();
        for (l, stem) in [
            (LayerId::F_MASK, "F_Mask"),
            (LayerId::B_MASK, "B_Mask"),
            (LayerId::F_SILKS, "F_Silkscreen"),
            (LayerId::B_SILKS, "B_Silkscreen"),
            (LayerId::F_PASTE, "F_Paste"),
            (LayerId::B_PASTE, "B_Paste"),
            (LayerId::EDGE_CUTS, "Edge_Cuts"),
        ] {
            files.push(FileLayers {
                stem: stem.to_string(),
                layers: vec![l],
            });
        }
        Self {
            files,
            add_to_all: Vec::new(),
        }
    }

    /// Build a [`LayerComposition`] from generator [`Settings`].
    ///
    /// Supported settings:
    /// - `files`: array of `{ name = "...", layers = ["..."] }` tables, or a table mapping
    ///   `stem = ["..."]` (sorted deterministically by stem).
    /// - `layers`: legacy stem filter (`TextList`) applied to [`Self::default_for_board`] when
    ///   `files` is omitted.
    /// - `add_to_all`: list of layer names appended to every output file.
    pub fn from_settings(board: &Board, settings: &Settings) -> Result<Self, String> {
        let add_to_all = match settings.get("add_to_all") {
            Some(v) => parse_layer_list(v, "add_to_all")?,
            None => Vec::new(),
        };

        let has_files = settings.get("files").is_some();
        let has_layers = settings.get("layers").is_some();
        if has_files && has_layers {
            return Err("cannot specify both `files` and `layers`".to_string());
        }

        let files = if let Some(v) = settings.get("files") {
            parse_files_setting(v)?
        } else {
            let mut base = Self::default_for_board(board).files;
            if let Some(allowed) = settings.get_str_list("layers") {
                base.retain(|f| allowed.contains(&f.stem.as_str()));
            }
            base
        };

        Ok(Self { files, add_to_all })
    }

    /// Resolve the final per-file layer lists in fixed draw order, deduplicating layers per file.
    pub fn compose(&self) -> Vec<FileLayers> {
        self.files
            .iter()
            .map(|f| {
                let mut layers = Vec::with_capacity(f.layers.len() + self.add_to_all.len());
                for &l in f.layers.iter().chain(self.add_to_all.iter()) {
                    if !layers.contains(&l) {
                        layers.push(l);
                    }
                }
                FileLayers {
                    stem: f.stem.clone(),
                    layers,
                }
            })
            .collect()
    }
}

/// Parse a board layer name (canonical KiCad name or underscore stem like `"F_Cu"`).
pub fn parse_layer(name: &str) -> Result<LayerId, String> {
    if let Some(id) = LayerId::from_name(name) {
        return Ok(id);
    }
    let dotted = name.replace('_', ".");
    LayerId::from_name(&dotted).ok_or_else(|| format!("unknown layer `{name}`"))
}

fn parse_layer_list(value: &toml::Value, field: &str) -> Result<Vec<LayerId>, String> {
    let arr = value
        .as_array()
        .ok_or_else(|| format!("setting `{field}` expects an array of layer names"))?;
    arr.iter()
        .map(|item| {
            let s = item
                .as_str()
                .ok_or_else(|| format!("setting `{field}` expects string layer names"))?;
            parse_layer(s)
        })
        .collect()
}

fn parse_files_setting(value: &toml::Value) -> Result<Vec<FileLayers>, String> {
    match value {
        toml::Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            let mut seen = std::collections::HashSet::with_capacity(items.len());
            for item in items {
                let tbl = item.as_table().ok_or_else(|| {
                    "setting `files` array entries must be tables `{ name, layers }`".to_string()
                })?;
                let stem = tbl
                    .get("name")
                    .or_else(|| tbl.get("file"))
                    .and_then(toml::Value::as_str)
                    .ok_or_else(|| {
                        "setting `files` entry requires a string `name`".to_string()
                    })?;
                if stem.is_empty() {
                    return Err("setting `files` entry `name` must not be empty".to_string());
                }
                if !seen.insert(stem.to_string()) {
                    return Err(format!("duplicate stem `{stem}` in setting `files`"));
                }
                let layers_val = tbl.get("layers").ok_or_else(|| {
                    format!("setting `files` entry `{stem}` requires `layers`")
                })?;
                let layers = parse_layer_list(layers_val, "files.layers")?;
                if layers.is_empty() {
                    return Err(format!(
                        "setting `files` entry `{stem}` must have at least one layer"
                    ));
                }
                out.push(FileLayers {
                    stem: stem.to_string(),
                    layers,
                });
            }
            Ok(out)
        }
        toml::Value::Table(map) => {
            let mut out = Vec::with_capacity(map.len());
            for (stem, layers_val) in map {
                if stem.is_empty() {
                    return Err("setting `files` key must not be empty".to_string());
                }
                let layers = parse_layer_list(layers_val, "files")?;
                if layers.is_empty() {
                    return Err(format!(
                        "setting `files` entry `{stem}` must have at least one layer"
                    ));
                }
                out.push(FileLayers {
                    stem: stem.clone(),
                    layers,
                });
            }
            Ok(out)
        }
        _ => Err(
            "setting `files` expects an array of `{ name, layers }` or a table of `stem = [layers]`"
                .to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_layer_accepts_canonical_and_underscore_names() {
        assert_eq!(parse_layer("F.Cu").unwrap(), LayerId::F_CU);
        assert_eq!(parse_layer("F_Cu").unwrap(), LayerId::F_CU);
        assert_eq!(parse_layer("Edge.Cuts").unwrap(), LayerId::EDGE_CUTS);
        assert_eq!(parse_layer("Edge_Cuts").unwrap(), LayerId::EDGE_CUTS);
        assert_eq!(parse_layer("F.Silkscreen").unwrap(), LayerId::F_SILKS);
        assert!(parse_layer("NoSuchLayer").is_err());
    }

    #[test]
    fn compose_preserves_order_and_deduplicates() {
        let comp = LayerComposition {
            files: vec![
                FileLayers {
                    stem: "a".into(),
                    layers: vec![LayerId::F_CU, LayerId::F_SILKS, LayerId::F_CU],
                },
                FileLayers {
                    stem: "edge".into(),
                    layers: vec![LayerId::EDGE_CUTS],
                },
            ],
            add_to_all: vec![LayerId::EDGE_CUTS, LayerId::MARGIN],
        };
        let resolved = comp.compose();
        assert_eq!(
            resolved[0].layers,
            vec![LayerId::F_CU, LayerId::F_SILKS, LayerId::EDGE_CUTS, LayerId::MARGIN]
        );
        assert_eq!(
            resolved[1].layers,
            vec![LayerId::EDGE_CUTS, LayerId::MARGIN]
        );
    }

    #[test]
    fn files_table_and_conflict_validation() {
        let board = Board::default();
        let mut s = Settings::new();
        let mut map = toml::map::Map::new();
        map.insert(
            "assy".into(),
            toml::Value::Array(vec!["F.Cu".into(), "F.SilkS".into()]),
        );
        s.set("files", toml::Value::Table(map));
        let comp = LayerComposition::from_settings(&board, &s).unwrap();
        assert_eq!(comp.files.len(), 1);
        assert_eq!(comp.files[0].stem, "assy");
        assert_eq!(comp.files[0].layers, vec![LayerId::F_CU, LayerId::F_SILKS]);

        s.set("layers", toml::Value::Array(vec!["F_Cu".into()]));
        assert!(LayerComposition::from_settings(&board, &s).is_err());
    }

    #[test]
    fn files_rejects_duplicate_stems_and_empty_layers() {
        let board = Board::default();

        // Duplicate stems in array form.
        let mut s = Settings::new();
        let mut e1 = toml::map::Map::new();
        e1.insert("name".into(), "dup".into());
        e1.insert("layers".into(), toml::Value::Array(vec!["F.Cu".into()]));
        let mut e2 = toml::map::Map::new();
        e2.insert("name".into(), "dup".into());
        e2.insert("layers".into(), toml::Value::Array(vec!["B.Cu".into()]));
        s.set(
            "files",
            toml::Value::Array(vec![toml::Value::Table(e1), toml::Value::Table(e2)]),
        );
        assert!(LayerComposition::from_settings(&board, &s).is_err());

        // Empty layers list in array form.
        let mut s = Settings::new();
        let mut empty_entry = toml::map::Map::new();
        empty_entry.insert("name".into(), "empty".into());
        empty_entry.insert("layers".into(), toml::Value::Array(Vec::new()));
        s.set("files", toml::Value::Array(vec![toml::Value::Table(empty_entry)]));
        assert!(LayerComposition::from_settings(&board, &s).is_err());

        // Empty layers list in table form.
        let mut s = Settings::new();
        let mut map = toml::map::Map::new();
        map.insert("empty".into(), toml::Value::Array(Vec::new()));
        s.set("files", toml::Value::Table(map));
        assert!(LayerComposition::from_settings(&board, &s).is_err());
    }
}
