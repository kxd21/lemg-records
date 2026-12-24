//! Drop a show → sorted → uploaded to LEMG's Dropbox → client link.
//!
//! The rule everywhere: prove it or ask. Nothing in this crate writes to the
//! dropped drive, replaces a file in Dropbox, or says a drive is safe to erase.

pub mod desk;
pub mod dropbox;
pub mod hash;
pub mod job;
pub mod media;
pub mod names;
pub mod plan;
pub mod probe;
pub mod scan;
