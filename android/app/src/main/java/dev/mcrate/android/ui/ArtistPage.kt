package dev.mcrate.android

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import uniffi.mcrate_ffi.ArtistRelease
import uniffi.mcrate_ffi.CatalogException
import uniffi.mcrate_ffi.KnownArtist

internal data class ArtistPage(override val title: String, val source: String, val id: String?, val seed: Song? = null) : Destination {
    constructor(song: Song) : this(song.artist, song.source, song.artistId, song)
    fun sameArtist(other: ArtistPage) = source == other.source &&
        if (id != null && other.id != null) id == other.id else title.equals(other.title, ignoreCase = true)
}

internal data class ArtistAlbums(val albums: List<ArtistRelease>) : Destination { override val title = "Альбомы" }
internal data class ArtistReleasePage(override val title: String, val id: String) : Destination

/// Число строк на странице автора; полные списки открываются поверх неё без повторного запроса.
private const val PreviewSize = 3
internal data class ArtistSection<T>(val rows: List<T>, val loading: Boolean = false, val failed: Boolean = false)

/// Сбой одной части каталога не скрывает другие разделы и уже известные треки.
@Composable
private fun <T> section(id: String?, local: List<T>, attempt: Int, load: suspend (String) -> List<T>): ArtistSection<T> {
    if (id == null) return ArtistSection(local)
    val result by produceState(ArtistSection(local, loading = true), id, attempt) {
        value = value.copy(loading = true, failed = false)
        value = try { ArtistSection(load(id).ifEmpty { local }) }
            catch (_: CatalogException) { ArtistSection(local, failed = true) }
    }
    return result
}

@Composable
internal fun ArtistOverview(music: Music, page: ArtistPage, padding: PaddingValues, open: (Destination) -> Unit) {
    val local by produceState<KnownArtist?>(null, page) { value = music.app.knownArtist(page) }
    val known = local
    if (known == null) {
        LoadingRow(Modifier.fillMaxSize().padding(padding))
        return
    }
    var attempt by remember { mutableIntStateOf(0) }
    val id = page.id?.takeIf { page.source == "soundcloud" && it.isNotBlank() }
    val popular = section(id, remember(known) { known.popular.map { it.song() } }, attempt) { music.app.artistTracks(it, true) }
    val albums = section(id, known.albums, attempt, music.app::artistReleases)
    val tracks = section(id, remember(known) { known.tracks.map { it.song() } }, attempt) { music.app.artistTracks(it, false) }
    // Все три запроса стартуют параллельно, но показываем каталог одним кадром.
    if (popular.loading || albums.loading || tracks.loading) {
        LoadingRow(Modifier.fillMaxSize().padding(padding))
        return
    }
    LazyColumn(Modifier.fillMaxSize().testTag("artistPage"), contentPadding = padding) {
        artistSections(music, popular, albums, tracks, open)
        if (popular.failed || albums.failed || tracks.failed) item {
            Column(Modifier.padding(Metrics.gutter)) {
                Text("Часть каталога SoundCloud не загрузилась. Показаны доступные данные.")
                TextButton(onClick = { attempt++ }) { Text("Повторить") }
            }
        }
    }
}

internal fun LazyListScope.artistSections(
    music: Music, popular: ArtistSection<Song>, albums: ArtistSection<ArtistRelease>, tracks: ArtistSection<Song>,
    open: (Destination) -> Unit,
) {
    fun songs(title: String, section: ArtistSection<Song>, empty: String) {
        heading(title, section, empty) { open(Destination.Selection(Mix(title, section.rows))) }
        trackList(music, section.rows, title, limit = PreviewSize)
    }
    songs("Популярные треки", popular, "Пока нет данных о прослушиваниях")
    heading("Альбомы", albums, "Нет доступных альбомов") { open(ArtistAlbums(albums.rows)) }
    releases(albums.rows.take(PreviewSize), open)
    songs("Все треки", tracks, "Нет доступных треков")
}

private fun LazyListScope.heading(title: String, section: ArtistSection<*>, empty: String, showAll: () -> Unit) {
    item(key = title) {
        Column(Modifier.fillMaxWidth().padding(horizontal = Metrics.gutter, vertical = Metrics.inset)) {
            Row(Modifier.heightIn(min = Metrics.touch), verticalAlignment = Alignment.CenterVertically) {
                Text(title, Modifier.weight(1f), style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                if (section.rows.isNotEmpty()) {
                    TextButton(onClick = showAll, modifier = Modifier.testTag("all:$title")) { Text("Показать все") }
                }
            }
            if (section.rows.isEmpty()) Text(if (section.failed) "Не удалось загрузить" else empty,
                style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
internal fun ArtistAlbumList(page: ArtistAlbums, padding: PaddingValues, open: (Destination) -> Unit) {
    LazyColumn(Modifier.fillMaxSize(), contentPadding = padding) { releases(page.albums, open) }
}

private fun LazyListScope.releases(albums: List<ArtistRelease>, open: (Destination) -> Unit) {
    itemsIndexed(albums, key = { _, album -> "release:${album.id ?: album.title}" }) { index, album ->
        val top = if (index == 0) Metrics.gutter else 4.dp
        val bottom = if (index == albums.lastIndex) Metrics.gutter else 4.dp
        Card(onClick = {
            val id = album.id
            if (id != null) open(ArtistReleasePage(album.title, id))
            else open(Detail(CollectionKind.Albums, Mix(album.title, album.tracks.map { it.song() })))
        }, shape = RoundedCornerShape(top, top, bottom, bottom),
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 1.dp)) {
            Row(Modifier.padding(Metrics.gap), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Metrics.gap)) {
                Cover(album.cover, Modifier.size(Metrics.artwork))
                val kind = if (album.playlist) "Плейлист" else "Альбом"
                SongLabel(album.title, "$kind · Треков: ${album.count}", Modifier.weight(1f))
                Icon(Icons.Rounded.ChevronRight, null)
            }
        }
    }
}
