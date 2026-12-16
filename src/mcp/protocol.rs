//! MCP's messages (JSON-RPC 2.0), whatever carries them. The stdio bridge
//! and the HTTP server both use this; neither knows about the editor.

use serde_json::{Value, json};

/// Versions we speak, newest first.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// What a tool gives back: text, or what went wrong.
pub type Answer = Result<String, String>;

/// Reply to a message. None for one that needs no reply.
pub fn handle(message: &Value, call: &dyn Fn(&str, Value) -> Answer) -> Option<Value> {
    let error = |id: Value, code: i32, text: &str| {
        Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": text}}))
    };
    // 2025-03-26 lets a client send several at once.
    if let Some(list) = message.as_array().filter(|l| !l.is_empty()) {
        let replies: Vec<Value> = list.iter().filter_map(|m| handle(m, call)).collect();
        return (!replies.is_empty()).then_some(Value::Array(replies));
    }
    if !message.is_object() {
        return error(Value::Null, -32600, "Not a JSON-RPC request");
    }
    // No method: a reply, to something we never asked. No id: a notification.
    let method = message.get("method")?.as_str().unwrap_or_default();
    let id = message.get("id")?.clone();
    let params = message.get("params").cloned().unwrap_or_default();
    let result = match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or_default();
            let version = VERSIONS.iter().find(|v| **v == asked);
            json!({
                "protocolVersion": version.unwrap_or(&VERSIONS[0]),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "ackyDevelop", "version": env!("CARGO_PKG_VERSION")},
                "instructions": INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            if !TOOLS.iter().any(|t| t.name == name) {
                return error(id, -32602, &format!("Unknown tool: {name}"));
            }
            let (text, failed) = match call(name, params["arguments"].clone()) {
                Ok(text) => (text, false),
                Err(text) => (text, true),
            };
            json!({"content": [{"type": "text", "text": text}], "isError": failed})
        }
        _ => return error(id, -32601, "Method not found"),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

/// The client's own name, from its `initialize`.
pub fn client(message: &Value) -> Option<String> {
    let name = message.pointer("/params/clientInfo/name")?.as_str()?;
    (message.get("method")? == "initialize").then(|| name.to_owned())
}

const INSTRUCTIONS: &str = "Tools for the project open in the user's ackyDevelop editor. \
    Reading is free. Edits, saves and commands wait until the user allows them, so they can take \
    a while or be declined. Paths are relative to the project. Files that hold secrets can't be \
    read, and lines that look like secrets are hidden.";

struct Tool {
    name: &'static str,
    title: &'static str,
    about: &'static str,
    /// (name, JSON type, what it is); one that must be given ends in `!`.
    takes: &'static [(&'static str, &'static str, &'static str)],
    reads: bool,
}

const fn tool(
    name: &'static str,
    title: &'static str,
    reads: bool,
    about: &'static str,
    takes: &'static [(&'static str, &'static str, &'static str)],
) -> Tool {
    Tool {
        name,
        title,
        about,
        takes,
        reads,
    }
}

const TOOLS: &[Tool] = &[
    tool(
        "editor_state",
        "Editor state",
        true,
        "The open project, its tabs (with which have unsaved edits), the active file, the cursor's \
         line and the selected text.",
        &[],
    ),
    tool(
        "list_files",
        "List files",
        true,
        "The project's text files. Hidden, dependency and build folders are left out.",
        &[(
            "containing",
            "string",
            "Only paths containing this, ignoring case",
        )],
    ),
    tool(
        "read_file",
        "Read a file",
        true,
        "A file's text as it is in the editor, unsaved edits included. The first line of the \
         answer says which lines follow.",
        &[
            ("path!", "string", "The file"),
            ("start_line", "integer", "First line, from 1"),
            ("line_count", "integer", "How many lines (at most 2000)"),
        ],
    ),
    tool(
        "search",
        "Find in files",
        true,
        "Search the project's text, unsaved edits included. Gives path:line: text for each match.",
        &[
            ("query!", "string", "What to look for"),
            ("match_case", "boolean", "Match upper and lower case"),
            ("whole_word", "boolean", "Match whole words only"),
            ("regex", "boolean", "The query is a regular expression"),
        ],
    ),
    tool(
        "get_problems",
        "List problems",
        true,
        "Errors and warnings the editor knows of, from gopls and the YAML checker.",
        &[("path", "string", "Only this file")],
    ),
    tool(
        "get_symbols",
        "List symbols",
        true,
        "Functions, types, routes, templates and CSS classes, with where they are. Give a path, \
         part of a name, or both.",
        &[
            ("path", "string", "Only this file"),
            (
                "containing",
                "string",
                "Only names containing this, ignoring case",
            ),
        ],
    ),
    tool(
        "open_file",
        "Show a file",
        true,
        "Show a file to the user in an editor tab, at a line.",
        &[
            ("path!", "string", "The file"),
            ("line", "integer", "The line, from 1"),
        ],
    ),
    tool(
        "edit_file",
        "Edit a file",
        false,
        "Replace text in a file's editor tab, as one step the user can undo. It isn't saved: use \
         save_file. The user is asked first.",
        &[
            ("path!", "string", "The file"),
            (
                "old_text!",
                "string",
                "The exact text to replace. It must be in the file once",
            ),
            ("new_text!", "string", "What to put there"),
        ],
    ),
    tool(
        "create_file",
        "Create a file",
        false,
        "Make a new file and open it. Never overwrites one. The user is asked first.",
        &[
            ("path!", "string", "Where, in the project"),
            ("content!", "string", "Its text"),
        ],
    ),
    tool(
        "save_file",
        "Save",
        false,
        "Save a file with unsaved edits, or every one if no path is given. The user is asked first.",
        &[("path", "string", "The file")],
    ),
    tool(
        "run_command",
        "Run a shell command",
        false,
        "Run a command in a new terminal tab, in the project's folder, and give its output. The \
         user is asked first. If it's still running when the time is up, use command_output.",
        &[
            ("command!", "string", "For the user's own shell"),
            (
                "timeout_seconds",
                "integer",
                "How long to wait (30 unless given, at most 600)",
            ),
        ],
    ),
    tool(
        "command_output",
        "Output of a command",
        true,
        "The output so far of a command started with run_command, and whether it has finished.",
        &[("id!", "integer", "The number run_command gave")],
    ),
    tool(
        "list_commands",
        "List editor commands",
        true,
        "The editor's own commands (menus and palette), by id, and whether each can run now.",
        &[],
    ),
    tool(
        "run_editor_command",
        "Run an editor command",
        false,
        "Run one of the editor's own commands, as if the user had chosen it. The user is asked first.",
        &[("id!", "string", "An id from list_commands")],
    ),
];

/// The request a message cancels, as JSON text.
pub fn cancels(message: &Value) -> Option<String> {
    (message.get("method")? == "notifications/cancelled")
        .then(|| message.pointer("/params/requestId"))?
        .map(Value::to_string)
}

/// Every tool, as MCP lists them.
pub fn tools() -> Vec<Value> {
    let list = TOOLS.iter().map(|t| {
        let mut takes = serde_json::Map::new();
        let mut needed = Vec::new();
        for (name, kind, about) in t.takes {
            let plain = name.trim_end_matches('!');
            if plain != *name {
                needed.push(plain);
            }
            takes.insert(plain.into(), json!({"type": kind, "description": about}));
        }
        json!({
            "name": t.name,
            "title": t.title,
            "description": t.about,
            "inputSchema": {"type": "object", "properties": takes, "required": needed},
            "annotations": {"readOnlyHint": t.reads, "destructiveHint": !t.reads},
        })
    });
    list.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(message: Value) -> Option<Value> {
        handle(&message, &|tool, args| match tool {
            "read_file" => Ok(format!("text of {}", args["path"].as_str().unwrap())),
            _ => Err("No".into()),
        })
    }

    fn request(method: &str, params: Value) -> Value {
        json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params})
    }

    #[test]
    fn it_introduces_itself_in_the_clients_version_if_it_can() {
        let hello = |version: &str| {
            let params = json!({"protocolVersion": version, "clientInfo": {"name": "Tester"}});
            let message = request("initialize", params);
            assert_eq!(client(&message).as_deref(), Some("Tester"));
            ask(message).unwrap()
        };
        let reply = hello("2025-03-26");
        assert_eq!(reply["id"], 7);
        assert_eq!(reply["jsonrpc"], "2.0");
        assert_eq!(reply["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(reply["result"]["serverInfo"]["name"], "ackyDevelop");
        assert!(reply["result"]["capabilities"]["tools"].is_object());
        assert_eq!(
            hello("1999-01-01")["result"]["protocolVersion"],
            VERSIONS[0]
        );
    }

    #[test]
    fn tools_are_listed_and_called() {
        let reply = ask(request("tools/list", json!({}))).unwrap();
        let tools = reply["result"]["tools"].as_array().unwrap();
        for tool in tools {
            assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
            assert!(tool["description"].as_str().unwrap().len() > 20, "{tool}");
            assert!(tool["annotations"]["readOnlyHint"].is_boolean(), "{tool}");
        }
        let read = request(
            "tools/call",
            json!({"name": "read_file", "arguments": {"path": "a"}}),
        );
        let reply = ask(read).unwrap();
        assert_eq!(reply["result"]["content"][0]["text"], "text of a");
        assert_eq!(reply["result"]["isError"], false);
        // A tool failing is an answer; asking for one we don't have isn't.
        let reply = ask(request("tools/call", json!({"name": "save_file"}))).unwrap();
        assert_eq!(reply["result"]["isError"], true);
        assert_eq!(reply["result"]["content"][0]["text"], "No");
        let reply = ask(request("tools/call", json!({"name": "nope"}))).unwrap();
        assert_eq!(reply["error"]["code"], -32602);
    }

    #[test]
    fn other_messages_get_the_right_kind_of_reply() {
        assert_eq!(
            ask(request("ping", json!({}))).unwrap()["result"],
            json!({})
        );
        let reply = ask(request("resources/list", json!({}))).unwrap();
        assert_eq!(reply["error"]["code"], -32601);
        let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        assert!(ask(note).is_none());
        // A reply to something we never asked.
        assert!(ask(json!({"jsonrpc": "2.0", "id": 1, "result": {}})).is_none());
        let both = ask(json!([
            request("ping", json!({})),
            request("ping", json!({}))
        ]));
        assert_eq!(both.unwrap().as_array().unwrap().len(), 2);
        assert_eq!(ask(json!([])).unwrap()["error"]["code"], -32600);
        assert_eq!(ask(json!("hello")).unwrap()["error"]["code"], -32600);
    }
}
