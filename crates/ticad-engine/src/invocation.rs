//! Which front end asked for a command, for the usage counts (REQ_UI_275).
//!
//! A front end runs its calls inside [`with_origin`]. The origin is kept per thread, and
//! `EngineHandle` carries it to the commit thread with each command, so commands that a command
//! runs itself keep the origin of the outer one.

use std::cell::Cell;

/// The front end a command call came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// Menus, shortcuts, tools and panels, and every caller that names no origin.
    #[default]
    Gui,
    Tl,
    Mcp,
    Agent,
}

thread_local! {
    static CURRENT: Cell<Option<Origin>> = const { Cell::new(None) };
}

/// The origin set on this thread, if any.
pub fn current() -> Option<Origin> {
    CURRENT.with(Cell::get)
}

/// Run `f` with `origin` set on this thread. An origin already set by an outer caller wins: the
/// tl lines the agent writes count as the agent's.
pub fn with_origin<T>(origin: Origin, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<Origin>);
    impl Drop for Restore {
        fn drop(&mut self) {
            CURRENT.with(|c| c.set(self.0));
        }
    }
    let _restore = Restore(current());
    CURRENT.with(|c| c.set(Some(c.get().unwrap_or(origin))));
    f()
}

/// [`with_origin`] when an origin is known, `f` as it is otherwise.
pub(crate) fn with_carried<T>(origin: Option<Origin>, f: impl FnOnce() -> T) -> T {
    match origin {
        Some(o) => with_origin(o, f),
        None => f(),
    }
}
