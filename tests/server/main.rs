//! Tests of the server as an editor meets it: a process that speaks the protocol.

mod client;
mod documents;
mod elsewhere;
mod lifecycle;
#[cfg(unix)]
mod projects;
#[cfg(unix)]
mod readers;
