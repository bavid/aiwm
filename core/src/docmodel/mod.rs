//! Document models: turn one kind of document into JSON with fields the user
//! defines, check it, and train a small model on the corrected documents
//! (`docs/superpowers/specs/2026-12-23-document-models-design.md`).

pub mod check;
pub mod pdf;
pub mod run;
pub mod score;
pub mod template;
pub mod train;
pub mod xrechnung;

pub use check::{problems, Problem};
pub use template::{Field, FieldKind, Template};
