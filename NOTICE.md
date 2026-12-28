# Attribution / Atıf

GenMC Replay is free software under the GNU General Public License, version 3 or (at your option) any later
version. See [LICENSE](LICENSE). It is an unofficial port, not made or endorsed by the authors below.

| What | From | Licence |
| --- | --- | --- |
| Features, behaviour, defaults, keys, texts; the timeline, camera controllers, render settings and projections (`src/timeline.rs`, `src/camera.rs`, `src/state.rs`, `src/pages.rs`, `src/render/settings.rs`, `src/render/projection.rs`), rewritten in Rust | [ReplayMod](https://github.com/ReplayMod/ReplayMod) 2.6.28, commit `13ca34329be20fd3f3d2b2ccb4512c7d3f028871`, by CrushedPixel, johni0702 and the ReplayMod contributors | GPL-3.0 |
| Path interpolators in `src/timeline.rs`, rewritten in Rust | [ReplayStudio](https://github.com/ReplayMod/ReplayStudio), by johni0702 and contributors | GPL-3.0-or-later |
| English texts this mod's wording follows | [ReplayMod Translations](https://github.com/ReplayMod/Translations) | see that repository |
| H.264 CAVLC tables in `src/render/cavlc.rs` | [x264](https://www.videolan.org/developers/x264.html), Copyright (C) 2003-2024 x264 project | GPL-2.0-or-later |
| How the replay calls of the game are used; date and text helpers in `src/ui.rs` | [Replay Studio](https://github.com/Joansitoh/replay-studio), Copyright (c) 2026 Horizon contributors | MIT, below |

Changed by GenMC in December 2026: ported from Java to Rust and to the game's sandboxed mod API, with a
built-in H.264/MP4, PNG and OpenEXR writer in place of FFmpeg.

## MIT License (Replay Studio)

Copyright (c) 2026 Horizon contributors

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the Software without restriction, including without limitation the
rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit
persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the
Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE
WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
