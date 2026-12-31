//! Authoritative storage layer for aka-core.
//!
//! All SQLite table definitions and schema initialization live in `schema.rs`.
//! Business modules must not execute `CREATE TABLE` statements directly.

pub mod schema;
