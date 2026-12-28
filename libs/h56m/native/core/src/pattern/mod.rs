mod automaton;
mod compiler;
mod go;
mod groups;
mod matcher;
mod reader;
mod syntax;

pub use groups::Groups;
pub use matcher::Matcher;
#[cfg(test)]
pub use syntax::parse;
pub use syntax::read;
