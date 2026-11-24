//! Differential pairs, the rules side (REQ_RTE_045, REQ_RUL_034, REQ_RUL_035).
//!
//! The pair model, its suffix inference and its file storage live in `ticad-model`:
//! `Board::is_coupled_pair` and the board file need them, and the rules crate depends on the
//! model. This module is the entry point rules, routing and scope expressions use.

use ticad_model::{Board, NetId};

pub use ticad_model::diffpair::{
    all_pairs, complement, define_pair, explicit_pair, is_positive, pair_of, DiffPair, PairError, PairSource,
    POSITIVE_SUFFIXES, SUFFIXES,
};

/// The name of the differential pair `net` is in (`A.DiffPair`); `None` when it is in no pair.
pub fn pair_name_of(b: &Board, net: NetId) -> Option<String> {
    pair_of(b, b.net_name(net)).map(|p| p.name)
}

/// The class of the differential pair `net` is in (`A.DiffPairClass`): the net class of the
/// net, which is the class of both nets of a pair. `None` when the net is in no pair.
pub fn pair_class_of(b: &Board, net: NetId) -> Option<String> {
    pair_of(b, b.net_name(net))?;
    Some(b.netclass_for(net).map_or("Default".to_owned(), |c| c.name.clone()))
}
