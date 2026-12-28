//! The desktop host supplies the user's current civil day. All task changes
//! take an explicit date so other hosts can use the same rules offline.
pub use obim_tasks::note::*;

pub fn today() -> Date {
    chrono::Local::now().date_naive()
}
