//! Gerber output file naming conventions (REQ_OUT_011, ARCH_OUT_002).

use super::settings::GerberNaming;
use crate::compose::FileLayers;
use std::collections::{BTreeMap, HashSet};
use ticad_model::LayerId;

/// Protel-style file extension (without leading dot) for a board layer, if one exists.
///
/// Copper layers map to `GTL` (`F.Cu`), `GBL` (`B.Cu`), and `G1`..`G30` (`In1.Cu`..`In30.Cu`),
/// keeping all 32 copper layers unique.
pub fn protel_extension(layer: LayerId) -> Option<String> {
    match layer {
        LayerId::F_CU => Some("GTL".to_string()),
        LayerId::B_CU => Some("GBL".to_string()),
        l if l.is_copper() => {
            let inner_index = l.0 / 2 - 1;
            Some(format!("G{inner_index}"))
        }
        LayerId::F_MASK => Some("GTS".to_string()),
        LayerId::B_MASK => Some("GBS".to_string()),
        LayerId::F_SILKS => Some("GTO".to_string()),
        LayerId::B_SILKS => Some("GBO".to_string()),
        LayerId::F_PASTE => Some("GTP".to_string()),
        LayerId::B_PASTE => Some("GBP".to_string()),
        LayerId::F_ADHES => Some("GTA".to_string()),
        LayerId::B_ADHES => Some("GBA".to_string()),
        LayerId::EDGE_CUTS => Some("GKO".to_string()),
        _ => None,
    }
}

/// Resolve output filenames for every composed layer file in `files`, ensuring uniqueness.
pub fn resolve_layer_filenames(
    naming: &GerberNaming,
    board_name: &str,
    files: &[FileLayers],
) -> Result<Vec<String>, String> {
    let resolved = match naming {
        GerberNaming::Standard => files
            .iter()
            .map(|f| format!("{board_name}-{}.gbr", f.stem))
            .collect(),
        GerberNaming::Protel => resolve_protel(board_name, files),
        GerberNaming::Pattern(pat) => resolve_pattern(pat, board_name, files)?,
    };

    let mut seen = HashSet::with_capacity(resolved.len());
    for name in &resolved {
        if name.trim().is_empty() {
            return Err("gerber naming produced an empty filename".to_string());
        }
        if !seen.insert(name.as_str()) {
            return Err(format!(
                "gerber naming produced duplicate filename `{name}`"
            ));
        }
    }
    Ok(resolved)
}

fn resolve_protel(board_name: &str, files: &[FileLayers]) -> Vec<String> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let exts: Vec<Option<String>> = files
        .iter()
        .map(|f| {
            let ext = f.layers.first().copied().and_then(protel_extension);
            if let Some(e) = &ext {
                *counts.entry(e.clone()).or_insert(0) += 1;
            }
            ext
        })
        .collect();

    files
        .iter()
        .zip(exts)
        .map(|(f, ext)| match ext {
            Some(e) if counts.get(&e).copied().unwrap_or(0) == 1 => {
                format!("{board_name}.{e}")
            }
            Some(e) => format!("{board_name}-{}.{e}", f.stem),
            None => format!("{board_name}-{}.gbr", f.stem),
        })
        .collect()
}

fn resolve_pattern(
    pattern: &str,
    board_name: &str,
    files: &[FileLayers],
) -> Result<Vec<String>, String> {
    if pattern.trim().is_empty() {
        return Err("gerber naming pattern cannot be empty".to_string());
    }
    Ok(files
        .iter()
        .map(|f| {
            let ext = f
                .layers
                .first()
                .copied()
                .and_then(protel_extension)
                .unwrap_or_else(|| "gbr".to_string());
            pattern
                .replace("{board}", board_name)
                .replace("{layer}", &f.stem)
                .replace("{ext}", &ext)
        })
        .collect())
}
