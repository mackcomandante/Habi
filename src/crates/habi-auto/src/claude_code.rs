// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Exoasia Innovation Hub

//! An auto edit done by Claude Code on this Mac, on the person's own
//! Claude plan: `claude -p` with Habi's editing tools and the run's asset
//! tools as its only MCP servers, the Read tool so it can look at the
//! frames, and nothing else - no shell, no file writes, no web.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

/// The `claude` command, where a terminal install puts it.
pub fn find() -> Option<std::path::PathBuf> {
    crate::assets::on_path("claude")
}

/// The MCP config the run hands `claude`: Habi's tools writing only into
/// `project`, and the asset tools writing only into `folder`.
pub fn mcp_config(exe: &Path, project: &Path, folder: &Path, flux: Option<&Path>) -> Value {
    let mut assets_env = json!({});
    if let Some(flux) = flux {
        assets_env["HABI_FLUX"] = json!(flux.display().to_string());
    }
    json!({
        "mcpServers": {
            "habi": {
                "command": exe.display().to_string(),
                "args": ["--mcp", "headless"],
                "env": { "HABI_MCP_ROOTS": project.display().to_string() },
            },
            "habi_assets": {
                "command": exe.display().to_string(),
                "args": ["--auto-tools", folder.display().to_string()],
                "env": assets_env,
            },
        }
    })
}

/// Runs Claude Code on the task until it finishes or `cancel` is set, and
/// returns its closing words. With `editing` off - a plan - it has the
/// Read tool alone, to look at the frames, and no MCP servers.
#[allow(clippy::too_many_arguments)]
pub fn run(
    claude: &Path,
    exe: &Path,
    project: &Path,
    folder: &Path,
    flux: Option<&Path>,
    model: Option<&str>,
    system: &str,
    task: &str,
    editing: bool,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(String),
) -> Result<String, String> {
    let mut command = Command::new(claude);
    command
        .arg("-p")
        .arg(task)
        .args(["--output-format", "stream-json", "--verbose"])
        .arg("--strict-mcp-config");
    if editing {
        let config = folder.join("mcp.json");
        std::fs::write(&config, mcp_config(exe, project, folder, flux).to_string())
            .map_err(|error| format!("could not write the tool settings: {error}"))?;
        command.arg("--mcp-config").arg(&config).args([
            "--allowedTools",
            "mcp__habi",
            "mcp__habi_assets",
            "Read",
        ]);
    } else {
        command.args(["--allowedTools", "Read"]);
    }
    command
        .args(["--permission-mode", "dontAsk"])
        // The person's own settings, hooks and skills stay out of the run.
        .args(["--setting-sources", "project"])
        .arg("--no-session-persistence")
        .arg("--append-system-prompt")
        .arg(system)
        .current_dir(project)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(model) = model.filter(|model| !model.is_empty()) {
        command.args(["--model", model]);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("could not start Claude Code: {error}"))?;
    let stdout = child.stdout.take().ok_or("Claude Code gave no output")?;
    let stderr = child.stderr.take();
    let child = Arc::new(Mutex::new(child));

    // Cancel kills the process; reading its output then ends on its own.
    let finished = Arc::new(AtomicBool::new(false));
    std::thread::scope(|scope| {
        let watcher = {
            let child = Arc::clone(&child);
            let finished = Arc::clone(&finished);
            scope.spawn(move || {
                while !finished.load(Ordering::Relaxed) {
                    if cancel.load(Ordering::Relaxed) {
                        if let Ok(mut child) = child.lock() {
                            let _ = child.kill();
                        }
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
            })
        };
        let mut closing = None;
        let mut failure = None;
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let Ok(event) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            match event["type"].as_str() {
                Some("assistant") => {
                    for block in event
                        .pointer("/message/content")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        match block["type"].as_str() {
                            Some("text") => {
                                if let Some(text) = block["text"]
                                    .as_str()
                                    .filter(|text| !text.trim().is_empty())
                                {
                                    progress(text.trim().to_owned());
                                }
                            }
                            Some("tool_use") => {
                                let name = block["name"].as_str().unwrap_or_default();
                                let short = name
                                    .trim_start_matches("mcp__habi_assets__")
                                    .trim_start_matches("mcp__habi__");
                                progress(crate::agent::describe_call(short, &block["input"]));
                            }
                            _ => {}
                        }
                    }
                }
                Some("result") => {
                    let text = event["result"].as_str().unwrap_or_default().to_owned();
                    if event["is_error"].as_bool() == Some(true) {
                        failure = Some(if text.is_empty() {
                            format!(
                                "Claude Code stopped: {}",
                                event["subtype"].as_str().unwrap_or("error")
                            )
                        } else {
                            text
                        });
                    } else {
                        closing = Some(text);
                    }
                }
                _ => {}
            }
        }
        finished.store(true, Ordering::Relaxed);
        let _ = watcher.join();
        let status = child.lock().ok().and_then(|mut child| child.wait().ok());
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".to_owned());
        }
        if let Some(failure) = failure {
            return Err(failure);
        }
        match closing {
            Some(closing) => Ok(closing),
            None => {
                let mut said = String::new();
                if let Some(mut stderr) = stderr {
                    let _ = std::io::Read::read_to_string(&mut stderr, &mut said);
                }
                Err(format!(
                    "Claude Code ended without finishing ({}): {}",
                    status.map_or_else(|| "no status".to_owned(), |status| status.to_string()),
                    said.lines().last().unwrap_or("").trim()
                ))
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn habis_tools_write_only_into_the_new_project() {
        let config = mcp_config(
            Path::new("/Applications/Habi.app/Contents/MacOS/habi"),
            Path::new("/p/Edit"),
            Path::new("/p/Edit/autoedit"),
            None,
        );
        let habi = &config["mcpServers"]["habi"];
        assert_eq!(habi["args"], json!(["--mcp", "headless"]));
        assert_eq!(habi["env"]["HABI_MCP_ROOTS"], "/p/Edit");
        assert_eq!(
            config["mcpServers"]["habi_assets"]["args"][1],
            "/p/Edit/autoedit"
        );
    }
}
