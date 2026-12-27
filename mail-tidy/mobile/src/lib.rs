//! The phone app without its screens: sync, the saved mail, and what the person can
//! do with it. `Engine` is what Kotlin sees. Kotlin never gets a sign-in from here,
//! and what a screen may do with a message is checked here, not there.

mod db;
mod engine;
mod html;
mod mirror;
mod views;

uniffi::setup_scaffolding!();
