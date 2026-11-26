// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Exoasia Innovation Hub

//! The asset tools as an MCP server over stdio (`habi --auto-tools
//! <folder>`), so Claude Code can reach them beside Habi's own server. A
//! few methods of the protocol are all a tool server needs: the
//! handshake, the list, the call.

use std::io::{BufRead, Write};
use std::path::Path;

use serde_json::{Value, json};

use crate::assets::Assets;

/// Serves the asset tools for a run writing into `folder` until stdin ends.
pub fn serve(folder: &Path) -> Result<(), String> {
    let dirs = habi_host::AppDirs::locate()?;
    let flux = std::env::var_os("HABI_FLUX").map(std::path::PathBuf::from);
    let mut assets = Assets::new(folder, dirs, flux);
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines().map_while(Result::ok) {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if let Some(reply) = answer(&mut assets, &message) {
            let _ = writeln!(stdout, "{reply}");
            let _ = stdout.flush();
        }
    }
    Ok(())
}

/// The reply to one message; `None` for a notification.
pub fn answer(assets: &mut Assets, message: &Value) -> Option<Value> {
    let id = message.get("id")?.clone();
    let params = &message["params"];
    let result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "habi_assets", "version": env!("CARGO_PKG_VERSION") },
        }),
        "ping" => json!({}),
        "tools/list" => json!({
            "tools": assets.specs().into_iter().map(|spec| json!({
                "name": spec.name,
                "description": spec.description,
                "inputSchema": spec.schema,
            })).collect::<Vec<_>>(),
        }),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match assets.call(name, &arguments) {
                Ok(value) => json!({ "content": [{ "type": "text", "text": value.to_string() }] }),
                Err(error) => {
                    json!({ "content": [{ "type": "text", "text": error }], "isError": true })
                }
            }
        }
        method => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("no method {method}") },
            }));
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_handshake_the_list_and_a_call_are_answered() {
        let scratch = tempfile::tempdir().unwrap();
        let mut assets = Assets::new(
            scratch.path(),
            habi_host::AppDirs::under(scratch.path()),
            None,
        );
        let hello = answer(&mut assets, &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } })).unwrap();
        assert_eq!(hello["result"]["serverInfo"]["name"], "habi_assets");
        assert!(
            answer(
                &mut assets,
                &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })
            )
            .is_none()
        );
        let list = answer(
            &mut assets,
            &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        )
        .unwrap();
        assert!(
            list["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| tool["name"] == "sounds_list")
        );
        let call = answer(&mut assets, &json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "nothing", "arguments": {} } })).unwrap();
        assert_eq!(call["result"]["isError"], true);
    }
}
