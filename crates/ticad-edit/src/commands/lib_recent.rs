//! `lib.pin` and `lib.unpin` (T3.092, REQ_LIB_075), and the noting of the footprints placed from a
//! library (REQ_LIB_076). Both lists are the user's, held by [`Registry::user_libraries`]; neither
//! is part of the board or its history.

use crate::params::{ParamSpec, ParamType};
use crate::prefs::{PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::registry::{CommandSpec, Registry};
use std::collections::HashSet;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_lib::{LibId, Resolver, UserLibraries, DEFAULT_RECENT_LIMIT};

/// Preference key for the length of the recently used footprints list.
pub const PREF_RECENT_FOOTPRINTS: &str = "library.recent_footprints";

/// The longest list the preference can ask for.
const MAX_RECENT_LIMIT: i64 = 1000;

/// Register the library preferences into a preference [`PrefSchema`].
pub fn register_lib_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_RECENT_FOOTPRINTS).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_RECENT_FOOTPRINTS,
            "Libraries",
            "Recently used footprints",
            "How many recently placed footprints the library browser lists (0 to 1000).",
            PrefValue::Int(DEFAULT_RECENT_LIMIT as i64),
        ));
    }
}

/// The length of the recent list the preferences ask for.
pub fn recent_limit(prefs: &PrefsHandle) -> usize {
    let n = prefs.get(PREF_RECENT_FOOTPRINTS).and_then(|v| v.as_int()).unwrap_or(DEFAULT_RECENT_LIMIT as i64);
    n.clamp(0, MAX_RECENT_LIMIT) as usize
}

/// The footprints of the open board, as `(uuid, library id)`.
fn footprints(e: &Engine) -> impl Iterator<Item = (&str, &str)> {
    e.board().ok().into_iter().flat_map(|b| b.footprints.iter().map(|f| (f.uuid.as_str(), f.lib_id.as_str())))
}

/// Run `place`, which puts footprints from libraries on the board, and note each one it added as
/// recently used. The list never makes a placement fail: a store that cannot be written is left.
pub(super) fn noting_placed<R>(user: &UserLibraries, prefs: &PrefsHandle, e: &mut Engine, place: impl FnOnce(&mut Engine) -> R) -> R {
    let before: HashSet<(String, String)> = footprints(e).map(|(u, l)| (u.to_owned(), l.to_owned())).collect();
    let result = place(e);
    let added: Vec<LibId> = footprints(e)
        .filter(|(u, l)| !before.contains(&((*u).to_owned(), (*l).to_owned())))
        .filter_map(|(_, l)| LibId::parse(l).ok())
        .collect();
    let _ = user.note_used_all(&added, recent_limit(prefs));
    result
}

fn pinned_reply(done: String, user: &UserLibraries) -> Reply {
    let pinned = user.pinned();
    let list = if pinned.is_empty() { "none".to_owned() } else { pinned.join(", ") };
    Reply::text(format!("{done}; pinned libraries: {list}"))
}

fn spec(id: &str, title: &str, description: &str, doc: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some("File/Library tables".into());
    s.keywords = id
        .split('.')
        .chain(title.split_whitespace())
        .chain(["library", "footprint", "favourite", "favorite"])
        .map(str::to_lowercase)
        .collect();
    s.params = vec![ParamSpec::required("library", ParamType::Text).doc(doc)];
    s.example = Some(format!("{id} Mine"));
    s
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let _ = reg.prefs().register_schema(register_lib_prefs);

    let user = reg.user_libraries();
    reg.register(
        spec(
            "lib.pin",
            "Pin Favourite Library",
            "Pin a footprint library as one of your favourites, listed first in the library browser and kept in your own settings rather than in the project.",
            "The nickname of a library in the project or global library table.",
        ),
        Box::new(move |e: &mut Engine, p: &Params| {
            let nick = p.str("library").unwrap_or_default();
            let (resolver, _) = Resolver::for_board(e.board_path().as_deref());
            if resolver.entry(nick).is_none() {
                return Reply::error(format!("unknown library `{nick}`: see lib.table_list"));
            }
            match user.pin(nick) {
                Ok(_) => pinned_reply(format!("pinned library `{nick}`"), &user),
                Err(e) => Reply::error(format!("lib.pin: {e}")),
            }
        }),
    )?;

    let user = reg.user_libraries();
    reg.register(
        spec(
            "lib.unpin",
            "Unpin Favourite Library",
            "Remove a library from your favourites, leaving the library and its table entry as they are.",
            "The nickname to unpin; it need not be in a library table any more.",
        ),
        Box::new(move |_: &mut Engine, p: &Params| {
            let nick = p.str("library").unwrap_or_default();
            match user.unpin(nick) {
                Ok(_) => pinned_reply(format!("unpinned library `{nick}`"), &user),
                Err(e) => Reply::error(format!("lib.unpin: {e}")),
            }
        }),
    )
}
