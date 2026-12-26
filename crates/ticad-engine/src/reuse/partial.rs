//! The reply of a reuse command whose mapping is incomplete: one line per target set, which the
//! GUI's mapping dialog reads and tl and MCP callers answer with `map=` (REQ_BRD_169).

use super::Mapping;

/// The start of a partial-mapping line in a reply.
const PREFIX: &str = "reuse-mapping ";

/// One source circuit against one set of target candidates, with the pairs made so far.
/// Components are named by reference, or by UUID where references repeat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartialMapping {
    pub source: Vec<String>,
    pub candidates: Vec<String>,
    /// The pairs in the form of the `map=` parameter, `R1:R101,...`.
    pub map: String,
}

impl PartialMapping {
    pub fn of(mapping: &Mapping) -> PartialMapping {
        let owned = |names: Vec<&str>| names.into_iter().map(str::to_owned).collect();
        PartialMapping {
            source: owned(mapping.source_names()),
            candidates: owned(mapping.candidate_names()),
            map: mapping.to_text(),
        }
    }

    /// `reuse-mapping source=R1,R2 candidates=R101,R102 map=R1:R101`
    pub fn to_line(&self) -> String {
        format!("{PREFIX}source={} candidates={} map={}", self.source.join(","), self.candidates.join(","), self.map)
    }

    /// The partial mappings in the reply `text`, one for each line written by
    /// [`to_line`](PartialMapping::to_line). Other lines are ignored.
    pub fn from_reply(text: &str) -> Vec<PartialMapping> {
        let list = |s: &str| s.split(',').filter(|n| !n.is_empty()).map(str::to_owned).collect();
        text.lines()
            .filter_map(|line| {
                let rest = line.trim().strip_prefix(PREFIX)?.strip_prefix("source=")?;
                let (source, rest) = rest.split_once(" candidates=")?;
                let (candidates, map) = rest.split_once(" map=")?;
                Some(PartialMapping { source: list(source), candidates: list(candidates), map: map.to_owned() })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_reads_back() {
        let p = PartialMapping {
            source: vec!["R1".into(), "R2".into()],
            candidates: vec!["R101".into()],
            map: String::new(),
        };
        let text = format!("2 components unmatched\n{}\ndone", p.to_line());
        assert_eq!(PartialMapping::from_reply(&text), vec![p]);
    }
}
