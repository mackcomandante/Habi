// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Exoasia Innovation Hub

//! What an editor would know about the footage before cutting it, read
//! before any model runs: how long each file is, what is said in it and
//! when, where it goes quiet, and a few frames of what it shows.
//!
//! The model gets this as one JSON document and a handful of pictures, so
//! it can plan the cut instead of discovering the footage one tool call at
//! a time. Habi's editing tools cannot hear or listen; this is how the
//! model learns what they cannot tell it.

use std::path::{Path, PathBuf};

use habi_host::AppDirs;
use serde_json::{Value, json};

/// The whisper model a brief transcribes with: multilingual, so Tagalog
/// and Taglish are heard as well as English, and small enough to run on a
/// laptop in about real time.
pub const WHISPER_MODEL: &str = "base";

/// Quieter than this, in dBFS, is silence.
pub const SILENCE_DB: f32 = -40.0;

/// Silence shorter than this, in seconds, is a breath, not dead air.
pub const MIN_SILENCE: f64 = 0.4;

/// Frames kept from each clip with a picture.
const FRAMES: usize = 4;

/// The brief of a set of files, written into `folder`: `brief.json` and
/// the frames beside it. `progress` hears a line as each file starts.
pub fn write(
    files: &[PathBuf],
    folder: &Path,
    dirs: &AppDirs,
    progress: &mut dyn FnMut(String),
) -> Result<Value, String> {
    std::fs::create_dir_all(folder)
        .map_err(|error| format!("could not make {}: {error}", folder.display()))?;
    let transcriber = habi_speech::transcribe::Transcriber::new();
    let mut ready = false;
    let mut entries = Vec::new();
    for (index, file) in files.iter().enumerate() {
        progress(format!("Reading {}", display_name(file)));
        let info = habi_media::probe(file).map_err(habi_host::media::describe)?;
        let duration = info.duration.map(|d| d.as_f64()).unwrap_or(0.0);
        let mut entry = json!({
            "file": file.display().to_string(),
            "name": display_name(file),
            "duration": round(duration),
        });
        if let Some(video) = &info.video {
            entry["video"] = json!({ "width": video.width, "height": video.height });
            entry["frames"] = json!(frames(file, duration, index, folder));
        }
        if info.audio.is_some() {
            entry["silences"] = match habi_media::peaks::extract(file, 20, None) {
                Ok(peaks) => json!(silences(&peaks.max, peaks.buckets_per_second)),
                Err(error) => json!(format!("could not read the sound: {error}")),
            };
            if !ready {
                progress("Preparing speech recognition".to_owned());
                transcriber
                    .download_model(dirs, WHISPER_MODEL, |_| {})
                    .map_err(|error| format!("the speech model could not be fetched: {error}"))?;
                ready = true;
            }
            progress(format!("Listening to {}", display_name(file)));
            let request = habi_speech::transcribe::TranscribeRequest {
                path: file.display().to_string(),
                audio_stream: None,
                source_start: 0.0,
                window: duration,
                model_id: WHISPER_MODEL.to_owned(),
                language: None,
            };
            entry["speech"] = match transcriber.transcribe(dirs, &request, |_| {}) {
                Ok(lines) => json!(
                    lines
                        .iter()
                        .map(|line| json!([round(line.start), round(line.end), line.text.trim()]))
                        .collect::<Vec<_>>()
                ),
                Err(error) => json!(format!("could not transcribe: {error}")),
            };
        }
        entries.push(entry);
    }
    let brief = json!({
        "about": "Each file: duration in seconds; speech as [start, end, words] in seconds \
                  from the file's start; silences as [start, end] stretches quieter than \
                  -40 dBFS; frames as pictures of what it shows, with the second each is from.",
        "files": entries,
    });
    let text = serde_json::to_string_pretty(&brief).unwrap_or_default();
    std::fs::write(folder.join("brief.json"), text)
        .map_err(|error| format!("could not write the brief: {error}"))?;
    Ok(brief)
}

/// A few frames spread over the clip, as JPEG files: `[second, path]`.
/// A frame that cannot be decoded is left out, not fatal: the clip's
/// words and timing still go in the brief.
fn frames(file: &Path, duration: f64, index: usize, folder: &Path) -> Vec<Value> {
    let path = file.display().to_string();
    (0..FRAMES)
        .filter_map(|n| {
            let second = duration * (n as f64 + 0.5) / FRAMES as f64;
            let frame = habi_host::media::still_at(&path, second, 480).ok()?;
            let bytes = habi_media::jpeg(&frame, 4).ok()?;
            let out = folder.join(format!("clip{}-frame{}.jpg", index + 1, n + 1));
            std::fs::write(&out, bytes).ok()?;
            Some(json!([round(second), out.display().to_string()]))
        })
        .collect()
}

/// Stretches where every bucket's peak is under [`SILENCE_DB`] for at
/// least [`MIN_SILENCE`] seconds, as `[start, end]`.
pub fn silences(peaks: &[f32], per_second: f32) -> Vec<[f64; 2]> {
    let floor = 10f32.powf(SILENCE_DB / 20.0);
    let seconds = |bucket: usize| f64::from(bucket as f32 / per_second);
    let mut found = Vec::new();
    let mut start = None;
    for (bucket, peak) in peaks.iter().chain(std::iter::once(&1.0)).enumerate() {
        match (peak.abs() < floor, start) {
            (true, None) => start = Some(bucket),
            (false, Some(from)) => {
                if seconds(bucket) - seconds(from) >= MIN_SILENCE {
                    found.push([round(seconds(from)), round(seconds(bucket))]);
                }
                start = None;
            }
            _ => {}
        }
    }
    found
}

fn display_name(file: &Path) -> String {
    file.file_name().map_or_else(
        || file.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Hundredths of a second: enough for a cut, short enough to read.
fn round(seconds: f64) -> f64 {
    (seconds * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gap_between_two_tones_is_found_and_a_breath_is_not() {
        // 20 buckets a second: one second of tone, a second of silence,
        // a breath of 0.2 s, then tone to the end.
        let mut peaks = vec![0.5; 20];
        peaks.extend(vec![0.0; 20]);
        peaks.extend(vec![0.5; 10]);
        peaks.extend(vec![0.001; 4]);
        peaks.extend(vec![0.5; 10]);
        assert_eq!(silences(&peaks, 20.0), vec![[1.0, 2.0]]);
    }

    #[test]
    fn silence_running_to_the_end_is_found() {
        let mut peaks = vec![0.5; 20];
        peaks.extend(vec![0.0; 30]);
        assert_eq!(silences(&peaks, 20.0), vec![[1.0, 2.5]]);
    }

    #[test]
    fn a_file_of_tone_has_no_silence() {
        assert!(silences(&[0.3; 100], 20.0).is_empty());
    }
}
