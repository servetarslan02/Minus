//! Dosya okuma, yazma, arama ve listeleme araçları.

use minus_core::tool_names as tool;
use serde_json::{json, Value};

pub(super) fn file_tools() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": tool::READ_FILE,
                "description": "Reads a text file, PDF or Word document. Long files are returned in pages ending with the start_line to continue from. Read whole files instead of many small ranges, and read several files in parallel in one turn.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "start_line": { "type": "integer" },
                        "end_line": { "type": "integer" }
                    },
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": tool::EDIT_FILE,
                "description": "Replaces old_text with new_text in an existing file and returns the diff, so re-reading afterwards is unnecessary. old_text must be unique in the file unless replace_all is true.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "old_text": { "type": "string" },
                        "new_text": { "type": "string" },
                        "replace_all": { "type": "boolean" }
                    },
                    "required": ["path", "old_text", "new_text"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": tool::WRITE_FILE,
                "description": "Creates a new file or overwrites an existing file. A note the user wants kept in Minus is not a file: use note_write via call_expert_tool.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "content": { "type": "string" }
                    },
                    "required": ["path", "content"]
                }
            }
        }
    ])
}

/// Arama ve listeleme araçları; modele dosya araçlarının ardından gider.
pub(super) fn discovery_tools() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": tool::SEARCH_FILES,
                "description": "Searches file contents with the ripgrep engine (case-insensitive, respects .gitignore). Results are grouped by file with line numbers. path may be a directory or a single file, including PDF. For code use call_expert_tool: find_symbol (where a name is defined), find_references (where it is used), file_outline (what a file contains).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Text or regex pattern (supports '|' alternation, .*, \\d, \\w, \\s, [], ^, $, \\b)" },
                        "path": { "type": "string", "description": "Directory or single file path (including .pdf)" },
                        "ext": { "type": "string", "description": "Only this extension, e.g. rs" },
                        "glob": { "type": "string", "description": "Only matching files, e.g. src/**/*.tsx" },
                        "files_only": { "type": "boolean", "description": "Return only file paths" },
                        "regex": { "type": "boolean", "description": "Force regex mode (true) or literal mode (false). Auto-detected if omitted." },
                        "context_lines": { "type": "integer", "description": "Optional number of context lines (0-10) before and after each match." },
                        "max_results": { "type": "integer" }
                    },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": tool::FIND_FILES,
                "description": "Finds files and folders by name or glob anywhere under path, newest first. Use this instead of listing directories one by one.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pattern": { "type": "string", "description": "Name part or glob, e.g. config, *.rs, src/**/*.tsx" },
                        "path": { "type": "string" },
                        "max_results": { "type": "integer" }
                    },
                    "required": ["pattern"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": tool::LIST_DIRECTORY,
                "description": "Lists one directory. To locate files by name use find_files.",
                "parameters": {
                    "type": "object",
                    "properties": { "path": { "type": "string" } },
                    "required": ["path"]
                }
            }
        }
    ])
}
