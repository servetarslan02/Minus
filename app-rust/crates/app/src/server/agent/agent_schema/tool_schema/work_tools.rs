//! Plan ve uzman araç kapısı.

use minus_core::tool_names as tool;
use super::super::*;

pub(super) fn work_tools() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": tool::MANAGE_TODOS,
                "description": "This session's on-screen task checklist (Ajan Planı). For work with 3+ real steps, create all steps once with batch_create; the first step starts by itself. When a step is finished, mark it 'done' in the same turn as the next step's first call; the next step then starts by itself, so do not send 'in_progress'. A finished plan needs no 'clear'; use it only to drop a plan that is no longer valid.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["list", "add", "batch_create", "update", "delete", "clear"] },
                        "id": { "type": "string", "description": "Task ID (e.g. todo_1)" },
                        "description": { "type": "string", "description": "Task description" },
                        "status": { "type": "string", "enum": ["pending", "in_progress", "done"] },
                        "tasks": { "type": "array", "items": { "type": "string" }, "description": "List of task descriptions for batch_create" },
                        "replace": { "type": "boolean", "description": "Reset existing list on batch_create" },
                        "only_done": { "type": "boolean", "description": "With clear: remove only completed tasks" }
                    },
                    "required": ["action"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": tool::CALL_EXPERT_TOOL,
                "description": tool_catalog::gateway_description(),
                "parameters": {
                    "type": "object",
                    "properties": {
                        "server": { "type": "string", "description": "MCP server name; omit for expert tools" },
                        "tool": { "type": "string", "description": "Tool name on that server, or expert tool name" },
                        "args": { "type": "object", "description": "Tool arguments" }
                    },
                    "required": ["tool"]
                }
            }
        }
    ])
}
