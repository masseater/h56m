mod go;
mod matcher;
mod syntax;

pub use go::translated;
pub use matcher::{Groups, Matcher};
pub use syntax::{check, parse};
