//! Layer stack symmetry command (T2.419, REQ_BRD_036).

use crate::commands::reply;
use crate::registry::{CommandSpec, Registry};
use ticad_engine::command::Params;
use ticad_engine::Engine;

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("stack.check_symmetry", "Check Stack Symmetry");
    s.description = "Check whether the layer stack is symmetric about its centre, listing each layer whose type, material or thickness differs from its mirror.".into();
    s.menu = Some("Setup/Layer stack".into());
    s.keywords = vec!["stack".into(), "check".into(), "symmetry".into(), "symmetric".into(), "mirror".into()];
    s.example = Some("stack.check_symmetry".into());
    s.read_only = true;
    reg.register(s, Box::new(|e: &mut Engine, _: &Params| reply(e.stack_check_symmetry())))
}
