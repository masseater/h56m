mod detector;
mod expr;
mod finding;
mod pattern;
#[cfg(test)]
mod random;
mod scan_git;
mod text;

pub use detector::Detector;
pub use finding::{Confidence, Finding};
pub use scan_git::{ChangedText, Changes, GitSource, Message};
