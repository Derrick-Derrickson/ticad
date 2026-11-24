//! Capability profiles (REQ_RUL_023, REQ_OUT_186, ARCH_RULE_003): a TOML file of named limits
//! (minimum track, space, drill, annular ring, mask web, maximum aspect ratio) that becomes
//! ordinary design rules. A profile is user data; ticad ships only a generic example.
//!
//! Each limit is one rule whose name is `profile:<profile name>:<limit>`, so the rule carries
//! its source. `apply_profile` replaces the rules of the same profile, so loading a profile
//! twice does not duplicate them.

use serde::Deserialize;
use ticad_model::*;

use crate::file::parse_len;
use crate::model::{LayerSel, LayerValues, MinOptMax, Rule, RuleKind, RuleSet, Severity};

/// Prefix of the name of every rule that came from a profile.
pub const SOURCE_PREFIX: &str = "profile:";
/// Aspect ratios are stored in thousandths in the nanometre field of a rule value.
pub const ASPECT_SCALE: f64 = 1000.0;

/// The limits of a profile. Absent limits give no rule.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Limits {
    pub min_track: Option<Nm>,
    pub min_space: Option<Nm>,
    pub min_drill: Option<Nm>,
    pub min_annular_ring: Option<Nm>,
    pub min_mask_web: Option<Nm>,
    /// Largest board thickness to drill diameter ratio.
    pub max_aspect_ratio: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: String,
    pub description: String,
    pub limits: Limits,
}

#[derive(Debug, PartialEq)]
pub struct ProfileError(pub String);

impl std::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ProfileError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProfile {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    limits: RawLimits,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawLimits {
    min_track: Option<String>,
    min_space: Option<String>,
    min_drill: Option<String>,
    min_annular_ring: Option<String>,
    min_mask_web: Option<String>,
    max_aspect_ratio: Option<f64>,
}

fn length(key: &str, s: &Option<String>) -> Result<Option<Nm>, ProfileError> {
    let Some(s) = s else { return Ok(None) };
    match parse_len(s) {
        Some(n) if n > 0 => Ok(Some(n)),
        _ => Err(ProfileError(format!("limit {key}: {s:?} is not a positive length"))),
    }
}

impl Profile {
    /// Parse a profile file. Unknown keys, a name that is empty or contains `:`, and lengths
    /// that are not positive are errors.
    pub fn parse(text: &str) -> Result<Profile, ProfileError> {
        let raw: RawProfile = toml::from_str(text).map_err(|e| ProfileError(e.to_string()))?;
        let ok_name = !raw.name.is_empty()
            && raw.name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if !ok_name {
            return Err(ProfileError(format!("profile name {:?} must be letters, digits, - _ or .", raw.name)));
        }
        let l = raw.limits;
        if let Some(r) = l.max_aspect_ratio {
            if !(r.is_finite() && r > 0.0) {
                return Err(ProfileError(format!("limit max_aspect_ratio: {r} is not positive")));
            }
        }
        Ok(Profile {
            name: raw.name,
            description: raw.description,
            limits: Limits {
                min_track: length("min_track", &l.min_track)?,
                min_space: length("min_space", &l.min_space)?,
                min_drill: length("min_drill", &l.min_drill)?,
                min_annular_ring: length("min_annular_ring", &l.min_annular_ring)?,
                min_mask_web: length("min_mask_web", &l.min_mask_web)?,
                max_aspect_ratio: l.max_aspect_ratio,
            },
        })
    }

    /// One ordinary rule per limit that is set, each named with the profile as its source.
    pub fn to_rules(&self) -> Vec<Rule> {
        let l = &self.limits;
        let min = |key: &'static str, kind: RuleKind, v: Option<Nm>| {
            v.map(|v| (key, kind, MinOptMax { min: Some(v), opt: None, max: None }))
        };
        let mut limits: Vec<(&'static str, RuleKind, MinOptMax)> = [
            min("min_track", RuleKind::TrackWidth, l.min_track),
            min("min_space", RuleKind::Clearance, l.min_space),
            min("min_drill", RuleKind::HoleSize, l.min_drill),
            min("min_annular_ring", RuleKind::AnnularWidth, l.min_annular_ring),
            min("min_mask_web", RuleKind::Other("mask_web".into()), l.min_mask_web),
        ]
        .into_iter()
        .flatten()
        .collect();
        if let Some(r) = l.max_aspect_ratio {
            let v = MinOptMax { min: None, opt: None, max: Some((r * ASPECT_SCALE).round() as Nm) };
            limits.push(("max_aspect_ratio", RuleKind::Other("aspect_ratio".into()), v));
        }
        limits
            .into_iter()
            .enumerate()
            .map(|(i, (key, kind, values))| Rule {
                name: format!("{SOURCE_PREFIX}{}:{key}", self.name),
                kind,
                condition: None,
                values: LayerValues(vec![(LayerSel::Any, values)]),
                severity: Severity::Error,
                enabled: true,
                priority: i,
            })
            .collect()
    }
}

/// The profile a rule came from, if it came from one.
pub fn source_of(rule: &Rule) -> Option<&str> {
    rule.name.strip_prefix(SOURCE_PREFIX)?.split(':').next()
}

/// Replace the rules of `profile` in `set` with the profile's current limits, as appended
/// rules after the existing ones (later rules win on a tie). Rules of other sources are kept.
pub fn apply_profile(set: &mut RuleSet, profile: &Profile) {
    set.0.retain(|r| source_of(r) != Some(profile.name.as_str()));
    let base = set.0.iter().map(|r| r.priority + 1).max().unwrap_or(0);
    for mut r in profile.to_rules() {
        r.priority = base;
        set.0.push(r);
    }
}
