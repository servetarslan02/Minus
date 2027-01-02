//! Kabuk ve arka plan işi araçları.

use minus_core::tool_names as tool;
use super::super::*;

pub(super) fn shell_tools() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": tool::POWERSHELL,
                "description": format!("Runs a {} command: builds, tests, git, package managers, system commands. Not for reading, searching, listing or editing files; use read_file, search_files, find_files, list_directory, edit_file, write_file. Commands longer than 60 s become a background job automatically and you are notified when they finish.", shell_host::dialect()),
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": { "type": "string", "description": "PowerShell command to execute" },
                        "cwd": { "type": "string", "description": "Working directory" },
                        "timeout_secs": { "type": "integer", "description": "Auto-background promotion threshold in seconds (default 60)" }
                    },
                    "required": ["command"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": tool::RUN_BACKGROUND_JOB,
                "description": "Starts a long-running PowerShell command (dev server, build, download) in the background and returns a job_id. You are notified when it finishes.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": { "type": "string", "description": "PowerShell command to run in background" },
                        "cwd": { "type": "string", "description": "Working directory" }
                    },
                    "required": ["command"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": tool::VIEW_BACKGROUND_JOB,
                "description": "Reads status, exit code and output of a background job. Do not poll: you are notified when a job finishes.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "job_id": { "type": "string", "description": "Job ID (e.g. job_1)" },
                        "wait_ms": { "type": "integer", "description": "Optional wait duration in ms (max 10000)" },
                        "tail_chars": { "type": "integer", "description": "Number of trailing output characters to return (default 8000)" }
                    },
                    "required": ["job_id"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": tool::LIST_BACKGROUND_JOBS,
                "description": "Lists all running and completed background jobs.",
                "parameters": {
                    "type": "object",
                    "properties": {}
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": tool::STOP_BACKGROUND_JOB,
                "description": "Terminates a running background job and its child processes.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "job_id": { "type": "string", "description": "Job ID to stop (e.g. job_1)" }
                    },
                    "required": ["job_id"]
                }
            }
        }
    ])
}
