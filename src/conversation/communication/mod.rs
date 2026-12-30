//! Communication module - Per Architecture §15 "Agent Communication Architecture"
//!
//! Holds the internal event protocol (EventBus/InternalEvent) used for
//! inter-subsystem coordination. The ACP and MCP transport contracts that
//! previously lived here as unused duplicates were removed per the Dead Code
//! Resolution Protocol: the live ACP path is `crate::api::bridge::app::acp`
//! and the live MCP path is `crate::api::mcp`, both of which fully implement
//! the §15 communication contracts.

pub mod events;
