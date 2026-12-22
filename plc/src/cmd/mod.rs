//! Subcommand implementations. Each `run` resolves/creates a file and returns
//! its path; `main` prints it. Subcommands are added one per PR.

pub mod add;
pub mod calview;
pub mod config;
pub mod daily;
pub mod doctor;
pub mod fold;
pub mod graph;
pub mod ledger;
pub mod init;
pub mod isg;
pub mod links;
pub mod murmur;
pub mod orphans;
pub mod plugin;
pub mod shot;
pub mod stat;
pub mod todo;
pub mod top;
pub mod weekly;
pub mod when;
