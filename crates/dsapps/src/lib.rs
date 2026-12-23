//! Aplikasi bawaan Seriand: DS Files, DS Termul, DS Text, DS Media, DS Document.
//! `util`, `term`, `highlight`, `pdfsearch` murni (tanpa GTK) dan diuji dengan `cargo test`; `ui` + biner butuh fitur `ui`.
pub mod archive;
pub mod highlight;
pub mod imgedit;
pub mod pdfocr;
pub mod pdfoutline;
pub mod pdfsearch;
pub mod term;
pub mod util;
pub mod videoedit;
#[cfg(feature = "ui")]
pub mod ui;
