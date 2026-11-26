// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Exoasia Innovation Hub

//! What an auto edit can bring in besides the footage it was given: music
//! and sound from Habi's library, music and effects from HeyGen's
//! catalogue, and pictures made on this Mac by FLUX. Every file lands in
//! the run's own folder, so the project that uses it carries it.
//!
//! A tool is offered only when what it needs is here: HeyGen's command
//! line, the FLUX environment. A model is never told about one it cannot
//! use.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use habi_host::AppDirs;
use serde_json::{Value, json};

/// The FLUX model pictures are made with: small, quantised, Apache
/// licensed, and already cached where the venv uses it.
const FLUX_MODEL: &str = "mflux-community/flux2-klein-4b-mflux-q4";

/// One tool: its name, what it does, and its arguments' JSON Schema.
pub struct Spec {
    /// The tool's name.
    pub name: &'static str,
    /// What it does, for the model.
    pub description: &'static str,
    /// Its arguments' JSON Schema.
    pub schema: Value,
}

/// The asset tools for one run, and what they have handed out so far.
pub struct Assets {
    folder: PathBuf,
    dirs: AppDirs,
    heygen: Option<PathBuf>,
    flux: Option<PathBuf>,
    /// HeyGen tracks offered by a search, by id: only these may be fetched,
    /// so a model cannot have Habi download an address of its choosing.
    offered: HashMap<String, (String, String)>,
}

impl Assets {
    /// The tools for a run writing into `folder`. `flux` is the mflux
    /// environment's folder (the one with `bin/` in it), when one is set.
    pub fn new(folder: &Path, dirs: AppDirs, flux: Option<PathBuf>) -> Assets {
        let flux = flux
            .or_else(|| home().map(|home| home.join(".venvs/mflux")))
            .map(|venv| venv.join("bin/mflux-generate-flux2"))
            .filter(|binary| binary.is_file());
        Assets {
            folder: folder.to_owned(),
            dirs,
            heygen: on_path("heygen"),
            flux,
            offered: HashMap::new(),
        }
    }

    /// The tools this machine can run.
    pub fn specs(&self) -> Vec<Spec> {
        let mut specs = vec![
            Spec {
                name: "sounds_list",
                description: "Lists Habi's sound library: CC0 music, whooshes, impacts, risers and \
                              ambience, each with an id, name, category and duration. Optionally \
                              filtered by category (Music, Whoosh, Impact, Riser, Ambience).",
                schema: json!({
                    "type": "object",
                    "properties": { "category": { "type": "string" } },
                    "additionalProperties": false,
                }),
            },
            Spec {
                name: "sound_fetch",
                description: "Downloads one sound from Habi's library by its id and returns the \
                              local file path, ready for media_import.",
                schema: json!({
                    "type": "object",
                    "properties": { "id": { "type": "string" } },
                    "required": ["id"],
                    "additionalProperties": false,
                }),
            },
        ];
        if self.heygen.is_some() {
            specs.push(Spec {
                name: "music_search",
                description: "Searches HeyGen's catalogue of more than 10,000 music tracks (or \
                              sound effects) by a plain description of the mood, genre and \
                              tempo wanted, best match first. Returns ids to pass to music_fetch.",
                schema: json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "type": { "type": "string", "enum": ["music", "sound_effects"] },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 20 },
                    },
                    "required": ["query"],
                    "additionalProperties": false,
                }),
            });
            specs.push(Spec {
                name: "music_fetch",
                description: "Downloads a track a music_search returned, by its id, and returns \
                              the local file path, ready for media_import.",
                schema: json!({
                    "type": "object",
                    "properties": { "id": { "type": "string" } },
                    "required": ["id"],
                    "additionalProperties": false,
                }),
            });
        }
        if self.flux.is_some() {
            specs.push(Spec {
                name: "image_generate",
                description: "Makes a still picture on this Mac from a description, for B-roll \
                              or a graphic the footage lacks, and returns its file path, ready \
                              for media_import. Takes about a minute. Size defaults to the \
                              project's frame; keep both sides at most 1920.",
                schema: json!({
                    "type": "object",
                    "properties": {
                        "prompt": { "type": "string" },
                        "width": { "type": "integer", "minimum": 256, "maximum": 1920 },
                        "height": { "type": "integer", "minimum": 256, "maximum": 1920 },
                    },
                    "required": ["prompt"],
                    "additionalProperties": false,
                }),
            });
        }
        specs
    }

    /// Whether `name` is one of these tools.
    pub fn has(&self, name: &str) -> bool {
        self.specs().iter().any(|spec| spec.name == name)
    }

    /// Runs one tool. An error is the model's to read and work around.
    pub fn call(&mut self, name: &str, arguments: &Value) -> Result<Value, String> {
        let text = |key: &str| -> Result<String, String> {
            arguments
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| format!("`{key}` is required"))
        };
        match name {
            "sounds_list" => self.sounds_list(arguments.get("category").and_then(Value::as_str)),
            "sound_fetch" => self.sound_fetch(&text("id")?),
            "music_search" if self.heygen.is_some() => {
                let kind = arguments
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("music");
                let limit = arguments
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(8)
                    .clamp(1, 20);
                self.music_search(&text("query")?, kind, limit)
            }
            "music_fetch" if self.heygen.is_some() => self.music_fetch(&text("id")?),
            "image_generate" if self.flux.is_some() => {
                let side = |key: &str, default: u64| {
                    arguments
                        .get(key)
                        .and_then(Value::as_u64)
                        .unwrap_or(default)
                        .clamp(256, 1920)
                };
                self.image_generate(&text("prompt")?, side("width", 1920), side("height", 1080))
            }
            _ => Err(format!("there is no tool called {name}")),
        }
    }

    fn sounds_list(&self, category: Option<&str>) -> Result<Value, String> {
        let catalogue = habi_host::sounds::fetch_catalogue(&self.dirs)?
            .or_else(|| habi_host::sounds::cached_catalogue(&self.dirs));
        let Some(catalogue) = catalogue else {
            return Ok(
                json!({ "sounds": [], "note": "Habi's sound library is not published yet." }),
            );
        };
        let wanted = category.map(str::to_lowercase);
        let sounds: Vec<Value> = catalogue
            .sounds
            .iter()
            .filter(|sound| {
                wanted
                    .as_deref()
                    .is_none_or(|wanted| sound.category.to_lowercase() == wanted)
            })
            .map(|sound| {
                json!({
                    "id": sound.id,
                    "name": sound.name,
                    "category": sound.category,
                    "duration": sound.duration,
                })
            })
            .collect();
        Ok(json!({ "sounds": sounds }))
    }

    fn sound_fetch(&self, id: &str) -> Result<Value, String> {
        let catalogue = habi_host::sounds::cached_catalogue(&self.dirs)
            .ok_or("list the library with sounds_list first")?;
        let listed = catalogue
            .get(id)
            .ok_or_else(|| format!("the library has no sound {id}"))?;
        let cancel = AtomicBool::new(false);
        let cached = habi_host::sounds::fetch_sound(&self.dirs, listed, &cancel, &mut |_, _| {})?;
        // A copy in the run's folder, so the project carries its music.
        let path = self.folder.join("audio").join(safe_name(&listed.file));
        copy_into(&cached, &path)?;
        Ok(json!({ "path": path.display().to_string(), "duration": listed.duration }))
    }

    fn music_search(&mut self, query: &str, kind: &str, limit: u64) -> Result<Value, String> {
        let heygen = self.heygen.as_ref().ok_or("HeyGen is not installed")?;
        let output = Command::new(heygen)
            .args(["audio", "sounds", "list", "--query", query, "--type", kind])
            .args(["--limit", &limit.to_string()])
            .output()
            .map_err(|error| format!("could not run heygen: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "heygen could not search: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        let reply: Value = serde_json::from_slice(&output.stdout)
            .map_err(|error| format!("heygen answered something that is not JSON: {error}"))?;
        let items = reply
            .pointer("/data")
            .and_then(Value::as_array)
            .or_else(|| reply.as_array())
            .cloned()
            .unwrap_or_default();
        let tracks: Vec<Value> = items
            .iter()
            .filter_map(|item| {
                let id = item.get("id")?.as_str()?.to_owned();
                let name = item.get("name")?.as_str().unwrap_or("track").to_owned();
                let url = item.get("audio_url")?.as_str()?.to_owned();
                self.offered.insert(id.clone(), (name.clone(), url));
                Some(json!({
                    "id": id,
                    "name": name,
                    "description": item.get("description"),
                    "duration": item.get("duration"),
                    "score": item.get("score"),
                }))
            })
            .collect();
        Ok(json!({ "tracks": tracks }))
    }

    fn music_fetch(&self, id: &str) -> Result<Value, String> {
        let (name, url) = self
            .offered
            .get(id)
            .ok_or("fetch only a track a music_search returned")?;
        let response = habi_host::net::get(
            url,
            Duration::from_secs(15),
            Duration::from_secs(120),
            habi_host::net::Trust::System,
            &|request| request,
        )
        .map_err(|failure| format!("the track could not be downloaded: {failure}"))?;
        let extension = Path::new(url.split('?').next().unwrap_or(url))
            .extension()
            .and_then(|extension| extension.to_str())
            .filter(|extension| extension.len() <= 4)
            .unwrap_or("mp3");
        let path = self.folder.join("audio").join(format!(
            "{}-{}.{extension}",
            safe_name(name),
            safe_name(id)
        ));
        std::fs::create_dir_all(path.parent().unwrap_or(&self.folder))
            .map_err(|error| error.to_string())?;
        let mut file = std::fs::File::create(&path).map_err(|error| error.to_string())?;
        std::io::copy(&mut response.into_reader(), &mut file)
            .map_err(|error| format!("the track could not be saved: {error}"))?;
        Ok(json!({ "path": path.display().to_string() }))
    }

    fn image_generate(&self, prompt: &str, width: u64, height: u64) -> Result<Value, String> {
        let flux = self.flux.as_ref().ok_or("FLUX is not installed")?;
        // FLUX works in multiples of 16.
        let (width, height) = (width / 16 * 16, height / 16 * 16);
        let folder = self.folder.join("images");
        std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        let count = std::fs::read_dir(&folder).map_or(0, Iterator::count);
        let path = folder.join(format!("image-{}.png", count + 1));
        let output = Command::new(flux)
            .args(["--model", FLUX_MODEL, "--prompt", prompt])
            .args([
                "--width",
                &width.to_string(),
                "--height",
                &height.to_string(),
            ])
            .arg("--output")
            .arg(&path)
            .output()
            .map_err(|error| format!("could not run FLUX: {error}"))?;
        if !output.status.success() || !path.is_file() {
            return Err(format!(
                "FLUX could not make the picture: {}",
                String::from_utf8_lossy(&output.stderr)
                    .lines()
                    .last()
                    .unwrap_or("")
                    .trim()
            ));
        }
        Ok(json!({ "path": path.display().to_string(), "width": width, "height": height }))
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// `name` on `PATH`, or in the folders a Mac app launched from Finder does
/// not have on its `PATH` but a terminal user installs into.
pub(crate) fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let extra = home()
        .map(|home| {
            vec![
                home.join(".local/bin"),
                PathBuf::from("/opt/homebrew/bin"),
                PathBuf::from("/usr/local/bin"),
            ]
        })
        .unwrap_or_default();
    std::env::split_paths(&path)
        .chain(extra)
        .map(|folder| folder.join(name))
        .find(|candidate| candidate.is_file())
}

/// `name` with anything a file name should not carry replaced.
fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches(['-', '.']).to_owned();
    if cleaned.is_empty() {
        "file".to_owned()
    } else {
        cleaned.chars().take(60).collect()
    }
}

fn copy_into(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::copy(from, to)
        .map(|_| ())
        .map_err(|error| format!("could not copy {}: {error}", from.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_the_network_cannot_leave_the_folder() {
        assert_eq!(safe_name("../../etc/passwd"), "etc-passwd");
        assert_eq!(safe_name("Upbeat Lo-fi (Remix)"), "Upbeat-Lo-fi--Remix");
        assert_eq!(safe_name("///"), "file");
    }

    #[test]
    fn only_a_track_a_search_offered_can_be_fetched() {
        let scratch = tempfile::tempdir().unwrap();
        let dirs = AppDirs::under(scratch.path());
        let mut assets = Assets::new(scratch.path(), dirs, None);
        assets.heygen = Some(PathBuf::from("/bin/false"));
        let refused = assets
            .call("music_fetch", &json!({ "id": "anything" }))
            .unwrap_err();
        assert!(refused.contains("music_search"), "{refused}");
    }

    #[test]
    fn a_tool_that_is_not_installed_is_neither_offered_nor_run() {
        let scratch = tempfile::tempdir().unwrap();
        let mut assets = Assets::new(
            scratch.path(),
            AppDirs::under(scratch.path()),
            Some(scratch.path().join("no-venv")),
        );
        assets.heygen = None;
        assets.flux = None;
        assert!(!assets.has("image_generate") && !assets.has("music_search"));
        assert!(
            assets
                .call("image_generate", &json!({ "prompt": "x" }))
                .is_err()
        );
    }
}
