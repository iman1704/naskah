//! Naskah — a TUI markdown note browser.
//!
//! The binary lives in `main.rs`. This library exposes the modules so
//! integration tests can exercise Naskah without launching a terminal.

pub mod app;
pub mod browser;
pub mod code;
pub mod config;
pub mod editor;
pub mod error;
pub mod files;
pub mod gitignore;
pub mod history;
pub mod images;
pub mod links;
pub mod note_meta;
pub mod reader;
pub mod reader_search;
pub mod search;
pub mod svg;
pub mod ui;
pub mod watch;
pub mod zellij_images;
