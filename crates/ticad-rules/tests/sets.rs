//! Named rule sets (REQ_RUL_010): assignment by reference, deletion guard, save and reload.

use ticad_model::Nm;
use ticad_rules::sets::{Assignee, Param, RuleSets, SetError, SetValues};

fn width(w: Nm) -> SetValues {
    SetValues { track_width: Some(w), ..Default::default() }
}

fn resolve(s: &RuleSets) -> [Option<Nm>; 3] {
    [
        s.value("VBUS", &[], Param::TrackWidth),
        s.value("/PWR", &["Power"], Param::TrackWidth),
        s.value("/M1", &["Motor"], Param::TrackWidth),
    ]
}

// req: REQ_RUL_010
#[test]
fn req_rul_010_editing_a_set_updates_every_assignee() {
    let mut s = RuleSets::default();
    s.add("HighCurrent", width(800_000)).unwrap();
    s.assign(Assignee::Class("Power".into()), "HighCurrent").unwrap();
    s.assign(Assignee::Class("Motor".into()), "HighCurrent").unwrap();
    s.assign(Assignee::Net("VBUS".into()), "HighCurrent").unwrap();
    assert_eq!(resolve(&s), [Some(800_000); 3]);
    // One edit of the set; every assignee resolves to the new value.
    s.edit("HighCurrent", |v| v.track_width = Some(1_200_000)).unwrap();
    assert_eq!(resolve(&s), [Some(1_200_000); 3]);
    // Save to the settings' JSON text and reload: the assignments and the value survive.
    let text = s.to_json().to_string();
    let reloaded = RuleSets::from_json(&serde_json::from_str(&text).unwrap()).unwrap();
    assert_eq!(reloaded, s);
    assert_eq!(resolve(&reloaded), [Some(1_200_000); 3]);
    assert_eq!(reloaded.assignees("HighCurrent").len(), 3);
}

// req: REQ_RUL_010
#[test]
fn req_rul_010_deleting_a_set_in_use_is_refused_with_assignees() {
    let mut s = RuleSets::default();
    s.add("HighCurrent", width(800_000)).unwrap();
    s.assign(Assignee::Class("Power".into()), "HighCurrent").unwrap();
    s.assign(Assignee::Net("VBUS".into()), "HighCurrent").unwrap();
    // Nets are listed before classes, each in name order.
    let in_use = vec![Assignee::Net("VBUS".into()), Assignee::Class("Power".into())];
    assert_eq!(s.remove("HighCurrent"), Err(SetError::InUse(in_use)));
    assert!(s.get("HighCurrent").is_some(), "a refused delete leaves the set in place");
    s.unassign(&Assignee::Net("VBUS".into()));
    s.unassign(&Assignee::Class("Power".into()));
    assert!(s.remove("HighCurrent").is_ok());
    assert!(s.get("HighCurrent").is_none());
}
