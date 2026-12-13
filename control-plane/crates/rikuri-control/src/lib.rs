//! Rikuri Node's control plane: what the node reports and decides.
//!
//! B0.1 (the skeleton): the status model and the listen policy. B0.2: the
//! node's own certificate authority and HTTPS, the claim code that makes the
//! first person at the console the owner, password sign-in with revocable
//! cookie sessions, CSRF, `Host` and `Origin` checks, a step-up token bound to
//! one action, and the peer-trust helper. No probe of any component exists
//! yet, so every component still reports `unknown`; the interfaces to
//! systemd, Podman, LND and bitcoind, with fakes, come with B0.3.
//! Records: docs/build-records/2026-10-12-b0-1-control-plane-workspace.md,
//! docs/build-records/2026-10-19-b0-2-sign-in.md.

pub mod access;
pub mod address;
pub mod boot;
pub mod claim;
pub mod clock;
pub mod config;
pub mod console;
pub mod election;
pub mod front_page;
pub mod heartbeat;
pub mod host_loop;
pub mod hosting;
pub mod hostname;
pub mod household;
pub mod http;
pub mod hub;
pub mod identity;
pub mod join;
pub mod join_desk;
pub mod join_hello;
pub mod join_host;
pub mod join_household;
pub mod join_link;
pub mod join_transfer;
pub mod join_wire;
pub mod key_lost;
pub mod limiter;
pub mod listen;
pub mod mdns;
pub mod message;
pub mod names;
pub mod node_id;
pub mod node_key;
pub mod owner;
pub mod pass;
pub mod password;
pub mod peer_beat;
pub mod peer_link;
pub mod peer_tls;
#[cfg(test)]
mod prop;
pub mod random;
pub mod responder;
pub mod restart;
pub mod serve;
pub mod session;
pub mod smoke;
pub mod state;
pub mod status;
pub mod stepup;
pub mod ticket;
pub mod tls;
pub mod trust;
mod ui;

pub use http::{App, Peer, api_router, guarded, plain_router};
pub use serve::{
    join_allowed, serve_plain, serve_tls, serve_tls_household, serve_tls_with_join,
    serve_tls_with_peers,
};
