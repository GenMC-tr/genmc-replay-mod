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
| Buttons in the main and pause menus | yes | |
| Rename, delete a recording | yes, from game 26.4.1-3 | An older game: the name and the list are the mod's, the file stays |
| Delete several recordings at once | yes | |
| Render several recordings at once from the list | no | The queue takes camera paths of several replays, each added from its own replay |
| Rename dialog after recording | yes | At the title screen; can be turned off |
| Crash recovery | by the game | The game recovers interrupted recordings itself |
| Editor: cut and split into new files | yes, from game 26.4.1-3 | The source stays. Cut parts are also skipped in playback, in any game |
| Settings page in the mod | yes | Also in Options > Mods |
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
| Name tags, stabilize camera, chroma key, 360° metadata, spherical FOV | yes | |
| Depth map, alpha channel, Blender export | no | Needs the depth buffer; Blender export is off in ReplayMod itself since Minecraft 1.15 |
| Export camera path | yes | glTF |
| Render queue, over several replays | yes | All of it or one video |
| Rendered videos with sizes, delete | added | Not in ReplayMod |
| Pause, progress, estimate, cancel | yes | Shown in the window's title, so it isn't in the picture, and in the panel while paused |
| Advanced screenshots | yes | "Picture" in the render settings, in every projection |
| YouTube upload | no | |

## How deleting, renaming and cutting reach the game

The mod API only lists and opens recordings, and a sandboxed mod that calls anything a game lacks isn't loaded there. So
the mod writes `recordings-request.json` in its data folder, and GenMC's game (26.4.1-3 and later) answers in
`recordings-reply.json` (`src/mail.rs`). A game that doesn't answer keeps the mod's own ways.

## Entities in rendered videos

The game moves other entities on its own 20 steps a second, by the wall clock, also while a replay is paused. A render
moves the replay to each frame's moment, so between two of those steps entities stand still. The game's own exporter does
not have this limit, but runs only in a client started with `--offscreen` (`check_mod_export_start` in
`crates/horizon-client/src/game/modding/native_export.rs`). Allowing it in a window would lift this and most speed limits.
