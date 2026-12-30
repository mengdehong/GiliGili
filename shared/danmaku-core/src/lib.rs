//! GPUI-independent parts of GiliGili's comment preferences, matcher and
//! delivery policy. See README.md for the extraction boundaries.
pub mod advanced;
pub mod batch;
pub mod cloud;
mod filter;
pub mod motion;
pub mod preferences;
pub mod subjects;
pub use filter::{Filter, Group, MERGE_WINDOW, RuleError, allows_style, group_rows};
