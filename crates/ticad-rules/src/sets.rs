//! Named rule sets (REQ_RUL_010): a set is a named group of rule values that the user assigns to
//! any number of nets or net classes. Assignment is by reference: the resolver reads the set by
//! name at lookup time, so one edit of the set changes the value for every assignee. A set in use
//! cannot be deleted; the refusal lists the assignees. Sets are stored with the design settings
//! as the `rule_sets` array of the project JSON (see [`RuleSets::to_json`]).

use serde_json::{json, Map, Value};
use ticad_model::{mm_f64, to_mm, Nm};
use std::collections::BTreeMap;

/// The rule values a set can carry. `None` means the set does not set that value, so the
/// resolver falls through to the next assignment or to the net class.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SetValues {
    pub clearance: Option<Nm>,
    pub track_width: Option<Nm>,
    pub via_diameter: Option<Nm>,
    pub via_drill: Option<Nm>,
}

/// One value a set can supply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Param {
    Clearance,
    TrackWidth,
    ViaDiameter,
    ViaDrill,
}

impl SetValues {
    pub fn get(&self, p: Param) -> Option<Nm> {
        match p {
            Param::Clearance => self.clearance,
            Param::TrackWidth => self.track_width,
            Param::ViaDiameter => self.via_diameter,
            Param::ViaDrill => self.via_drill,
        }
    }
}

/// Something a set can be assigned to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Assignee {
    Net(String),
    Class(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct NamedSet {
    pub name: String,
    pub values: SetValues,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SetError {
    /// No set with this name.
    Unknown(String),
    /// A set with this name already exists.
    Duplicate(String),
    /// The set is assigned to these nets and classes (nets first, each in name order); it was
    /// not deleted.
    InUse(Vec<Assignee>),
    /// The stored JSON does not describe a rule set.
    Format(String),
}

/// The named rule sets of a design and their assignments. Each assignee holds at most one set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuleSets {
    sets: Vec<NamedSet>,
    /// net name -> set name
    nets: BTreeMap<String, String>,
    /// net class name -> set name
    classes: BTreeMap<String, String>,
}

impl RuleSets {
    /// The sets, in creation order.
    pub fn sets(&self) -> &[NamedSet] {
        &self.sets
    }

    pub fn get(&self, name: &str) -> Option<&NamedSet> {
        self.sets.iter().find(|s| s.name == name)
    }

    pub fn add(&mut self, name: &str, values: SetValues) -> Result<(), SetError> {
        if self.get(name).is_some() {
            return Err(SetError::Duplicate(name.to_owned()));
        }
        self.sets.push(NamedSet { name: name.to_owned(), values });
        Ok(())
    }

    /// Change the values of a set; every assignee sees the change.
    pub fn edit(&mut self, name: &str, f: impl FnOnce(&mut SetValues)) -> Result<(), SetError> {
        let s = self.sets.iter_mut().find(|s| s.name == name).ok_or_else(|| SetError::Unknown(name.to_owned()))?;
        f(&mut s.values);
        Ok(())
    }

    /// Assign a set to a net or a net class, replacing that assignee's previous set.
    pub fn assign(&mut self, who: Assignee, set: &str) -> Result<(), SetError> {
        if self.get(set).is_none() {
            return Err(SetError::Unknown(set.to_owned()));
        }
        match who {
            Assignee::Net(n) => self.nets.insert(n, set.to_owned()),
            Assignee::Class(c) => self.classes.insert(c, set.to_owned()),
        };
        Ok(())
    }

    pub fn unassign(&mut self, who: &Assignee) {
        match who {
            Assignee::Net(n) => self.nets.remove(n),
            Assignee::Class(c) => self.classes.remove(c),
        };
    }

    /// Every net and class assigned to the set: nets first, each in name order.
    pub fn assignees(&self, set: &str) -> Vec<Assignee> {
        let nets = self.nets.iter().filter(|(_, s)| *s == set).map(|(n, _)| Assignee::Net(n.clone()));
        let classes = self.classes.iter().filter(|(_, s)| *s == set).map(|(c, _)| Assignee::Class(c.clone()));
        nets.chain(classes).collect()
    }

    /// Delete a set. Refused with the list of assignees while any net or class uses it.
    pub fn remove(&mut self, name: &str) -> Result<NamedSet, SetError> {
        let in_use = self.assignees(name);
        if !in_use.is_empty() {
            return Err(SetError::InUse(in_use));
        }
        let i = self.sets.iter().position(|s| s.name == name).ok_or_else(|| SetError::Unknown(name.to_owned()))?;
        Ok(self.sets.remove(i))
    }

    /// The value `p` a net gets from rule sets: the net's own set first, then the classes in the
    /// order given (best first). The first assignment whose set sets `p` wins; `None` when none does.
    pub fn value(&self, net: &str, classes: &[&str], p: Param) -> Option<Nm> {
        let own = self.nets.get(net).map(String::as_str);
        let by_class = classes.iter().filter_map(|c| self.classes.get(*c).map(String::as_str));
        own.into_iter().chain(by_class).find_map(|set| self.get(set).and_then(|s| s.values.get(p)))
    }

    /// The sets a board stores (see `ticad_model::rule_sets`); none when the text is empty or not
    /// a rule-set document.
    pub fn of_board(b: &ticad_model::Board) -> RuleSets {
        serde_json::from_str::<Value>(&b.rule_sets).ok().and_then(|v| RuleSets::from_json(&v).ok()).unwrap_or_default()
    }

    /// The text a board stores for these sets: empty when there are none.
    pub fn to_text(&self) -> String {
        if self.sets.is_empty() {
            String::new()
        } else {
            self.to_json().to_string()
        }
    }

    /// The `rule_sets` array of the design settings: each set with its values in mm and the
    /// nets and classes that use it.
    pub fn to_json(&self) -> Value {
        let sets: Vec<Value> = self
            .sets
            .iter()
            .map(|s| {
                let mut o = Map::new();
                o.insert("name".into(), json!(s.name));
                let v = &s.values;
                for (key, val) in [("clearance", v.clearance), ("track_width", v.track_width), ("via_diameter", v.via_diameter), ("via_drill", v.via_drill)] {
                    if let Some(nm) = val {
                        o.insert(key.into(), json!(to_mm(nm)));
                    }
                }
                let assignees = self.assignees(&s.name);
                let nets: Vec<&str> = assignees.iter().filter_map(|a| if let Assignee::Net(n) = a { Some(n.as_str()) } else { None }).collect();
                let classes: Vec<&str> = assignees.iter().filter_map(|a| if let Assignee::Class(c) = a { Some(c.as_str()) } else { None }).collect();
                o.insert("nets".into(), json!(nets));
                o.insert("netclasses".into(), json!(classes));
                Value::Object(o)
            })
            .collect();
        json!({ "rule_sets": sets })
    }

    /// Read the `rule_sets` array written by [`RuleSets::to_json`]. A missing key reads as no sets.
    pub fn from_json(v: &Value) -> Result<RuleSets, SetError> {
        let mut out = RuleSets::default();
        let Some(list) = v.get("rule_sets") else {
            return Ok(out);
        };
        let list = list.as_array().ok_or_else(|| SetError::Format("rule_sets is not an array".into()))?;
        for item in list {
            let name = item.get("name").and_then(Value::as_str).ok_or_else(|| SetError::Format("rule set without a name".into()))?;
            let mm = |key: &str| -> Result<Option<Nm>, SetError> {
                match item.get(key) {
                    None => Ok(None),
                    Some(x) => x.as_f64().map(|f| Some(mm_f64(f))).ok_or_else(|| SetError::Format(format!("{name}: {key} is not a number"))),
                }
            };
            let values = SetValues {
                clearance: mm("clearance")?,
                track_width: mm("track_width")?,
                via_diameter: mm("via_diameter")?,
                via_drill: mm("via_drill")?,
            };
            out.add(name, values)?;
            for (key, is_net) in [("nets", true), ("netclasses", false)] {
                for x in item.get(key).and_then(Value::as_array).into_iter().flatten() {
                    let s = x.as_str().ok_or_else(|| SetError::Format(format!("{name}: {key} entry is not a string")))?;
                    let who = if is_net { Assignee::Net(s.to_owned()) } else { Assignee::Class(s.to_owned()) };
                    out.assign(who, name)?;
                }
            }
        }
        Ok(out)
    }
}
