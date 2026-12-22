//! The Ember compiler, as a library: Forge's editor will ask it the same questions the `ember` program does.

pub mod ast;
pub mod check;
pub mod editor;
pub mod emit;
pub mod godot;
pub mod lexer;
pub mod parser;
pub mod project;
pub mod source;
pub mod types;
pub mod walk;
