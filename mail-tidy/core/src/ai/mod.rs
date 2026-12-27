//! Lets an AI model read listed mail, if the person turned that on. The model
//! only suggests. It has no tools, its answer is checked here before anything
//! uses it, and it can add a caution but never take a warning away.

pub mod client;
pub mod engine;
pub mod folders;
pub mod history;
pub mod models;
pub mod page;
pub mod picture;
pub mod prices;
pub mod question;
pub mod reading;
pub mod rules;
pub mod run;
pub mod scenario;
pub mod settings;
pub mod sites;
pub mod themes;
pub mod usage;
