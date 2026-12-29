// src/bridge/acp/router.rs
//! ACP router for message routing

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Result, anyhow};

use super::message::{AcpMessage, AcpMessageType};

use super::registry::AcpRegistry;
use crate::database::sqlite::SqliteDatabase;

/// A handler invoked by the router for a message; returns an optional reply.
type AcpMessageHandler = Box<dyn Fn(AcpMessage) -> Result<Option<AcpMessage>> + Send + Sync>;

type AcpHandlerMap = HashMap<String, AcpMessageHandler>;

/// ACP router for routing messages between agents
pub struct AcpRouter {
    registry: Arc<AcpRegistry>,
    handlers: std::sync::RwLock<AcpHandlerMap>,
    /// Optional database for persisting every routed message to the
    /// `routed_events` table (spec Chapter 4 event-routing audit trail).
    database: Option<Arc<SqliteDatabase>>,
}

impl AcpRouter {
    pub fn new(registry: Arc<AcpRegistry>) -> Self {
        Self {
            registry,
            handlers: std::sync::RwLock::new(HashMap::new()),
            database: None,
        }
    }

    /// Attach a database so every routed message is persisted to the
    /// `routed_events` table. Persistence is best-effort: failures are
    /// logged and never block routing.
    pub fn with_database(mut self, database: Arc<SqliteDatabase>) -> Self {
        self.database = Some(database);
        self
    }

    /// Get a handle to the underlying registry.
    pub fn registry(&self) -> Arc<AcpRegistry> {
        Arc::clone(&self.registry)
    }

    /// Route a message to the appropriate agent
    pub fn route(&self, message: AcpMessage) -> Result<Option<AcpMessage>> {
        // Record the routed event first so the audit trail captures every
        // message that enters the router, including ones that fail to route.
        self.record_routed_event(&message);

        let expects_reply = message.message_type.expects_reply();

        // Check for custom handlers first
        let type_name = format!("{:?}", message.message_type);
        if let Ok(handlers) = self.handlers.read()
            && let Some(handler) = handlers.get(&type_name)
        {
            tracing::trace!(
                "ACP routing {:?} to custom handler (expects_reply={})",
                message.message_type,
                expects_reply
            );
            return handler(message);
        }

        // Route to registered agent
        let agent = self.registry.get(&message.receiver)?;

        match agent {
            Some(agent) => {
                tracing::trace!(
                    "ACP routing {:?} to agent {} (expects_reply={})",
                    message.message_type,
                    message.receiver,
                    expects_reply
                );
                agent.handle(message)
            }
            None => Err(anyhow!("Unknown receiver: {}", message.receiver)),
        }
    }

    /// Persist a routed message to the `routed_events` table.
    ///
    /// Best-effort audit trail (spec Chapter 4): a persistence failure is
    /// logged and never blocks routing, because the router sits on the live
    /// message path. `direction` is the message type's stable wire label
    /// ([`AcpMessageType::as_str`]) and `correlation_id` is the message's
    /// conversation id when it participates in a conversation.
    fn record_routed_event(&self, message: &AcpMessage) {
        let Some(database) = self.database.as_ref() else {
            return;
        };
        let conn = match database.connection() {
            Ok(conn) => conn,
            Err(e) => {
                tracing::warn!(
                    "ACP routed-event persistence skipped: database connection failed: {}",
                    e
                );
                return;
            }
        };
        let payload = serde_json::to_string(&message.payload).unwrap_or_default();
        let direction = message.message_type.as_str();
        if let Err(e) = crate::database::repositories::insert_routed_event(
            &conn,
            crate::database::repositories::RoutedEventParams {
                source_subsystem: &message.sender.agent_type,
                target_subsystem: &message.receiver.agent_type,
                payload: &payload,
                correlation_id: message.conversation_id.as_deref(),
                direction,
                schema_version: None,
                provenance: message.reply_to.as_deref(),
            },
        ) {
            tracing::warn!("ACP routed-event persistence failed: {}", e);
        }
    }

    /// Register a custom message handler for a message type
    pub fn register_handler(
        &self,
        message_type: AcpMessageType,
        handler: impl Fn(AcpMessage) -> Result<Option<AcpMessage>> + Send + Sync + 'static,
    ) -> Result<()> {
        let type_name = format!("{:?}", message_type);
        let mut handlers = self
            .handlers
            .write()
            .map_err(|e| anyhow!("Lock poisoned: {:?}", e))?;
        handlers.insert(type_name, Box::new(handler));
        Ok(())
    }
}
