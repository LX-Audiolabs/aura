# aura-lv2

LV2 wrapper for [AURA](https://github.com/LX-Audiolabs/aura). **WIP** — Linux
only, not a product ship path.

**Reduced subset:** first `bus_layouts()` entry only; no full latency/tail/
presets/transport parity with CLAP. See crate docs.

Audio blocks above 8192 frames process in bounded chunks. Control ports update
once per host block; MIDI timestamps retain their position within that block.
Event overflow replaces the partial stream with all-sound-off and all-notes-off
on every MIDI channel, subject to host output capacity.

Enable via `aura = { features = ["lv2"] }`.

License: GPL-3.0-or-later.
