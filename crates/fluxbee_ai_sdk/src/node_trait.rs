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

    /// Word that `lost`, a message this node sent and its runtime kept to send again, reaches no
    /// one, and `why`: the node it went to refused it for good, or did not take it for the hour
    /// the runtime tried (`Lanes::hear`). A node whose message left something open closes it here
    /// (the frontdesk, a registration whose question never arrived:
    /// docs/registration-by-capability-v1.md §6, detail 3). The runtime has logged it; nothing, by
    /// default. It is not told of what is lost because the runtime stops.
    async fn on_lost(&self, _lost: Message, _why: &str) {}
}
