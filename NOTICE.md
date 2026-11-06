# Notice

Habi is a modified version of **Concat**, the open-source video editor by
Jareer Abdullah ([github.com/jub0t/Concat](https://github.com/jub0t/Concat)),
copyright 2026 Jareer Abdullah and Concat contributors, released under the
GNU Affero General Public License, version 3 or later. Habi is distributed
under the same licence; see [LICENSE](LICENSE).

The copyright lines in each source file (`SPDX-FileCopyrightText`) are kept
as Concat wrote them, as the licence requires. Files Exoasia Innovation Hub
changed carry its own line beside them.

## What changed

Modified by Exoasia Innovation Hub, starting November 2026, from Concat
0.2.9 (commit `483c9d6a`):

- Renamed to Habi throughout: the app, its binary and crates, its settings
  folder (`app.habi.editor`, copied from Concat's on first launch) and its
  project file (`habi.json`; projects saved by Concat as `concat.json` open
  and keep their name).
- Habi's own look and icon.
- Voiceover upgrades: automatic ducking under the voice, clean-up on each
  take, and an export loudness target.
- Updates come from Habi's own releases.

## Still provided by Concat

Habi downloads its speech, voice and cutout models from Concat's model
release (`jub0t/Concat`, release `models-v1`) and its sound library from
`concatapp/assets`. Habi does not host copies of its own; those addresses
are kept so the features that need them keep working.

"Concat" and its logo are Jareer Abdullah's marks and are not used for
Habi; this notice names Concat only to say where Habi comes from.
