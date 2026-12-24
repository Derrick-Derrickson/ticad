//! Part data providers: the interface every source of part records implements
//! (ARCH_LIB_006). No provider is built in; the user configures each one.
//!
//! The REST schema an endpoint speaks is documented in
//! `docs/user/reference/schemas/part-provider.md`.

pub mod record;

use std::fmt;

pub use record::{
    Capabilities, Currency, Decimal, Download, Lifecycle, Money, Offer, Parameter, ParseError,
    PartRecord, PriceBreak, SearchQuery, SearchResponse,
};

/// Why a provider gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    /// The source could not be reached or refused the request.
    Unreachable(String),
    /// The source answered with something that does not follow the schema.
    Invalid(String),
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(why) => write!(f, "provider unreachable: {why}"),
            Self::Invalid(why) => write!(f, "invalid provider reply: {why}"),
        }
    }
}

impl std::error::Error for ProviderError {}

/// A source of part records. Calls may block on a disk or a network, so run
/// them in a job, never on the UI thread.
pub trait PartProvider: Send + Sync {
    /// The name the user gave this provider.
    fn name(&self) -> &str;

    /// What this provider can do and return.
    fn capabilities(&self) -> Capabilities;

    /// The parts matching `query`, each stamped with this provider's name and
    /// the fetch time ([`PartRecord::stamp`]).
    fn search(&self, query: &SearchQuery) -> Result<Vec<PartRecord>, ProviderError>;

    /// The part with the provider's identifier `id`, stamped as in `search`;
    /// `None` if the provider has no such part.
    fn get(&self, id: &str) -> Result<Option<PartRecord>, ProviderError>;
}
