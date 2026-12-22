//! The project revision identifier and revision history (REQ_OUT_175, ARCH_IO_002). They are
//! design data, held in the project file (`<name>.kicad_pro`) under `ticad.revision`, never in
//! user preferences. The text variables `${REVISION}`, `${REVISION_DATE}`, `${REVISION_AUTHOR}`
//! and `${REVISION_DESCRIPTION}` are read from here.

use serde_json::{Map, Value};

use crate::project::Project;

/// The top-level `.kicad_pro` key for settings only ticad has, and the revision's key under it.
const SECTION: &str = "ticad";
const KEY: &str = "revision";

/// One line of the revision history. The date is stored as written: nothing reads the clock.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RevisionEntry {
    pub revision: String,
    pub date: String,
    pub author: String,
    pub description: String,
}

/// The current revision identifier (free text) and the history, in the order entries were added.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RevisionInfo {
    pub revision: String,
    pub history: Vec<RevisionEntry>,
}

impl RevisionInfo {
    pub fn is_empty(&self) -> bool {
        self.revision.is_empty() && self.history.is_empty()
    }

    /// The history entry of the current revision (the latest added, if it has several). With no
    /// current revision set, the latest entry.
    pub fn current_entry(&self) -> Option<&RevisionEntry> {
        self.history.iter().rev().find(|e| self.revision.is_empty() || e.revision == self.revision)
    }

    /// The value of a revision variable (name without `${}`, any case), or None if this
    /// information does not define it.
    pub fn variable(&self, name: &str) -> Option<&str> {
        let field: fn(&RevisionEntry) -> &str = match name.to_ascii_uppercase().as_str() {
            "REVISION" => return Some(self.revision.as_str()).filter(|r| !r.is_empty()),
            "REVISION_DATE" => |e| &e.date,
            "REVISION_AUTHOR" => |e| &e.author,
            "REVISION_DESCRIPTION" => |e| &e.description,
            _ => return None,
        };
        self.current_entry().map(field)
    }

    /// The stored form, with a fixed key order.
    pub fn to_json(&self) -> Value {
        let history: Vec<Value> = self
            .history
            .iter()
            .map(|e| {
                serde_json::json!({
                    "revision": e.revision,
                    "date": e.date,
                    "author": e.author,
                    "description": e.description,
                })
            })
            .collect();
        serde_json::json!({ "current": self.revision, "history": history })
    }

    /// Read the stored form; anything absent or of the wrong type is empty.
    pub fn from_json(v: &Value) -> RevisionInfo {
        let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        let history = v
            .get("history")
            .and_then(Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .filter(|e| e.is_object())
                    .map(|e| RevisionEntry {
                        revision: text(e, "revision"),
                        date: text(e, "date"),
                        author: text(e, "author"),
                        description: text(e, "description"),
                    })
                    .collect()
            })
            .unwrap_or_default();
        RevisionInfo { revision: text(v, "current"), history }
    }

    /// Read from a `.kicad_pro` document.
    pub fn from_pro(doc: &Value) -> RevisionInfo {
        doc.get(SECTION).and_then(|s| s.get(KEY)).map(RevisionInfo::from_json).unwrap_or_default()
    }

    /// Put into a `.kicad_pro` document, keeping every other key. Empty information removes the
    /// entry. A document that is not an object is left alone.
    pub fn write_pro(&self, doc: &mut Value) {
        let Some(root) = doc.as_object_mut() else { return };
        if self.is_empty() {
            if let Some(section) = root.get_mut(SECTION).and_then(Value::as_object_mut) {
                section.shift_remove(KEY);
                if section.is_empty() {
                    root.shift_remove(SECTION);
                }
            }
            return;
        }
        let section = root.entry(SECTION).or_insert_with(|| Value::Object(Map::new()));
        if !section.is_object() {
            *section = Value::Object(Map::new());
        }
        section[KEY] = self.to_json();
    }
}

impl Project {
    /// The revision information stored in `.kicad_pro`.
    pub fn revision_info(&self) -> RevisionInfo {
        RevisionInfo::from_pro(self.pro())
    }

    /// Replace the stored revision information; [`Project::write`] saves it.
    pub fn set_revision_info(&mut self, info: &RevisionInfo) {
        if *info != self.revision_info() {
            info.write_pro(self.pro_mut());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(revision: &str, date: &str) -> RevisionEntry {
        RevisionEntry { revision: revision.into(), date: date.into(), ..RevisionEntry::default() }
    }

    #[test]
    fn pro_round_trip_keeps_other_keys() {
        let info = RevisionInfo { revision: "B2".into(), history: vec![entry("B2", "2026-03-09")] };
        let mut doc = serde_json::json!({ "meta": 1, "ticad": { "other": true } });
        info.write_pro(&mut doc);
        assert_eq!(RevisionInfo::from_pro(&doc), info);
        assert_eq!(doc["ticad"]["other"], true);
        RevisionInfo::default().write_pro(&mut doc);
        assert_eq!(doc, serde_json::json!({ "meta": 1, "ticad": { "other": true } }));
    }

    #[test]
    fn variables_follow_the_current_revision() {
        let mut info = RevisionInfo { revision: String::new(), history: vec![entry("A", "d1"), entry("B", "d2")] };
        assert_eq!(info.variable("REVISION"), None);
        assert_eq!(info.variable("REVISION_DATE"), Some("d2"));
        info.revision = "A".into();
        assert_eq!(info.variable("revision"), Some("A"));
        assert_eq!(info.variable("REVISION_DATE"), Some("d1"));
        info.revision = "C".into();
        assert_eq!(info.variable("REVISION_DATE"), None);
        assert_eq!(info.variable("TITLE"), None);
    }
}
