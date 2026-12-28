package dev.mcrate.android

import android.content.Context
import android.net.Uri
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.util.UriUtil
import androidx.media3.common.util.Util
import androidx.media3.database.StandaloneDatabaseProvider
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.ResolvingDataSource
import androidx.media3.datasource.TransferListener
import androidx.media3.datasource.cache.Cache
import androidx.media3.datasource.cache.CacheDataSource
import androidx.media3.datasource.cache.ContentMetadata
import androidx.media3.datasource.cache.ContentMetadataMutations
import androidx.media3.datasource.cache.LeastRecentlyUsedCacheEvictor
import androidx.media3.datasource.cache.SimpleCache
import androidx.media3.exoplayer.hls.HlsDataSourceFactory
import androidx.media3.exoplayer.hls.HlsMediaSource
import androidx.media3.exoplayer.hls.playlist.HlsMediaPlaylist
import androidx.media3.exoplayer.hls.playlist.HlsMultivariantPlaylist
import androidx.media3.exoplayer.hls.playlist.HlsPlaylist
import androidx.media3.exoplayer.hls.playlist.HlsPlaylistParser
import androidx.media3.exoplayer.hls.playlist.HlsPlaylistParserFactory
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.source.MediaSource
import androidx.media3.exoplayer.source.ProgressiveMediaSource
import androidx.media3.exoplayer.upstream.ParsingLoadable
import uniffi.mcrate_ffi.AudioLocation
import uniffi.mcrate_ffi.CatalogException
import java.io.File
import java.security.MessageDigest
import java.util.Base64
import java.util.concurrent.ConcurrentHashMap

/** Временный кэш плеера не владеет скачанными пользователем файлами. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
internal class PlaybackCache(private val context: Context) {
    private val upstream = DefaultDataSource.Factory(context)

    /** Только с потока ввода-вывода: открытие индекса и разрешение ссылки могут блокировать. */
    fun source(item: MediaItem, resolve: (String) -> AudioLocation): MediaSource {
        val cache = if (item.localConfiguration?.drmConfiguration == null) openCache(context) else null
        // mediaId содержит и провайдера, и его исходный идентификатор трека.
        val track = digest(item.mediaId)
        val key = "progressive:$track"
        if (cache != null && cache.complete(key)) {
            // Между проверкой и чтением LRU может вытеснить фрагмент. Тогда разрешаем адрес по требованию.
            val fallback = ResolvingDataSource.Factory(upstream) { spec ->
                val stream = try {
                    resolve(item.mediaId)
                } catch (error: CatalogException) {
                    throw StreamFailure(error.userMessage())
                }
                val uri = Uri.parse(stream.url)
                if (stream.hls || uri.scheme != "https" || Util.inferContentType(uri) != C.CONTENT_TYPE_OTHER) {
                    throw StreamFailure("Источник изменился. Выберите трек заново.")
                }
                spec.withUri(uri)
            }
            return progressive(item, cache, key, fallback)
        }

        val stream = resolve(item.mediaId)
        val uri = Uri.parse(stream.url)
        val resolved = item.buildUpon().setUri(uri)
            .setMimeType(if (stream.hls) MimeTypes.APPLICATION_M3U8 else null).build()
        if (cache == null || uri.scheme != "https") return DefaultMediaSourceFactory(upstream).createMediaSource(resolved)
        return when (Util.inferContentTypeForUriAndMimeType(uri, resolved.localConfiguration?.mimeType)) {
            C.CONTENT_TYPE_HLS -> hls(resolved, cache, track)
            C.CONTENT_TYPE_OTHER -> progressive(resolved, cache, key, upstream)
            else -> DefaultMediaSourceFactory(upstream).createMediaSource(resolved)
        }
    }

    private fun progressive(item: MediaItem, cache: Cache, key: String, network: DataSource.Factory): MediaSource {
        val data = cached(cache, network).setCacheKeyFactory { key }
        return ProgressiveMediaSource.Factory(data).createMediaSource(item)
    }

    private fun hls(item: MediaItem, cache: Cache, track: String): MediaSource {
        val segments = HlsSegments(track)
        val data = cached(cache, upstream)
        val factory = HlsDataSourceFactory { type ->
            when (type) {
                C.DATA_TYPE_MEDIA, C.DATA_TYPE_MEDIA_INITIALIZATION ->
                    SegmentSource(segments, data.createDataSource(), upstream.createDataSource())
                else -> upstream.createDataSource() // Манифесты, ключи шифрования и служебные запросы.
            }
        }
        return HlsMediaSource.Factory(factory).setPlaylistParserFactory(segments).createMediaSource(item)
    }

    private fun cached(cache: Cache, network: DataSource.Factory) = CacheDataSource.Factory()
        .setCache(cache).setUpstreamDataSourceFactory(network).setFlags(CacheDataSource.FLAG_IGNORE_CACHE_ON_ERROR)

    private fun Cache.complete(key: String): Boolean {
        val length = ContentMetadata.getContentLength(getContentMetadata(key))
        return length > 0 && isCached(key, 0, length)
    }

    fun size(): Long? = openCache(context)?.cacheSpace

    fun clear(): Long? {
        val cache = openCache(context) ?: return null
        for (key in cache.keys) {
            if (key.substringAfter(':').substringBefore(':') !in protectedTracks) cache.removeResource(key)
        }
        return cache.cacheSpace
    }

    // Без upstream: если LRU вытеснил фрагмент, нельзя склеивать разные версии записи.
    fun copyComplete(id: String, target: File): Boolean {
        val cache = openCache(context) ?: return false
        val key = "progressive:${digest(id)}"
        if (!cache.complete(key)) return false
        val length = ContentMetadata.getContentLength(cache.getContentMetadata(key))
        val data = CacheDataSource.Factory().setCache(cache).createDataSource()
        val spec = DataSpec.Builder().setUri("mcrate://offline/track").setKey(key).setLength(length).build()
        return try {
            androidx.media3.datasource.DataSourceInputStream(data, spec).use { input ->
                target.outputStream().use { input.copyTo(it) == length }
            }
        } catch (_: androidx.media3.datasource.DataSourceException) { false }
        catch (e: java.io.IOException) {
            if (cache.complete(key)) throw e
            false
        }
    }

    companion object {
        @Volatile private var protectedTracks = emptySet<String>()
        fun protect(ids: List<String>) { protectedTracks = ids.map(::digest).toSet() }

        const val MAX_BYTES = 512L * 1024 * 1024
        private var shared: Cache? = null

        /** SimpleCache блокирует каталог: экземпляр общий для всех перезапусков сервиса в процессе. */
        @Synchronized
        fun openCache(context: Context): Cache? {
            shared?.let { return it }
            var disk: SimpleCache? = null
            return try {
                disk = SimpleCache(File(context.cacheDir, "playback"), LeastRecentlyUsedCacheEvictor(MAX_BYTES),
                    StandaloneDatabaseProvider(context))
                disk.checkInitialization()
                PlaybackStorage(disk).also { shared = it }
            } catch (_: Exception) {
                disk?.release()
                null // При недоступности диска обычное сетевое воспроизведение остаётся доступно.
            }
        }
    }
}

/** Media3 иначе сохраняет в метаданных адрес после редиректа, который тоже может содержать подпись. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
private class PlaybackStorage(private val disk: Cache) : Cache by disk {
    override fun applyContentMetadataMutations(key: String, mutations: ContentMetadataMutations) {
        disk.applyContentMetadataMutations(key, ContentMetadataMutations.setRedirectedUri(mutations, null))
    }
}

/** Индекс живёт только вместе с источником. Не доверяем расширению файла или одному имени сегмента. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
private class HlsSegments(private val track: String) : HlsPlaylistParserFactory {
    private val keys = ConcurrentHashMap<Uri, String>()
    @Volatile private var encrypted = false

    fun key(uri: Uri): String? = if (encrypted) null else keys[uri]

    override fun createPlaylistParser() = observe(HlsPlaylistParser())

    override fun createPlaylistParser(master: HlsMultivariantPlaylist, previous: HlsMediaPlaylist?) =
        observe(HlsPlaylistParser(master, previous))

    private fun observe(parser: HlsPlaylistParser) = ParsingLoadable.Parser<HlsPlaylist> { uri, input ->
        parser.parse(uri, input).also { playlist ->
            if (playlist.tags.any { it.startsWith("#EXT-X-KEY:") || it.startsWith("#EXT-X-SESSION-KEY:") }) {
                encrypted = true
            } else if (playlist is HlsMediaPlaylist && playlist.hasEndTag && playlist.protectionSchemes == null) {
                index(playlist)
            }
        }
    }

    private fun index(playlist: HlsMediaPlaylist) {
        val variant = digest(Uri.parse(playlist.baseUri).resourceId())
        fun register(segment: HlsMediaPlaylist.Segment, id: String) {
            if (segment.drmInitData != null || segment.fullSegmentEncryptionKeyUri != null) return
            val uri = UriUtil.resolveToUri(playlist.baseUri, segment.url)
            if (uri.scheme != "https" || keys.containsKey(uri)) return
            // Диапазоны одного ресурса разделяет позиция DataSpec, включая повторные запросы после seek.
            keys.putIfAbsent(uri, "hls:$track:$variant:$id:${digest(uri.resourceId())}")
        }
        playlist.segments.forEachIndexed { index, segment ->
            val sequence = playlist.mediaSequence + index
            segment.initializationSegment?.let { register(it, "init:$sequence") }
            register(segment, "media:$sequence")
        }
    }
}

/** Media3 повторно использует один DataSource для разных сегментов. Выбор нужен на каждом open. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
private class SegmentSource(
    private val segments: HlsSegments,
    private val cached: DataSource,
    private val upstream: DataSource,
) : DataSource {
    private var current: DataSource? = null

    override fun addTransferListener(listener: TransferListener) {
        cached.addTransferListener(listener)
        upstream.addTransferListener(listener)
    }

    override fun open(dataSpec: DataSpec): Long {
        val key = segments.key(dataSpec.uri)
        current = if (key == null) upstream else cached
        return if (key == null) upstream.open(dataSpec) else cached.open(dataSpec.buildUpon().setKey(key).build())
    }

    override fun read(buffer: ByteArray, offset: Int, length: Int) = checkNotNull(current).read(buffer, offset, length)
    override fun getUri() = current?.uri
    override fun getResponseHeaders() = current?.responseHeaders.orEmpty()
    override fun close() {
        val source = current
        current = null
        source?.close()
    }
}

// Исключаем только временные параметры: номер сегмента или вариант нередко заданы в query.
private val signatureParameters = setOf("signature", "sig", "token", "expires", "policy", "key-pair-id", "hmac")

private fun Uri.resourceId(): String {
    val query = encodedQuery.orEmpty().split('&').filterNot {
        Uri.decode(it.substringBefore('=')).lowercase() in signatureParameters
    }.joinToString("&")
    return "$encodedAuthority$encodedPath?$query"
}

private fun digest(value: String): String = Base64.getUrlEncoder().withoutPadding()
    .encodeToString(MessageDigest.getInstance("SHA-256").digest(value.toByteArray()))
