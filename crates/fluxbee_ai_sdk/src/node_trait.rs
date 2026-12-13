use async_trait::async_trait;

use crate::errors::Result;
use crate::message::Message;

#[async_trait]
pub trait AiNode: Send + Sync {
    async fn on_message(&self, msg: Message) -> Result<Option<Message>>;

    /// What the node makes of a message before its turn (docs/digital-executive-v1-layer-3.md,
    /// step 3): the message to run, as it is or as the node changed it, or None for one dropped,
    /// neither run nor answered. The runtime asks it for every turn but a task's fire, before it
    /// reads whether the message is a notice and where its answer goes. As it is, by default.
    async fn screen(&self, msg: Message) -> Option<Message> {
        Some(msg)
    }
}
