# aura-vst3

Thin VST3 wrapper around AURA [`PluginLogic`](https://docs.rs/aura-core)
(Win/mac/Linux native ship path; not Wine). Enable via
`aura = { features = ["vst3"] }`.

Runtime ownership is nonblocking: overlapping processing or lifecycle calls
return failure immediately. Audio output is silenced on processing contention.
Latency and tail queries read atomic caches rather than accessing DSP state.
Event buffers are bounded; overflow silences audio, releases notes and reports
failure. Note-release delivery still depends on host output capacity.

License: GPL-3.0-or-later.
