//! The plugin contract's recorded results: every manifest of the design and every refusal with
//! its problem and path, one case per frame kind and the sequences, the capability and method
//! vocabulary, the scopes and `within`, the display texts, the text tables with what the host
//! shows of them, the trees of view files, and the declaration file.
// The whole crate is test code; this lets its helpers unwrap and panic like the tests do.
#![cfg(test)]

mod common;
mod declaration;
mod frames;
mod manifests;
mod scopes;
mod tables;
mod texts;
mod views;
mod vocabulary;
