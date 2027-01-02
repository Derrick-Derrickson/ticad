//! Footprint, padstack, and design-block libraries and resolution.

pub mod assoc;
pub mod blocks;
pub mod check;
pub mod compare;
pub mod r#gen;
pub mod global_update;
pub mod harvest;
pub mod identity;
pub mod index;
pub mod lib_check;
pub mod library;
pub mod managed;
pub mod model_paths;
pub mod ops;
pub mod package;
pub mod padstack_expr;
pub mod padstack_lib;
pub mod padstack_update;
pub mod param_filter;
pub mod pretty;
pub mod provider;
pub mod recent;
pub mod report;
pub mod search;
pub mod swap;
pub mod table;
pub mod update;
pub mod upgrade;
pub mod watch;

pub use blocks::{BlockInfo, BlockLibrary, DesignBlock};
pub use ops::Disposal;
pub use identity::{identity_of, load_stamped, stamp_identity, RevisionSource};
pub use index::{FootprintMeta, LibraryIndex, RefreshStats};
pub use library::{FootprintLibs, LibError, LibId, Library};
pub use managed::{
    managed_entry, managed_location, Access, InMemoryLibrary, ItemRevision, LifecycleState, Lock, ManagedLibrary,
    Permission, Principal, Usage, MANAGED_FORMAT,
};
pub use padstack_lib::{
    DrillDef, PadstackDef, PadstackError, PadstackKind, PadstackLib, PadstackLibs, PadstackScope, ViaLayers,
};
pub use pretty::PrettyLibrary;
pub use recent::{UserLibraries, DEFAULT_RECENT_LIMIT};
pub use search::{Pattern, SearchFilters, SearchHit, search};
pub use table::{EntryEdit, LibTable, ResolvedEntry, Resolver, TableEntry, TableError, TableScope};
pub use watch::{
    Followed, LibraryChange, LibraryFile, LibrarySource, LibrarySources, LibraryTiming, LibraryWatcher, OpenFootprint,
    ReloadFailure, ReloadOffer,
};
