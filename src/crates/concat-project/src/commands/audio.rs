// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah
// SPDX-FileCopyrightText: 2026 Exoasia Innovation Hub

//! Taking a video's sound out onto its own lane, and putting it back;
//! and lowering the rest of the sound under a voice.
//!
//! One arm per command, exactly as [`super::apply`] routes them here;
//! everything these arms share lives in the parent module.

use super::*;

/// Applies one of this module's commands. Any other is a routing error.
pub(super) fn apply(
    project: &mut Project,
    mint: &mut IdMint,
    command: Command,
) -> Result<Outcome, CommandError> {
    match command {
        Command::DetachAudio { clip_id } => {
            // What comes off, as `(stream, name)`: one sound clip per audio
            // track when the file lists several - a recording that kept the
            // desktop and the microphone apart stays apart, each on a lane
            // of its own - else the one stream the video clip was playing.
            let sounds: Vec<(Option<u32>, String)> = {
                let timeline = project.active();
                let Some(clip) = timeline.clip(&clip_id) else {
                    return Ok(Outcome::default());
                };
                let media = project.media_by_id(&clip.media_id);
                let has_audio = clip.kind == ClipKind::Video
                    && clip.muted != Some(true)
                    && media.is_some_and(|media| media.has_audio)
                    && !timeline
                        .clips
                        .iter()
                        .any(|other| other.detached_from.as_deref() == Some(clip_id.as_str()));
                if !has_audio {
                    return Ok(Outcome::default());
                }
                match media {
                    Some(media) if media.audio_tracks.len() > 1 => media
                        .audio_tracks
                        .iter()
                        .enumerate()
                        .map(|(position, track)| {
                            let label = if track.title.is_empty() {
                                format!("Track {}", position + 1)
                            } else {
                                track.title.clone()
                            };
                            (Some(track.index), format!("{} · {label}", clip.name))
                        })
                        .collect(),
                    _ => vec![(clip.audio_stream, clip.name.clone())],
                }
            };

            let timeline = project.active_mut();
            let clip = timeline.clip(&clip_id).expect("checked above").clone();
            let mut first_sound = None;
            for (stream, name) in sounds {
                // A lane free for the whole span, or a fresh one. Each sound
                // placed takes its lane, so the next looks past it.
                let track_id = {
                    let end = clip.start + clip.duration;
                    let free = timeline.tracks.iter().find(|track| {
                        !timeline.clips.iter().any(|other| {
                            other.track_id == track.id
                                && other.start < end
                                && clip.start < other.start + other.duration
                        })
                    });
                    match free {
                        Some(track) => track.id.clone(),
                        None => {
                            let id = mint.next("t");
                            timeline.tracks.push(Track {
                                id: id.clone(),
                                visible: true,
                                muted: false,
                                extra: Default::default(),
                            });
                            id
                        }
                    }
                };

                let mut sound = clip.clone();
                sound.id = mint.next("c");
                sound.track_id = track_id;
                sound.name = name;
                sound.kind = ClipKind::Audio;
                sound.video_effects = Vec::new();
                sound.transition_in = None;
                sound.detached_from = Some(clip_id.clone());
                sound.muted = None;
                sound.audio_stream = stream;
                first_sound.get_or_insert_with(|| sound.id.clone());
                timeline.clips.push(Arc::new(sound));
            }

            let video = timeline.clip_mut(&clip_id).expect("still present");
            video.muted = Some(true);
            video.filters = Vec::new();
            Ok(Outcome {
                created_id: first_sound,
                applied: true,
            })
        }

        Command::ReattachAudio { clip_id } => {
            let timeline = project.active_mut();
            let Some(clip) = timeline.clip(&clip_id) else {
                return Ok(Outcome::default());
            };
            let video_id = match (&clip.kind, &clip.detached_from) {
                (ClipKind::Audio, Some(source)) => source.clone(),
                _ => clip.id.clone(),
            };
            if timeline.clip(&video_id).is_none() {
                return Ok(Outcome::default());
            }
            let sounds: Vec<Clip> = timeline
                .clips
                .iter()
                .filter(|other| other.detached_from.as_deref() == Some(video_id.as_str()))
                .map(|other| Clip::clone(other))
                .collect();
            if sounds.is_empty() {
                return Ok(Outcome::default());
            }
            // A set, not a Vec: the retain below tests every clip on the
            // timeline against it.
            let doomed: HashSet<String> = sounds.iter().map(|sound| sound.id.clone()).collect();
            timeline.clips.retain(|other| !doomed.contains(&other.id));
            let video = timeline.clip_mut(&video_id).expect("checked above");
            video.muted = None;
            video.filters = sounds[0].filters.clone();
            // Reaching here means at least one sound clip was deleted.
            Ok(Outcome {
                created_id: None,
                applied: true,
            })
        }

        Command::DuckUnder { track_id, depth_db } => {
            let timeline = project.active_mut();
            if !timeline.tracks.iter().any(|track| track.id == track_id) {
                return Ok(Outcome::default());
            }
            let spans = voice_spans(
                timeline
                    .clips
                    .iter()
                    .filter(|clip| clip.track_id == track_id && sounds(clip))
                    .map(|clip| (clip.start, clip.start + clip.duration)),
            );
            let gain = 10f64.powf(-depth_db.clamp(0.0, 40.0) / 20.0);
            let mut applied = false;
            for shared in timeline
                .clips
                .iter_mut()
                .filter(|clip| clip.track_id != track_id && sounds(clip))
            {
                let keys = duck_keys(shared.start, shared.duration, shared.volume, gain, &spans);
                let ridden = shared.keys_on(KeyProperty::Volume).count();
                if ridden == 0 && keys.is_empty() {
                    // Copied only when it changes, so the undo history
                    // keeps sharing the clips the voice is nowhere near.
                    continue;
                }
                let clip = Arc::make_mut(shared);
                clip.clear_keys(KeyProperty::Volume);
                for &(at, value) in &keys {
                    clip.set_key(KeyProperty::Volume, at, value, KeyEase::default());
                }
                applied = true;
            }
            Ok(Outcome {
                created_id: None,
                applied,
            })
        }

        _ => unreachable!("commands::apply routes only this module's commands here"),
    }
}

/// Seconds the rest takes to go down before the voice comes in.
const DUCK_ATTACK: f64 = 0.3;

/// Seconds it takes to come back up after the voice stops.
const DUCK_RELEASE: f64 = 0.8;

/// Whether a clip is heard: sound, or footage carrying its own, unmuted.
fn sounds(clip: &Clip) -> bool {
    matches!(clip.kind, ClipKind::Audio | ClipKind::Video) && clip.muted != Some(true)
}

/// Where the voice is, as timeline spans in order, with every pause
/// shorter than [`DUCK_BRIDGE`] filled in.
fn voice_spans(spans: impl Iterator<Item = (f64, f64)>) -> Vec<(f64, f64)> {
    let mut spans: Vec<(f64, f64)> = spans.filter(|(start, end)| end > start).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (start, end) in spans {
        match merged.last_mut() {
            Some(last) if start - last.1 < DUCK_BRIDGE => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

/// The volume keys that duck one clip under `spans`: `(at, value)` with
/// `at` a fraction of the clip, its level `volume` outside the voice and
/// `volume * gain` under it, ramping down over [`DUCK_ATTACK`] before
/// each span and up over [`DUCK_RELEASE`] after. A ramp the clip's edge
/// cuts through gets a key at that edge, at the level the ramp has there.
/// Empty when the clip is nowhere near the voice.
pub(crate) fn duck_keys(
    start: f64,
    duration: f64,
    volume: f64,
    gain: f64,
    spans: &[(f64, f64)],
) -> Vec<(f64, f64)> {
    if duration <= 0.0 {
        return Vec::new();
    }
    let end = start + duration;
    let low = volume * gain;
    // The ride over the whole timeline, as points in time; spans further
    // apart than the bridge never have ramps that overlap.
    let ride: Vec<(f64, f64)> = spans
        .iter()
        .filter(|(from, to)| to + DUCK_RELEASE > start && from - DUCK_ATTACK < end)
        .flat_map(|&(from, to)| {
            [
                (from - DUCK_ATTACK, volume),
                (from, low),
                (to, low),
                (to + DUCK_RELEASE, volume),
            ]
        })
        .collect();
    if ride.is_empty() {
        return Vec::new();
    }
    let level = |t: f64| -> f64 {
        match ride.iter().position(|&(at, _)| at >= t) {
            Some(0) | None => volume,
            Some(next) => {
                let (t0, v0) = ride[next - 1];
                let (t1, v1) = ride[next];
                if t1 <= t0 {
                    v1
                } else {
                    v0 + (v1 - v0) * (t - t0) / (t1 - t0)
                }
            }
        }
    };
    let mut keys = Vec::new();
    let at = |t: f64| ((t - start) / duration).clamp(0.0, 1.0);
    if (level(start) - volume).abs() > 1e-9 {
        keys.push((0.0, level(start)));
    }
    keys.extend(
        ride.iter()
            .filter(|&&(t, _)| t > start && t < end)
            .map(|&(t, value)| (at(t), value)),
    );
    if (level(end) - volume).abs() > 1e-9 {
        keys.push((1.0, level(end)));
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF: f64 = 0.5;

    #[test]
    fn short_pauses_stay_down_and_long_ones_come_up() {
        let spans = voice_spans([(10.0, 12.0), (12.5, 14.0), (20.0, 22.0)].into_iter());
        assert_eq!(spans, vec![(10.0, 14.0), (20.0, 22.0)]);
    }

    #[test]
    fn a_clip_under_one_line_ramps_down_and_back() {
        let keys = duck_keys(0.0, 100.0, 1.0, HALF, &[(10.0, 20.0)]);
        let want = [(0.097, 1.0), (0.1, HALF), (0.2, HALF), (0.208, 1.0)];
        assert_eq!(keys.len(), want.len());
        for (got, want) in keys.iter().zip(want) {
            assert!((got.0 - want.0).abs() < 1e-9 && (got.1 - want.1).abs() < 1e-9);
        }
    }

    #[test]
    fn a_clip_starting_under_the_voice_starts_low() {
        let keys = duck_keys(15.0, 10.0, 0.8, HALF, &[(10.0, 20.0)]);
        let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9;
        assert!(near(keys[0], (0.0, 0.4)));
        assert!(near(keys[1], (0.5, 0.4)));
        assert!(near(keys[2], (0.58, 0.8)));
    }

    #[test]
    fn a_clip_cut_mid_ramp_keeps_the_level_the_ramp_has_there() {
        // The release runs 20.0 to 20.8; the clip ends at 20.4, half way.
        let keys = duck_keys(0.0, 20.4, 1.0, HALF, &[(10.0, 20.0)]);
        let (at, value) = *keys.last().unwrap();
        assert_eq!(at, 1.0);
        assert!((value - 0.75).abs() < 1e-9);
    }

    #[test]
    fn a_clip_away_from_the_voice_gets_no_keys() {
        assert!(duck_keys(30.0, 5.0, 1.0, HALF, &[(10.0, 20.0)]).is_empty());
    }
}
