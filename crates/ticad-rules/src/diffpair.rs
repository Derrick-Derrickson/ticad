//! Differential pairs, the rules side (REQ_RTE_045, REQ_RUL_034, REQ_RUL_035).
//!
//! The pair model, its suffix inference and its file storage live in `ticad-model`:
//! `Board::is_coupled_pair` and the board file need them, and the rules crate depends on the
//! model. This module is the entry point rules, routing and scope expressions use.

pub use ticad_model::diffpair::{
    all_pairs, complement, define_pair, explicit_pair, is_positive, pair_of, DiffPair, PairError, PairSource,
    POSITIVE_SUFFIXES, SUFFIXES,
};
