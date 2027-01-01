//! The rules: plain functions that decide, and nothing else. They touch no database, network, window
//! or clock; the caller passes in everything they need, so each file is tested on its own.

pub(crate) mod cards;
pub(crate) mod drift;
pub(crate) mod labels;
pub(crate) mod pet;
pub(crate) mod quick_add;
pub(crate) mod streaks;
