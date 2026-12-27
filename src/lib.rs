//! Frit compiles `.frit` schema files into Luau networking modules for Roblox.
//!
//! The stages run in this order, each in its own module: `loader` reads the files and parses
//! them with `syntax`, `resolve` builds the `model`, `layout` computes sizes and checks the
//! limits, `lockfile` assigns message IDs, `fingerprint` identifies the protocol, `codegen`
//! renders the modules and `output` writes what changed. `build` runs them, and `cli` turns
//! command lines into builds. `diff` compares the manifests of two builds.

pub mod buckets;
pub mod build;
pub mod cli;
pub mod codegen;
pub mod config;
pub mod conflict;
pub mod diagnostics;
pub mod diff;
pub mod fingerprint;
pub mod fs;
pub mod layout;
pub mod loader;
pub mod lockfile;
pub mod manifest;
pub mod model;
pub mod output;
pub mod resolve;
pub mod rojo;
pub mod source;
pub mod syntax;
pub mod watch;
