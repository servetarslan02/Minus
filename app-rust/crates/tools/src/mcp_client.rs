//! MCP istemcisi ve sıcak bağlantı havuzu. Protokolü resmî Rust SDK'sı (`rmcp`) konuşur; süreç açma, ortam süzgeci,
//! Windows iş nesnesi ve havuz buradadır.

use rmcp::{
    model::{
        CallToolRequestParams, CancelledNotification, CancelledNotificationParam, ClientCapabilities, ClientConfig, ClientRequest, Implementation, PingRequest, ProtocolVersion,
        Request, RequestId,
    },
    service::{serve_client_with_lifecycle, ClientInitializeError, ClientLifecycleMode, Peer, PeerRequestOptions, RoleClient, RunningService, ServiceError},
    transport::{async_rw::AsyncRwTransport, streamable_http_client::StreamableHttpClientTransportConfig, StreamableHttpClientTransport},
};

use serde_json::{json, Value};

use std::{
    collections::{HashMap, VecDeque},
    fmt,
    io::Read,
    net::SocketAddr,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

use tokio::runtime::Runtime;

mod types;
pub use types::*;
mod process;
use process::*;
mod client;
use client::*;
mod pool;
pub use pool::*;
mod schema;
pub use schema::*;

#[cfg(test)]
mod tests;
