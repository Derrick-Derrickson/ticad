//! The settings a job step generates with (REQ_OUT_163, ARCH_OUT_009), in three layers, each
//! replacing the keys it names: the settings stored with the board (the `[[output]]` entry of the
//! step's generator in `ticad.toml`), the job's overrides, and the step's own `params`.
//!
//! ```toml
//! [overrides.gerber]      # every gerber step of this job
//! decimal_digits = 5
//!
//! [[step]]
//! generator = "gerber"
//! params = { units = "inch" }
//! ```
//!
//! The board's settings are only read: a job never writes `ticad.toml` or the board.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use toml_edit::{DocumentMut, InlineTable, Item, Table, TableLike};

use crate::job::{Job, JobError, JobSchemas, JobStep, check_value, edit_value, plain_table, put, rules_of};

const OVERRIDES_KEY: &str = "overrides";
const VARIANT_KEY: &str = "variant";

/// The output settings stored with the board: the `[[output]]` entries of each generator, in the
/// order of their file.
pub type BoardSettings = BTreeMap<String, Vec<toml::Table>>;

/// The layer a setting's value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingOrigin {
    Board,
    Job,
    Step,
}

impl SettingOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            SettingOrigin::Board => "board",
            SettingOrigin::Job => "job",
            SettingOrigin::Step => "step",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EffectiveSetting {
    pub value: toml::Value,
    pub origin: SettingOrigin,
}

/// The settings a step's generator is given, by name.
pub type EffectiveSettings = BTreeMap<String, EffectiveSetting>;

/// `overrides`, if there is one, holds one table for each generator.
pub(crate) fn check_overrides(doc: &DocumentMut) -> Result<(), &'static str> {
    let fits = doc
        .get(OVERRIDES_KEY)
        .is_none_or(|all| all.as_table_like().is_some_and(|t| t.iter().all(|(_, own)| own.as_table_like().is_some())));
    if fits { Ok(()) } else { Err("write the job's settings as [overrides.<generator>] tables") }
}

/// The `[[output]]` entry of `generator` to use: the one with the given `name`, else the only one,
/// else the only one without a name.
fn board_entry<'a>(generator: &str, entries: &'a [toml::Table], name: Option<&toml::Value>) -> Result<Option<&'a toml::Table>, JobError> {
    let only = |wanted: &dyn Fn(&toml::Table) -> bool| {
        let mut found = entries.iter().filter(|e| wanted(e));
        found.next().filter(|_| found.next().is_none())
    };
    if entries.is_empty() {
        return Ok(None);
    }
    name.and_then(|n| only(&|e| e.get("name") == Some(n)))
        .or_else(|| only(&|_| true))
        .or_else(|| only(&|e| !e.contains_key("name")))
        .map(Some)
        .ok_or_else(|| {
            JobError::Param(format!(
                "ticad.toml has {} [[output]] entries for `{generator}`: give them different `name`s and set `name` to the one to use, or keep one",
                entries.len()
            ))
        })
}

/// The settings `generator` runs with: its `[[output]]` entry among the board's settings, replaced
/// key by key by `job` and then by `own`. The entry is chosen by the `name` of `own`, else of `job`.
pub fn layer_settings(generator: &str, board: &BoardSettings, job: &toml::Table, own: &toml::Table) -> Result<EffectiveSettings, JobError> {
    let name = own.get("name").or_else(|| job.get("name"));
    let entries = board.get(generator).map_or(&[][..], Vec::as_slice);
    let stored = board_entry(generator, entries, name)?;
    let mut out = EffectiveSettings::new();
    let layers = [(stored, SettingOrigin::Board), (Some(job), SettingOrigin::Job), (Some(own), SettingOrigin::Step)];
    for (table, origin) in layers {
        for (key, value) in table.into_iter().flatten() {
            out.insert(key.clone(), EffectiveSetting { value: value.clone(), origin });
        }
    }
    Ok(out)
}

impl Job {
    /// The job's own settings for every step of `generator`.
    pub fn overrides(&self, generator: &str) -> toml::Table {
        self.doc
            .get(OVERRIDES_KEY)
            .and_then(Item::as_table_like)
            .and_then(|all| all.get(generator))
            .and_then(Item::as_table_like)
            .map(plain_table)
            .unwrap_or_default()
    }

    /// Set one job-level setting of `generator`, or with `None` remove it.
    pub fn set_override(&mut self, generator: &str, key: &str, value: Option<toml::Value>, schemas: &dyn JobSchemas) -> Result<(), JobError> {
        let absent = || JobError::Param(format!("the job has no setting `{key}` for generator `{generator}`"));
        match value {
            Some(v) => {
                check_value(&rules_of(schemas, generator)?, generator, key, &v)?;
                let v = edit_value(&v)?;
                let all = self.doc.entry(OVERRIDES_KEY).or_insert_with(|| {
                    let mut t = Table::new();
                    t.set_implicit(true);
                    Item::Table(t)
                });
                let inline = all.is_inline_table();
                let own = all.as_table_like_mut().ok_or_else(absent)?.entry(generator).or_insert_with(|| {
                    if inline {
                        Item::Value(InlineTable::new().into())
                    } else {
                        let mut t = Table::new();
                        t.decor_mut().set_prefix("\n");
                        Item::Table(t)
                    }
                });
                put(own.as_table_like_mut().ok_or_else(absent)?, key, v);
            }
            None => {
                let all = self.doc.get_mut(OVERRIDES_KEY).and_then(Item::as_table_like_mut).ok_or_else(absent)?;
                let own: &mut dyn TableLike = all.get_mut(generator).and_then(Item::as_table_like_mut).ok_or_else(absent)?;
                own.remove(key).ok_or_else(absent)?;
                if own.is_empty() {
                    all.remove(generator);
                }
                if all.is_empty() {
                    self.doc.remove(OVERRIDES_KEY);
                }
            }
        }
        self.changed();
        Ok(())
    }

    /// Step `n`, counted from 1.
    fn step(&self, n: usize) -> Result<JobStep, JobError> {
        let mut steps = self.steps();
        let len = steps.len();
        if (1..=len).contains(&n) { Ok(steps.swap_remove(n - 1)) } else { Err(JobError::NoStep(n, len)) }
    }

    /// Step `n` with the job's overrides below its own parameters: what a board it is brought to
    /// must have, beside what that board's settings hold.
    pub fn step_with_overrides(&self, n: usize) -> Result<JobStep, JobError> {
        let mut step = self.step(n)?;
        for (key, value) in self.overrides(&step.generator) {
            if key != VARIANT_KEY || step.variant.is_none() {
                step.params.entry(key).or_insert(value);
            }
        }
        Ok(step)
    }

    /// What step `n` generates with: the board's settings, replaced key by key by the job's
    /// overrides and then by the step's parameters. A step with its own variant takes no
    /// `variant` setting from the layers below.
    pub fn effective_settings(&self, n: usize, board: &BoardSettings) -> Result<EffectiveSettings, JobError> {
        let step = self.step(n)?;
        if step.variant.is_some() && step.params.contains_key(VARIANT_KEY) {
            return Err(JobError::Param("give the variant as the step's variant, not as a parameter".into()));
        }
        let mut out = layer_settings(&step.generator, board, &self.overrides(&step.generator), &step.params)?;
        if step.variant.is_some() {
            out.remove(VARIANT_KEY);
        }
        Ok(out)
    }

    /// The effective settings of step `n` as text, one line for each setting of its generator with
    /// where the value comes from, and `default` for one no layer sets. `active_variant` is the
    /// board's.
    pub fn explain(&self, n: usize, board: &BoardSettings, schemas: &dyn JobSchemas, active_variant: Option<&str>) -> Result<String, JobError> {
        let step = self.step(n)?;
        let settings = self.effective_settings(n, board)?;
        let rules = schemas.rules(&step.generator);
        let mut out = format!("step {n} of output job `{}`: {}, source {}", self.name(), step.generator, step.source.as_str());
        if !self.enabled(n) {
            out.push_str(", disabled");
        }
        match &step.variant {
            Some(v) => _ = write!(out, "\nvariant = {v} (step)"),
            None if settings.contains_key(VARIANT_KEY) => {}
            None => _ = write!(out, "\nvariant = {} (board)", active_variant.unwrap_or("base")),
        }
        if rules.is_none() {
            let _ = write!(out, "\nthere is no generator `{}` in this project", step.generator);
        }
        let known: BTreeSet<&str> = rules.iter().flatten().map(|r| r.name.as_str()).collect();
        let keys: BTreeSet<&str> = known.iter().copied().chain(settings.keys().map(String::as_str)).collect();
        for key in keys {
            match settings.get(key) {
                Some(s) => {
                    let unknown = if rules.is_some() && !known.contains(key) { ", unknown setting" } else { "" };
                    let _ = write!(out, "\n{key} = {} ({}{unknown})", s.value, s.origin.as_str());
                }
                // The variant has its own line above.
                None if key == VARIANT_KEY => {}
                None if rules.iter().flatten().any(|r| r.required && r.name == key) => _ = write!(out, "\n{key}: not set (required)"),
                None => _ = write!(out, "\n{key}: default"),
            }
        }
        // A step's path is below the job's; its file name takes the place of the job's.
        for (key, stacked) in [("output_path", true), ("file_name", false)] {
            let own = self.text_at(Some(n), key).filter(|t| !t.is_empty());
            let job = self.text_at(None, key).filter(|t| !t.is_empty() && (stacked || own.is_none()));
            for (text, origin) in [(job, SettingOrigin::Job), (own, SettingOrigin::Step)] {
                if let Some(text) = text {
                    let _ = write!(out, "\n{key} = {} ({})", toml::Value::String(text), origin.as_str());
                }
            }
        }
        Ok(out)
    }
}
