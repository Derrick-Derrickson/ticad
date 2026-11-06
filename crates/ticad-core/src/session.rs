//! An editing session over one board.

use crate::ops::{self, Op, OpError};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_geom::CopperIndex;
use ticad_model::Board;
use ticad_sexpr::Sexpr;

pub struct Session {
    pub board: Board,
    /// Board as loaded (for lossless save diffing).
    orig_board: Board,
    tree: Sexpr,
    pub path: Option<PathBuf>,
    undo: Vec<Vec<Op>>,
    redo: Vec<Vec<Op>>,
    checkpoints: BTreeMap<String, Board>,
    rev: u64,
    index: Option<(u64, Arc<CopperIndex>)>,
}

#[derive(Debug)]
pub struct SessionError(pub String);
impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for SessionError {}
impl From<OpError> for SessionError {
    fn from(e: OpError) -> Self {
        SessionError(e.0)
    }
}

impl Session {
    pub fn open(path: impl AsRef<Path>) -> Result<Session, SessionError> {
        let path = path.as_ref();
        let (board, tree) = ticad_model::load(path).map_err(|e| SessionError(format!("{}: {e}", path.display())))?;
        Ok(Session {
            orig_board: board.clone(),
            board,
            tree,
            path: Some(path.to_owned()),
            undo: Vec::new(),
            redo: Vec::new(),
            checkpoints: BTreeMap::new(),
            rev: 0,
            index: None,
        })
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// Apply a group of ops atomically (all or nothing); one undo step.
    pub fn apply(&mut self, group: Vec<Op>) -> Result<(), SessionError> {
        let mut inv = Vec::with_capacity(group.len());
        for op in group {
            match ops::apply(&mut self.board, op) {
                Ok(i) => inv.push(i),
                Err(e) => {
                    for i in inv.into_iter().rev() {
                        let _ = ops::apply(&mut self.board, i);
                    }
                    return Err(e.into());
                }
            }
        }
        inv.reverse();
        self.undo.push(inv);
        self.redo.clear();
        self.touch();
        Ok(())
    }

    pub fn undo(&mut self) -> bool {
        let Some(g) = self.undo.pop() else { return false };
        let mut inv = Vec::new();
        for op in g {
            if let Ok(i) = ops::apply(&mut self.board, op) {
                inv.push(i);
            }
        }
        inv.reverse();
        self.redo.push(inv);
        self.touch();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(g) = self.redo.pop() else { return false };
        let mut inv = Vec::new();
        for op in g {
            if let Ok(i) = ops::apply(&mut self.board, op) {
                inv.push(i);
            }
        }
        inv.reverse();
        self.undo.push(inv);
        self.touch();
        true
    }

    fn touch(&mut self) {
        self.rev += 1;
    }

    pub fn checkpoint(&mut self, name: &str) {
        self.checkpoints.insert(name.to_owned(), self.board.clone());
    }

    pub fn restore(&mut self, name: &str) -> Result<(), SessionError> {
        let b = self.checkpoints.get(name).ok_or_else(|| SessionError(format!("no checkpoint '{name}'")))?.clone();
        self.board = b;
        self.undo.clear();
        self.redo.clear();
        self.touch();
        Ok(())
    }

    pub fn checkpoints(&self) -> impl Iterator<Item = &str> {
        self.checkpoints.keys().map(|s| s.as_str())
    }

    pub fn checkpoint_board(&self, name: &str) -> Option<&Board> {
        self.checkpoints.get(name)
    }

    /// Copper index for the current revision (rebuilt lazily).
    pub fn index(&mut self) -> Arc<CopperIndex> {
        if let Some((r, i)) = &self.index {
            if *r == self.rev {
                return i.clone();
            }
        }
        let i = Arc::new(CopperIndex::build(&self.board));
        self.index = Some((self.rev, i.clone()));
        i
    }

    pub fn to_kicad_string(&self) -> String {
        let t = crate::save::update_tree(&self.tree, &self.orig_board, &self.board);
        ticad_sexpr::to_kicad_string(&t, ticad_sexpr::FormatMode::Normal)
    }

    pub fn save(&mut self, path: Option<&Path>) -> Result<PathBuf, SessionError> {
        let p = path.map(Path::to_owned).or_else(|| self.path.clone()).ok_or_else(|| SessionError("no path".into()))?;
        let s = self.to_kicad_string();
        std::fs::write(&p, s).map_err(|e| SessionError(format!("write {}: {e}", p.display())))?;
        // Copy the project file alongside if saving elsewhere (netclasses live there).
        if let Some(src) = &self.path {
            let (sp, dp) = (src.with_extension("kicad_pro"), p.with_extension("kicad_pro"));
            if sp != dp && sp.exists() && !dp.exists() {
                let _ = std::fs::copy(sp, dp);
            }
        }
        Ok(p)
    }
}
