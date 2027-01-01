//! Çok protokollü yerel ajan köprüsü (`minus-proxy`).
//!
//! Gidiş: istemcinin isteği → `chat_request` → motorun `/v1/chat/completions` gövdesi.
//! Dönüş: motorun akışı → `engine_stream` → protokol yazıcısı (`ReplyWriter`). Akışsız yanıt da aynı yoldan geçer.

pub mod anthropic;
mod chat_request;
mod engine_stream;
pub mod error;
mod images;
pub mod launcher;
pub mod monitor;
mod reply;
pub mod responses;
#[cfg(test)]
mod translation_tests;

pub use anthropic::{anthropic_to_chat, chat_to_anthropic, AnthropicReply};
pub use chat_request::{offered_tools, DocumentReader};
pub use engine_stream::{Delta, EngineStream, Finish, SseReader, Usage};
pub use error::ProxyError;
pub use launcher::{build_agent_launch_profile, AgentLaunchProfile};
pub use monitor::{ApiMonitor, ApiTraceEntry};
pub use reply::ReplyWriter;
pub use responses::{chat_to_responses, responses_to_chat, ResponsesReply, ToolMap};
