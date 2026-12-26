# mcrate-lyrics

Independent lyrics retrieval engine. This crate intentionally has no dependency on
`mcrate-app`, `egui`, or the music-provider crate.

## Built-in adapters

- **LRCLIB**: direct lookup by title/artist, catalog search, result-by-ID, plain and
  timestamped LRC text. No API key; requests identify Mcrate with a User-Agent.
- **Lyrics.ovh**: direct title/artist lookup. Plain text only; no typed search results.

## API shape

Create `LyricsEngine` with a source priority and provider instances. Use `fetch` when
the user explicitly selected a source, `search` / `fetch_match` for catalog selection,
or `fetch_first` for automatic fallback. The normalized `Lyrics` model keeps plain
and synchronized text separate and records the source.

Genius is intentionally not wired as a text provider yet. Its documented developer API
provides song metadata/search but does not expose full lyrics; retrieving full text from
Genius pages relies on unsupported scraping. Add a dedicated adapter only when a
supported integration is available. The engine's `LyricsProvider` trait is the extension
point, so this does not require moving provider logic into the app.

## Workspace integration

This milestone adds the crate to the Cargo workspace only. `mcrate-app` does not depend
on it yet; UI integration is a separate step after the engine API is reviewed.
