# Mcrate — Development Instructions

## General Rules

- Always respond to the user in Russian. Keep responses concise and to the point.
- If you do not know something or are uncertain, especially regarding unofficial APIs, say so explicitly.
- Challenge incorrect assumptions and explain why they are incorrect.
- Explain unfamiliar functions and code constructs in comments. Define technical terms in parentheses when necessary.
- This file contains permanent instructions, not project history. Do not add dates, completed tasks, or explanations of past decisions. Put that information in commit messages or code comments.
- Update this file only when a rule changes.

## Core Principle: Engine First

Audio, queue, caching, storage, networking, and token-management logic belongs in the appropriate crates and must include tests.

`mcrate-app` is responsible for connecting components and rendering the UI.

If an engine method is missing, implement it in the engine rather than bypassing it in the UI.

If a request conflicts with this architecture, explain the conflict before writing code.

## Code Guidelines

- Keep functions under 60 lines. Longer functions are allowed only for rendering code or numerical loops, with an explanation in a `///` comment.
- Limit functions to 5–6 parameters. Use a struct when more parameters are needed.
- Keep Material 3 and Liquid Glass rendering in separate functions.
- Store theme values in `Theme`.
- Extract duplicated code into shared functions or components.
- Render track lists only through `components::track_list`.
- Use named constants for numeric values in rendering code. Document them with `///` comments.
- Use the narrowest appropriate visibility: `pub(crate)` or `pub(super)`.
- Use `crate::ui::...` for imports inside the UI.
- Write comments in Russian:
  - `//!` for module-level documentation.
  - `///` for `pub(crate)` items and constants.
  - Comments should explain why something is needed, not merely describe what the code does.
- Use `widgets::loading_indicator` for loading indicators in the UI.
- Use LF line endings.

## UI Architecture

- The central content pane (`content_pane`) is rounded once, in `view_host` (`ui/transition.rs`). Screens must not round its corners themselves.
- "Local Collection", "Downloaded", and "Liked" must share the page implemented in `ui/library.rs`, using `TrackCollectionKind`.
- Track collection lists must use the list produced by `McrateApp::filtered`. See `refresh_filter`.
- Add new track collections as variants of `TrackCollectionKind`, not as separate screens.
- Use `widgets::track_cover(ui, theme, rect, &track, radius)` for track covers. It handles missing or loading covers.
- Use `playlist_cover(.., (name, &collage_sample(&tracks)), radius)` for playlist and collection collages.
- Use `cover_tile` only for non-track items.
- Each egui context has its own texture cache. Never store textures in `ctx.data`: the main context's memory is copied to the background glass context every frame, and textures from another context cannot be displayed there. See `ui/widgets/cover_images.rs`.
- Check visual changes in both themes.

## Prohibited Changes and Operations

- Never write tokens or secrets to source code, the repository, logs, or error messages. This includes URLs containing sensitive query parameters such as `?...`.
- Store tokens only through `TokenStore`. Use fabricated tokens in tests.
- Never add music files to the repository.
- Do not change the order of rendering layers (`glide_begin` / `glide_end`, shields).
- Do not modify `ui.new_child`, `skip_ahead_auto_ids`, or `frame_time` without a clear need.
- Use `Id::unique` instead of `Id::new`.
- Do not add side effects to Liquid Glass page closures. They are called twice per frame.
- Never enable `with_seekable(true)` for MP4. It causes a decoder panic.
- Do not set a global `.timeout` for HTTP requests. Use only `connect_timeout` and `read_timeout`.
- Do not make provider network requests from `current_thread`. Use a shared, long-lived, multithreaded Tokio runtime.
- Never remove a track from the cache while it is playing, loading, or prepared.
- Refactoring must not change existing behavior or appearance.
- If you discover a bug during refactoring, describe it first. Fix it only after the user approves.
- Home carousels (`ui/home/carousel.rs`) reveal captions, the play button and arrows on hover.
- The Material 3 home screen is built from `HomeFeed` (`ui/home/feed.rs`); recommendation logic lives in `mcrate-core/src/home_feed.rs`.

## Verification

### Small Changes

For text, spacing, color, constant, or similarly small changes that do not alter function signatures:

- Do not install Rust.
- Do not run tests.
- Explicitly state: "Not verified by compilation."

### Major Changes

For new logic, multiple-file changes, new types, or signature changes, run:

```sh
sh tools/setup_rust.sh && . /home/claude/env.sh && timeout 290 cargo check -p <crate> --all-targets
```

If the command exceeds the 290-second limit, run the same command again.

### Tests

- Run tests only when logic has changed.
- Run tests only in the affected crate.
- One known failing test is `material3_presets_have_complete_readable_schemes`.

### Visual and Audio Verification

- The sandbox has no application window or GPU.
- Never claim to have verified appearance or audio playback in the sandbox.

If you are unsure whether a change is small or major, ask the user.

## File Delivery and Git Workflow

- Deliver changes as an archive containing only modified and newly created files.
- Preserve paths relative to the repository root.
- Do not include unchanged files or patches.
- List deleted files separately.
- After extracting the archive on Windows, the user should run:

```powershell
cargo clean -p <crate>
cargo build
```

- Work on the `main` branch only.
- Run `git pull` before starting work.
- After making changes, the user should:

```powershell
cargo build
git status
git add .
git commit -m "..."
git pull
git push
```

- Remind the user about this workflow once, at the end of the task. Do not repeat the reminder after every step.
- Never use `push --force` or `reset --hard` without explicit permission.
- Keep commits small.

## Code Search

- Read only files relevant to the current task.
- Search with `grep` first, then inspect the relevant code.
- Do not inspect `Cargo.lock` or `vendor/` unless necessary.
- For large tasks, Graphify may be used:

```sh
pip install graphifyy --break-system-packages -q
graphify extract . --code-only --cargo --no-label
graphify query "question" --budget 1500
```

- Never include `graphify-out/` in delivered archives.