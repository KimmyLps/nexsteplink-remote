pub mod app;
pub mod application;
mod desktop;
pub mod domain;
pub mod error;
pub mod events;
pub mod infrastructure;
pub mod ipc;

pub use desktop::run;
