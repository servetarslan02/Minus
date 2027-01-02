//! Belge, hafıza, araç bulma ve beceri araçları.

use minus_core::tool_names as tool;
use serde_json::{json, Value};

pub(super) fn knowledge_tools() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": tool::RAG_SEARCH,
                "description": "Searches the user's own document library (uploaded and added documents) by keywords and meaning.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "limit": { "type": "integer" }
                    },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": tool::MEMORY_SEARCH,
                "description": "Searches persistent memory records. To forget or correct a found record: call_expert_tool with tool=memory_delete args={id} or tool=memory_update args={id, content}.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "category": { "type": "string" }
                    },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": tool::MEMORY_ADD,
                "description": "Saves a deduplicated entry to persistent memory.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "content": { "type": "string" },
                        "category": { "type": "string", "enum": ["preference", "decision", "project", "system"] },
                        "workspace": { "type": "string", "description": "Project folder, only for a fact about that project." }
                    },
                    "required": ["content"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": tool::FIND_TOOL,
                "description": "Finds the right tool for a task, including expert and MCP tools, and returns ready-to-use calls with their parameters.",
                "parameters": {
                    "type": "object",
                    "properties": { "query": { "type": "string" } },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": tool::READ_SKILL,
                "description": "Reads a skill guide (SKILL.md), or one of its sub-files with file.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string" },
                        "file": { "type": "string" }
                    },
                    "required": ["name"]
                }
            }
        }
    ])
}
