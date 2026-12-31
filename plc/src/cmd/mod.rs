//! Subcommand implementations. Each `run` resolves/creates a file and returns
//! its path; `main` prints it. Subcommands are added one per PR.

pub mod config;
pub mod daily;
pub mod doctor;
pub mod fold;
pub mod init;
pub mod kind;
pub mod links;
pub mod list;
pub mod made;
pub mod named;
pub mod plugin;
pub mod recent;
pub mod shot;
pub mod stat;
pub mod top;
pub mod weekly;
