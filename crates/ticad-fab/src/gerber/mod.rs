//! Extended Gerber (RS-274X / X2) fabrication output generator (ARCH_OUT_002).

pub mod attrs;
pub mod format;
pub mod job;
pub mod naming;
pub mod options;
pub mod settings;
pub mod writer;
pub mod x3;

pub use format::GerberFormat;
pub use job::{gerber_job_json, push_gerber_job, GerberJobGenerator};
pub use naming::{protel_extension, resolve_layer_filenames};
pub use settings::{gerber_schema, GerberNaming, GerberSettings, GerberUnits};
pub use writer::{gerber_layer, gerber_layers, try_gerber_layer, try_gerber_layers};
pub use x3::{gerber_x3_side, GerberX3Generator};

use crate::compose::{FileLayers, LayerComposition};
use crate::framework::{Generator, OutputSink, Schema, Settings, Snapshot};
use ticad_geom::par::{par_items, NoCtx};
use ticad_model::LayerId;
use writer::{fab_conn, layers_gerber_with_settings, work_items};

const DOC_LAYERS: [(LayerId, &str); 5] = [
    (LayerId::F_FAB, "F_Fab"),
    (LayerId::B_FAB, "B_Fab"),
    (LayerId::F_CRTYD, "F_CrtYd"),
    (LayerId::B_CRTYD, "B_CrtYd"),
    (LayerId::DWGS_USER, "Dwgs_User"),
];

/// Gerber X2 (RS-274X) generator for copper, mask, silkscreen, paste, outline, and documentation
/// layers, writing zone fills as regions (REQ_OUT_001, REQ_OUT_008).
pub struct GerberGenerator;

impl Generator for GerberGenerator {
    fn id(&self) -> &str {
        "gerber"
    }

    fn settings(&self) -> Schema {
        gerber_schema()
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let b = &snapshot.board;
        let name = &snapshot.name;
        let parsed = GerberSettings::from_settings(settings)?;
        let mut layer_comp = LayerComposition::from_settings(b, settings)?;
        if parsed.documentation && parsed.files.is_none() {
            for (l, stem) in DOC_LAYERS {
                if let Some(allowed) = &parsed.layers
                    && !allowed.iter().any(|s| s == stem)
                {
                    continue;
                }
                layer_comp.files.push(FileLayers {
                    stem: stem.to_string(),
                    layers: vec![l],
                });
            }
        }
        // The layer of each file made for one layer; `add_to_all` layers do not count.
        let own: Vec<(String, LayerId)> = layer_comp
            .files
            .iter()
            .filter_map(|f| match f.layers[..] {
                [l] => Some((f.stem.clone(), l)),
                _ => None,
            })
            .collect();
        let mut comp = layer_comp.compose();
        // A file that held only review markup is not written at all (REQ_RUL_202).
        comp.retain_mut(|f| {
            let before = f.layers.len();
            f.layers.retain(|&l| !b.is_review_markup(l));
            before == 0 || !f.layers.is_empty()
        });
        let filenames = resolve_layer_filenames(&parsed.naming, name, &comp)?;
        let file_jobs: Vec<(&FileLayers, &String)> = comp.iter().zip(filenames.iter()).collect();

        let work = work_items(b);
        let need_conn = comp.iter().any(|f| f.layers.iter().any(|l| l.is_copper()));
        let conn = need_conn.then(|| fab_conn(b)).flatten();
        let rendered: Vec<(String, String)> = par_items(&file_jobs, &NoCtx, |_, (f, file), _| {
            let text = layers_gerber_with_settings(b, &work, &f.layers, name, conn.as_ref(), &parsed)?;
            Ok::<_, String>(((*file).clone(), text))
        })
        .expect("no cancellation")
        .into_iter()
        .collect::<Result<Vec<_>, String>>()?;

        for (f, (file, text)) in comp.iter().zip(rendered) {
            if let Some((_, l)) = own.iter().find(|(stem, _)| *stem == f.stem) {
                sink.set_layer(file.clone(), *l);
            }
            sink.push_text(file, text);
        }
        Ok(())
    }
}
