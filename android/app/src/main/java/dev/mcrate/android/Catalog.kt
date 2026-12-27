package dev.mcrate.android

import uniffi.mcrate_ffi.CatalogException
import uniffi.mcrate_ffi.SongInfo

internal data class Song(
    val id: String, val title: String, val artist: String, val cover: String?, val duration: Long,
    val album: String? = null, val artistId: String? = null, val genres: List<String> = emptyList(),
) {
    val source: String get() = if (id.startsWith("youtube-music:")) "youtube" else id.substringBefore(':')
    fun info() = SongInfo(id, title, artist, cover, duration, album, artistId, genres)
}

internal fun String.providerKey() = if (this == "youtube") "youtube-music" else this

internal fun SongInfo.song() = Song(id, title, artist, cover, durationMs, album, artistId, genres)

internal data class SearchState(
    val tracks: List<Song> = emptyList(), val loading: Boolean = false, val error: String? = null,
    val query: String = "", val source: String = "soundcloud", val suggestions: List<String> = emptyList(),
)

internal fun CatalogException.userMessage(): String = when (this) {
    is CatalogException.Network -> "Нет ответа сервиса. Проверьте подключение и повторите запрос."
    is CatalogException.Authorization -> "Сервис запрашивает вход или подтверждение на сайте."
    is CatalogException.Protected -> "Сервис отдаёт этот трек только с DRM."
    else -> "Сервис не предоставил доступные данные. Попробуйте другой трек или источник."
}
