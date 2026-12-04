//! `localixd`, layer 3 (AGENTS.md R4): the composition root. The command line ([`cli`]), the
//! shell that drives the sans-IO core with the adapters ([`shell`]), the adapters it reaches
//! ([`adapters`], [`store`], [`watch`], [`log`]), the daemon's start ([`boot`]) and the commands that run it
//! ([`serve`], which [`autostart`] starts for `acp`, and [`stop`]). It is the only crate that knows every other.

pub mod access;
pub mod access_log;
pub mod adapters;
pub mod added;
pub mod asks;
pub mod autostart;
pub mod boot;
pub mod bridge;
pub mod catalog;
pub mod check;
pub mod cli;
pub mod defined;
pub mod devices;
pub mod devices_command;
pub mod files;
pub mod git;
pub mod groups;
pub mod identity;
pub mod install;
pub mod invite_serve;
pub mod invites;
pub mod licenses;
pub mod limits;
pub mod link;
pub mod link_command;
pub mod listen;
pub mod listing;
pub mod log;
pub mod login_path;
pub mod machine;
pub mod manage;
pub mod node;
pub mod pair;
pub mod probes;
pub mod progress;
pub mod reads;
pub mod registry;
pub mod rules;
pub mod serve;
pub mod shell;
pub mod stop;
pub mod store;
pub mod versions;
pub mod warm;
pub mod watch;
