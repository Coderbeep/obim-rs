//! Platform-independent JSON Canvas boards. Read a scene from text for
//! inspection, or bind one to an editor snapshot to plan grouped edits.
//! The editor owns the source bytes and history. The host owns view state,
//! input dispatch, file access and rendering.
//!
//! ```
//! use obim_canvas::{Scene, EMPTY, NewCard, geometry::{pt, Rect}};
//! use obim_core::{HistoryGroup, Session};
//!
//! let mut session = Session::new("board".into(), EMPTY);
//! let mut board = Scene::from_snapshot(session.snapshot())?;
//! let rect = Rect::new(pt(10., 20.), pt(310., 180.));
//! let card = NewCard::Text("Sketch ideas").row("note".into(), rect, None);
//! let plan = board.plan_insert(vec![card], vec![], false)?;
//! plan.apply(&mut board, &mut session, HistoryGroup::Isolated)?;
//! assert_eq!(board.node_index("note"), Some(0));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
#![forbid(unsafe_code)]

pub mod drawing;
mod edits;
mod find;
pub mod geometry;
pub mod ink;
mod interaction;
mod model;
mod plan;
pub mod text;

pub use edits::{NewCard, paste, repair};
pub use interaction::Gesture;
pub use model::{Content, Edge, Endpoint, Field, Item, Node, Scene};
pub use plan::{Plan, same_source};

#[cfg(test)]
mod tests;

pub const EMPTY: &str = "{\n  \"nodes\": [],\n  \"edges\": []\n}\n";

pub fn valid(text: &str) -> bool {
    Scene::parse(text).is_ok()
}
