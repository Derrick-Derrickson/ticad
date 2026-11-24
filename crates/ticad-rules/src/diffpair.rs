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

/// The positive net of the differential pair `net` is in, `None` when it is in no pair.
pub fn positive_net_of(b: &Board, net: NetId) -> Option<NetId> {
    b.net(&pair_of(b, b.net_name(net))?.positive)
}

/// The class of the differential pair `net` is in (`A.DiffPairClass`). The class belongs to the
/// pair, not to either net: it is the net class of the pair's positive net, so both nets of a
/// pair give the same answer even when their own net classes differ. `None` when the net is in
/// no pair; `Default` when the positive net is in no class.
pub fn pair_class_of(b: &Board, net: NetId) -> Option<String> {
    let pos = positive_net_of(b, net)?;
    Some(b.netclass_for(pos).map_or("Default".to_owned(), |c| c.name.clone()))
}
