//! The metadata step `^\` stands at a path's head (the user's rulings
//! of 2026-11-27: a second root "with all non-tree nodes under it";
//! "How about ^\ ... ^ is unambigously "root" ... it can be
//! interpreted as "beyond the root""; "use ^\ in this pin"; and of
//! its name, "calling ^\ metadata ... completely general, not
//! restricted to text readings"). The
//! parser makes it only there, from the one token; this check holds
//! the rule for a query built another way (an expansion, a
//! constructor). After a step it will be the outside nodes of one
//! document, which is not built.

use crate::syntax::ast::visit::{self, Visitor};
use crate::syntax::ast::{Axis, Branch, Operand, PathElem, Query};

struct Check {
    refusal: Option<String>,
}

const MID_PATH: &str = "'^\\' is the metadata step, from the root to the arbor's metadata: it \
                        opens a path ('^\\name'), and no step stands before it";

/// The step in a group at a path's head, `(^\*)`, `(^\note)+`: no
/// step stands before it there, and the sentence above said one did
/// (the review of 2026-12-17, syntax B15).
const IN_GROUP: &str = "'^\\' is the metadata step, from the root to the arbor's metadata: it \
                        opens a path ('^\\name'), and a group holds none: what a group \
                        repeats or chooses among is no path's head";

/// Whether the element is the metadata step, or a group that holds one
/// anywhere.
fn beyond(e: &PathElem) -> bool {
    match e {
        PathElem::Step(s) => s.axis == Axis::Metadata,
        PathElem::Group(g) => g.alts.iter().any(|alt| alt.iter().any(beyond)),
        _ => false,
    }
}

impl Check {
    fn path(&mut self, steps: &[PathElem]) {
        // (a group never holds it: an alternative is no path's head)
        let later = steps.iter().skip(1).any(beyond);
        let grouped = matches!(steps.first(), Some(e @ PathElem::Group(_)) if beyond(e));
        if self.refusal.is_none() {
            if later {
                self.refusal = Some(MID_PATH.to_string());
            } else if grouped {
                self.refusal = Some(IN_GROUP.to_string());
            }
        }
    }
}

impl Visitor for Check {
    fn branch(&mut self, b: &Branch) {
        self.path(&b.steps);
        visit::walk_branch(self, b);
    }
    fn operand(&mut self, o: &Operand) {
        match o {
            Operand::Rel { steps, .. } => self.path(steps),
            Operand::Ctx { steps, .. } => {
                if steps.iter().any(beyond) && self.refusal.is_none() {
                    self.refusal = Some(MID_PATH.to_string());
                }
            }
            _ => {}
        }
        visit::walk_operand(self, o);
    }
}

/// Refuse a metadata step that does not open its path.
pub(crate) fn check(q: &Query) -> Result<(), String> {
    let mut check = Check { refusal: None };
    visit::walk_query(&mut check, q);
    match check.refusal {
        Some(why) => Err(why),
        None => Ok(()),
    }
}
