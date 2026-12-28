//! The reports of the open board (ARCH_OUT_012); their rows are made in `ticad_fab::report`.

use ticad_fab::report::{self, Report, ReportKind};

use crate::{Engine, EngineError};

impl Engine {
    /// The report `kind`, complete (no row limit). `selection` (item uuids) narrows the
    /// statistics report; the other reports are of the whole board.
    pub fn report(&self, kind: ReportKind, selection: Option<&[String]>) -> Result<Report, EngineError> {
        if selection.is_some() && kind != ReportKind::Statistics {
            return Err(EngineError(format!("the {} report has no selection scope", kind.name())));
        }
        let board = self.board()?;
        Ok(match kind {
            ReportKind::Statistics => report::statistics_with(board, self.item_index()?.copper(), &*self.connectivity()?, selection),
            ReportKind::Info => {
                let path = self.board_path().map(|p| p.display().to_string()).unwrap_or_default();
                report::info(board, &path, self.connectivity()?.ratsnest.len())
            }
            ReportKind::Footprints => report::footprints(board, None, usize::MAX),
            ReportKind::Unrouted => report::unrouted(board, &self.connectivity()?.ratsnest, usize::MAX),
        })
    }
}
