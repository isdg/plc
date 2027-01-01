//! Subcommand implementations. Each `run` resolves/creates a file and returns
//! its path; `main` prints it. Subcommands are added one per PR.

pub mod backlinks;
pub mod config;
pub mod doctor;
pub mod init;
pub mod kind;
pub mod links;
pub mod list;
pub mod made;
pub mod mv;
pub mod named;
pub mod plugin;
pub mod recent;
pub mod stat;
