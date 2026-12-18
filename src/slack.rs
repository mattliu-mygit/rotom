//! Slack's Web API, called as Matt with the browser session pair from the Keychain.

pub mod client;
pub mod read;
pub mod search;
pub mod write;

pub use client::{Error, Slack};
