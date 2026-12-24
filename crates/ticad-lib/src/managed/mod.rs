//! Managed libraries (ARCH_LIB_006): libraries with versioned items, check-out and check-in.
//!
//! A managed library is still a [`Library`], so code that lists, loads or places items needs no
//! change. [`ManagedLibrary`] is the protocol an implementation follows. It assumes no particular
//! server or service.
//!
//! # Protocol
//!
//! An item has a name, a history of revisions numbered from 1, at most one lock and at most one
//! lifecycle state. Revisions are never changed or removed.
//!
//! 1. [`ManagedLibrary::checkout`] locks the item for the calling user and gives a working copy of
//!    the newest revision. While one user holds the lock, nobody else can check the item out or
//!    change it.
//! 2. [`Library::save`] replaces the working copy. It is refused without the lock. Saving a name
//!    the library does not have creates the item, checked out by the caller.
//! 3. [`ManagedLibrary::checkin`] records the working copy as a new revision and releases the
//!    lock. [`ManagedLibrary::undo_checkout`] releases it and discards the working copy.
//! 4. [`ManagedLibrary::publish`] makes sure the recorded revisions are visible to the other users
//!    of the library. An implementation whose check-in already does that has nothing more to do.
//!
//! [`Library::load`] gives the lock holder the working copy and everyone else the newest revision.
//! A refused change is [`LibError::ReadOnly`], with a message that names the lock holder if there
//! is one.
//!
//! In a library table a managed library is a row of format [`MANAGED_FORMAT`] whose path is the
//! location the user configured (see [`managed_entry`]).

use crate::identity::RevisionSource;
use crate::library::{LibError, Library};
use crate::table::TableEntry;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};
use ticad_project::history::sha256_hex;

/// The format (`type`) of a library table row that names a managed library.
pub const MANAGED_FORMAT: &str = "managed";

/// A library table row for the managed library at `location`. The location is whatever the
/// implementation understands, such as a directory or an address; the table keeps it as written.
pub fn managed_entry(nickname: impl Into<String>, location: impl Into<String>) -> TableEntry {
    let mut entry = TableEntry::new(nickname, location);
    entry.format = MANAGED_FORMAT.to_owned();
    entry
}

/// The configured location of a managed library row, with `${VAR}` references unexpanded. `None`
/// for a row of any other format.
pub fn managed_location(entry: &TableEntry) -> Option<&str> {
    entry.format.eq_ignore_ascii_case(MANAGED_FORMAT).then_some(entry.path.as_str())
}

/// One immutable revision of an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemRevision {
    /// The implementation's identifier of the revision, unique within the library.
    pub id: String,
    /// The position in the item's history, from 1.
    pub number: u32,
    pub author: String,
    /// When it was checked in, in seconds since the Unix epoch (UTC).
    pub date: u64,
    pub message: String,
    /// `sha256:` and the hex digest of the item's content.
    pub content_hash: String,
}

/// A lifecycle state. The names are defined by the library's users; none is built in.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LifecycleState(pub String);

/// Who a permission is granted to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Principal {
    User(String),
    Role(String),
}

/// What a permission allows. Each level includes the ones before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Access {
    Read,
    Write,
    Owner,
}

/// One grant of access to a library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Permission {
    pub principal: Principal,
    pub access: Access,
}

/// The edit lock of a checked-out item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lock {
    pub holder: String,
    /// When it was taken, in seconds since the Unix epoch (UTC).
    pub since: u64,
}

/// One place an item is used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Usage {
    /// The component, footprint or board that uses the item.
    pub used_by: String,
    /// The revision number of the item it uses, if it names one.
    pub revision: Option<u32>,
}

/// A library of items of kind `T` with revisions, check-out and check-in. See the module
/// documentation for the protocol. A method given a name the library does not have returns
/// [`LibError::NotFound`].
pub trait ManagedLibrary<T>: Library<T> {
    /// The item's history, oldest first.
    fn revisions(&self, item: &str) -> Result<Vec<ItemRevision>, LibError>;
    /// Lock the item and return the working copy. Checking out again keeps the working copy.
    fn checkout(&self, item: &str) -> Result<T, LibError>;
    /// Record the working copy as a new revision and release the lock.
    fn checkin(&self, item: &str, message: &str) -> Result<ItemRevision, LibError>;
    /// Release the lock and discard the working copy. A never checked-in item is removed.
    fn undo_checkout(&self, item: &str) -> Result<(), LibError>;
    /// Make the item's revisions visible to other users and return the newest. An item with no
    /// revision is refused.
    fn publish(&self, item: &str) -> Result<ItemRevision, LibError>;
    /// The item's lifecycle state, if it has been given one.
    fn lifecycle(&self, item: &str) -> Result<Option<LifecycleState>, LibError>;
    fn set_lifecycle(&self, item: &str, state: LifecycleState) -> Result<(), LibError>;
    /// Where the item is used, as far as the library knows.
    fn where_used(&self, item: &str) -> Result<Vec<Usage>, LibError>;
    /// The library's access grants. Empty when the library restricts nothing.
    fn permissions(&self) -> Result<Vec<Permission>, LibError>;
    /// The item's lock, if it is checked out.
    fn lock_state(&self, item: &str) -> Result<Option<Lock>, LibError>;
}

struct Item<T> {
    /// Each revision with its content.
    history: Vec<(ItemRevision, T)>,
    /// The lock and the working copy it protects.
    checked_out: Option<(Lock, T)>,
    lifecycle: Option<LifecycleState>,
}

/// A [`ManagedLibrary`] held in memory, for tests. [`InMemoryLibrary::client`] gives another
/// user's view of the same items. It records no uses and enforces no permissions.
pub struct InMemoryLibrary<T> {
    user: String,
    encode: fn(&T) -> Vec<u8>,
    items: Arc<Mutex<BTreeMap<String, Item<T>>>>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn not_found(item: &str) -> LibError {
    LibError::NotFound(item.to_owned())
}

impl<T: Clone> InMemoryLibrary<T> {
    /// An empty library used by `user`. `encode` gives the bytes of an item that its content hash
    /// is taken over.
    pub fn new(user: impl Into<String>, encode: fn(&T) -> Vec<u8>) -> Self {
        Self { user: user.into(), encode, items: Arc::default() }
    }

    /// The same library as `user` sees it.
    pub fn client(&self, user: impl Into<String>) -> Self {
        Self { user: user.into(), encode: self.encode, items: Arc::clone(&self.items) }
    }

    fn items(&self) -> MutexGuard<'_, BTreeMap<String, Item<T>>> {
        self.items.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn read<R>(&self, name: &str, f: impl FnOnce(&Item<T>) -> R) -> Result<R, LibError> {
        self.items().get(name).map(f).ok_or_else(|| not_found(name))
    }

    /// The working copy, if this user holds the item's lock.
    fn working<'a>(&self, item: &'a Item<T>) -> Option<&'a T> {
        item.checked_out.as_ref().filter(|(lock, _)| lock.holder == self.user).map(|(_, copy)| copy)
    }

    /// Refuse a change to an item that another user has checked out.
    fn not_locked_by_others(&self, name: &str, item: &Item<T>) -> Result<(), LibError> {
        match &item.checked_out {
            Some((lock, _)) if lock.holder != self.user => {
                Err(LibError::ReadOnly(format!("`{name}` is checked out by {}", lock.holder)))
            }
            _ => Ok(()),
        }
    }

    /// Refuse a change that needs the lock this user does not hold.
    fn locked_by_me(&self, name: &str, item: &Item<T>) -> Result<(), LibError> {
        self.not_locked_by_others(name, item)?;
        match item.checked_out {
            Some(_) => Ok(()),
            None => Err(LibError::ReadOnly(format!("`{name}` is not checked out"))),
        }
    }

    fn lock(&self) -> Lock {
        Lock { holder: self.user.clone(), since: now() }
    }
}

impl<T: Clone> Library<T> for InMemoryLibrary<T> {
    fn list(&self) -> Result<Vec<String>, LibError> {
        let items = self.items();
        Ok(items.iter().filter(|(_, i)| !i.history.is_empty() || self.working(i).is_some()).map(|(n, _)| n.clone()).collect())
    }

    fn load(&self, name: &str) -> Result<T, LibError> {
        let items = self.items();
        let item = items.get(name).ok_or_else(|| not_found(name))?;
        self.working(item).or_else(|| item.history.last().map(|(_, c)| c)).cloned().ok_or_else(|| not_found(name))
    }

    fn save(&self, name: &str, content: &T) -> Result<(), LibError> {
        if name.is_empty() {
            return Err(LibError::InvalidId(name.to_owned()));
        }
        let mut items = self.items();
        match items.get_mut(name) {
            Some(item) => {
                self.locked_by_me(name, item)?;
                if let Some((_, copy)) = &mut item.checked_out {
                    *copy = content.clone();
                }
            }
            None => {
                let item = Item { history: Vec::new(), checked_out: Some((self.lock(), content.clone())), lifecycle: None };
                items.insert(name.to_owned(), item);
            }
        }
        Ok(())
    }

    /// Only an item that was never checked in can be deleted: revisions are permanent.
    fn delete(&self, name: &str) -> Result<(), LibError> {
        let mut items = self.items();
        let item = items.get(name).ok_or_else(|| not_found(name))?;
        self.not_locked_by_others(name, item)?;
        if !item.history.is_empty() {
            return Err(LibError::ReadOnly(format!("`{name}` has revisions, which are permanent")));
        }
        items.remove(name);
        Ok(())
    }
}

impl<T: Clone> ManagedLibrary<T> for InMemoryLibrary<T> {
    fn revisions(&self, name: &str) -> Result<Vec<ItemRevision>, LibError> {
        self.read(name, |i| i.history.iter().map(|(r, _)| r.clone()).collect())
    }

    fn checkout(&self, name: &str) -> Result<T, LibError> {
        let mut items = self.items();
        let item = items.get_mut(name).ok_or_else(|| not_found(name))?;
        self.not_locked_by_others(name, item)?;
        if let Some((_, copy)) = &item.checked_out {
            return Ok(copy.clone());
        }
        let latest = item.history.last().map(|(_, c)| c.clone()).ok_or_else(|| not_found(name))?;
        item.checked_out = Some((self.lock(), latest.clone()));
        Ok(latest)
    }

    fn checkin(&self, name: &str, message: &str) -> Result<ItemRevision, LibError> {
        let mut items = self.items();
        let item = items.get_mut(name).ok_or_else(|| not_found(name))?;
        self.locked_by_me(name, item)?;
        let (_, content) = item.checked_out.take().ok_or_else(|| not_found(name))?;
        let number = item.history.len() as u32 + 1;
        let revision = ItemRevision {
            id: format!("{name}@{number}"),
            number,
            author: self.user.clone(),
            date: now(),
            message: message.to_owned(),
            content_hash: format!("sha256:{}", sha256_hex(&(self.encode)(&content))),
        };
        item.history.push((revision.clone(), content));
        Ok(revision)
    }

    fn undo_checkout(&self, name: &str) -> Result<(), LibError> {
        let mut items = self.items();
        let item = items.get_mut(name).ok_or_else(|| not_found(name))?;
        self.locked_by_me(name, item)?;
        item.checked_out = None;
        if item.history.is_empty() {
            items.remove(name);
        }
        Ok(())
    }

    /// Check-in is already visible to every client, so this only reports the newest revision.
    fn publish(&self, name: &str) -> Result<ItemRevision, LibError> {
        self.read(name, |i| i.history.last().map(|(r, _)| r.clone()))?
            .ok_or_else(|| LibError::ReadOnly(format!("`{name}` has no revision to publish")))
    }

    fn lifecycle(&self, name: &str) -> Result<Option<LifecycleState>, LibError> {
        self.read(name, |i| i.lifecycle.clone())
    }

    fn set_lifecycle(&self, name: &str, state: LifecycleState) -> Result<(), LibError> {
        let mut items = self.items();
        let item = items.get_mut(name).ok_or_else(|| not_found(name))?;
        self.not_locked_by_others(name, item)?;
        item.lifecycle = Some(state);
        Ok(())
    }

    fn where_used(&self, name: &str) -> Result<Vec<Usage>, LibError> {
        self.read(name, |_| Vec::new())
    }

    fn permissions(&self) -> Result<Vec<Permission>, LibError> {
        Ok(Vec::new())
    }

    fn lock_state(&self, name: &str) -> Result<Option<Lock>, LibError> {
        self.read(name, |i| i.checked_out.as_ref().map(|(lock, _)| lock.clone()))
    }
}

/// The newest revision number, which is what [`Library::load`] gives. `None` while this user has
/// the item checked out, because then `load` gives the working copy, which is no revision.
impl<T: Clone> RevisionSource for InMemoryLibrary<T> {
    fn revision(&self, name: &str) -> Option<String> {
        let items = self.items();
        let item = items.get(name)?;
        if self.working(item).is_some() {
            return None;
        }
        item.history.last().map(|(r, _)| r.number.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table::{LibTable, Resolver, TableError};
    use ticad_project::PathVars;

    #[allow(clippy::ptr_arg)] // the signature InMemoryLibrary<String> takes
    fn bytes(s: &String) -> Vec<u8> {
        s.clone().into_bytes()
    }

    fn read_only<R: std::fmt::Debug>(r: Result<R, LibError>) -> String {
        match r {
            Err(LibError::ReadOnly(m)) => m,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn managed_trait_in_memory_checkout_checkin_creates_revision() {
        let ann = InMemoryLibrary::new("ann", bytes);
        let bob = ann.client("bob");
        ann.save("R_0603", &"one".to_owned()).unwrap();
        assert!(bob.list().unwrap().is_empty(), "a new item is private until checked in");
        assert!(matches!(bob.load("R_0603"), Err(LibError::NotFound(_))));
        assert!(read_only(ann.publish("R_0603")).contains("no revision"));
        assert!(read_only(bob.checkout("R_0603")).contains("ann"));
        let before = now();
        assert!(ann.lock_state("R_0603").unwrap().unwrap().since <= before);
        let first = ann.checkin("R_0603", "add").unwrap();
        assert_eq!((first.number, first.author.as_str(), first.message.as_str()), (1, "ann", "add"));
        assert!((before..=now()).contains(&first.date));
        assert_eq!(first.content_hash, format!("sha256:{}", sha256_hex(b"one")));
        assert_eq!(bob.list().unwrap(), ["R_0603"]);
        assert_eq!(ann.lock_state("R_0603").unwrap(), None);
        assert!(read_only(ann.save("R_0603", &"x".to_owned())).contains("not checked out"));
        assert!(read_only(ann.checkin("R_0603", "nothing")).contains("not checked out"));

        assert_eq!(bob.checkout("R_0603").unwrap(), "one");
        assert_eq!(ann.lock_state("R_0603").unwrap().unwrap().holder, "bob");
        assert!(read_only(ann.checkout("R_0603")).contains("bob"));
        assert!(read_only(ann.save("R_0603", &"x".to_owned())).contains("bob"));
        assert!(read_only(ann.checkin("R_0603", "steal")).contains("bob"));
        assert!(read_only(ann.undo_checkout("R_0603")).contains("bob"));
        assert!(read_only(ann.delete("R_0603")).contains("bob"));
        bob.save("R_0603", &"two".to_owned()).unwrap();
        assert_eq!(bob.checkout("R_0603").unwrap(), "two", "checking out again keeps the working copy");
        assert_eq!((bob.load("R_0603").unwrap(), bob.revision("R_0603")), ("two".to_owned(), None));
        assert_eq!((ann.load("R_0603").unwrap(), ann.revision("R_0603")), ("one".to_owned(), Some("1".to_owned())));

        let second = bob.checkin("R_0603", "widen").unwrap();
        assert_eq!(second.number, 2);
        assert_ne!(second.id, first.id);
        assert_ne!(second.content_hash, first.content_hash);
        assert_eq!(ann.revisions("R_0603").unwrap(), [first, second.clone()]);
        assert_eq!(ann.publish("R_0603").unwrap(), second);
        assert_eq!(ann.load("R_0603").unwrap(), "two");
        assert_eq!(ann.lock_state("R_0603").unwrap(), None);
        assert!(read_only(ann.delete("R_0603")).contains("permanent"));
    }

    #[test]
    fn managed_undo_checkout_discards_working_copy() {
        let lib = InMemoryLibrary::new("ann", bytes);
        lib.save("kept", &"one".to_owned()).unwrap();
        lib.checkin("kept", "add").unwrap();
        lib.checkout("kept").unwrap();
        lib.save("kept", &"draft".to_owned()).unwrap();
        lib.undo_checkout("kept").unwrap();
        assert_eq!(lib.load("kept").unwrap(), "one");
        assert_eq!(lib.revisions("kept").unwrap().len(), 1);
        lib.save("new", &"draft".to_owned()).unwrap();
        lib.undo_checkout("new").unwrap();
        assert!(matches!(lib.revisions("new"), Err(LibError::NotFound(_))));
        lib.save("dropped", &"draft".to_owned()).unwrap();
        lib.delete("dropped").unwrap();
        assert!(matches!(lib.lock_state("dropped"), Err(LibError::NotFound(_))));
        assert!(matches!(lib.save("", &String::new()), Err(LibError::InvalidId(_))));
    }

    #[test]
    fn managed_lifecycle_state_is_kept_per_item() {
        let lib = InMemoryLibrary::new("ann", bytes);
        lib.save("a", &String::new()).unwrap();
        lib.save("other", &String::new()).unwrap();
        assert_eq!(lib.lifecycle("a").unwrap(), None);
        lib.set_lifecycle("a", LifecycleState("released".to_owned())).unwrap();
        assert_eq!(lib.lifecycle("a").unwrap(), Some(LifecycleState("released".to_owned())));
        assert_eq!(lib.lifecycle("other").unwrap(), None);
        assert!(read_only(lib.client("bob").set_lifecycle("a", LifecycleState("obsolete".to_owned()))).contains("ann"));
        assert!(matches!(lib.lifecycle("b"), Err(LibError::NotFound(_))));
    }

    #[test]
    fn managed_library_table_entry_round_trips() {
        let location = "${LIBS}/shared library";
        let mut table = LibTable::new();
        table.add(managed_entry("Shared", location)).unwrap();
        table.add(TableEntry::new("Plain", "plain.pretty")).unwrap();
        let text = table.to_text();
        let read = LibTable::parse(&text).unwrap();
        assert_eq!(read.entries(), table.entries());
        assert_eq!(read.to_text(), text);
        assert_eq!(managed_location(read.get("Shared").unwrap()), Some(location));
        assert_eq!(managed_location(read.get("Plain").unwrap()), None);
        // It is no `.pretty` directory, so it must not be opened as one.
        let resolver = Resolver::new(LibTable::new(), read, PathVars::default());
        assert!(matches!(resolver.library_dir("Shared"), Err(TableError::UnsupportedFormat { .. })));
    }
}
