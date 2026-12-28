# ReplayMod 2.6.28 feature by feature

Status: **yes**, **other way** (same result, done differently), **no** (with what the game would need).

| Feature | Status | Notes |
| --- | --- | --- |
| Automatic recording, per singleplayer and server | yes | |
| Start and stop while playing | yes | ReplayMod marks the parts; the game can start a recording at any time |
| Pause and resume recording | other way | Marked with ReplayMod's own cut markers and skipped in playback |
| Indicator, notifications, markers while recording | yes | |
| Length and size limit | added | Not in ReplayMod |
| Viewer: list, thumbnail, date, length, size, version, server | yes | Dates are UTC |
| Rename a recording | other way | The name is kept by the mod. Needs a host call to rename a recording |
| Delete a recording | other way | Leaves the list only. Needs a host call to delete a recording |
| Rename dialog after recording, crash recovery | no / by the game | The game recovers interrupted recordings itself |
| Editor: cut | other way | Skipped in playback; the file isn't rewritten |
| Editor: split into files | no | Needs a host call that writes recordings |
| Play, pause, speed 0.1 to 8, jumping | yes | |
| Quick Mode, entity tracker | no | Needs packet reads. Spectator keyframes follow the live entity instead |
| Classic and vanilla-ish camera, roll | yes | |
| Spectate entities, player overview, hide players, remember | yes | |
| Ambient lighting | yes | The game's fullbright |
| Position, time and spectator keyframes | yes | |
| Catmull-Rom (alpha), cubic, linear, per keyframe | yes | |
| Drag, edit, delete, undo, redo, zoom, scroll | yes | |
| Synchronize timelines, automatic synchronizing | yes | |
| Path preview | yes | |
| Keyframe repository with copy and paste | yes | Pastes into any replay; not through the system clipboard, which sandboxed mods don't have |
| Event markers: name, move, delete, jump | yes | |
| Default, stereoscopic, cubic, equirectangular rendering | yes | |
| ODS rendering | other way | Eight directions for each eye, not one for each column |
| Resolution, frame rate, bitrate, presets, anti-aliasing | yes | Built-in H.264, constrained baseline |
| WebM, lossless MKV, custom command | no | Needs an outside program, which a sandboxed mod can't start |
| PNG and OpenEXR sequence | yes | OpenEXR has no depth layer |
| Name tags, stabilize camera, chroma key, 360° metadata, spherical FOV | yes | Spherical FOV is in the saved settings only |
| Depth map, alpha channel, Blender export | no | Needs the depth buffer; Blender export is off in ReplayMod itself since Minecraft 1.15 |
| Export camera path | yes | glTF |
| Render queue, over several replays | yes | |
| Pause, progress, estimate, cancel | yes | Shown in the window's title, so it isn't in the picture |
| Advanced screenshots | yes | "Picture" in the render settings, in every projection |
| YouTube upload | no | |

## Entities in rendered videos

The game moves other entities on its own 20 steps a second, by the wall clock, also while a replay is paused. A render
moves the replay to each frame's moment, so between two of those steps entities stand still. The game's own exporter does
not have this limit, but runs only in a client started with `--offscreen` (`check_mod_export_start` in
`crates/horizon-client/src/game/modding/native_export.rs`). Allowing it in a window would lift this and most speed limits.
