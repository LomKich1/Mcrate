package dev.mcrate.android

import android.content.Context
import android.content.Intent
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.provider.OpenableColumns
import uniffi.mcrate_ffi.SongInfo
import java.io.File
import java.io.IOException
import java.util.UUID

/** Отсутствие тегов или обложки не должно мешать открытию самого документа. */
internal fun Context.readDocument(uri: Uri): SongInfo? {
    if (uri.scheme != "content") return null
    val name = try {
        contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }
    } catch (_: RuntimeException) {
        return null
    }
    val song = SongInfo("local:$uri", name?.takeIf { it.isNotBlank() } ?: "Аудиофайл", "", null, 0L, null, null, emptyList())
    val reader = MediaMetadataRetriever()
    try {
        reader.setDataSource(this, uri)
        reader.extractMetadata(MediaMetadataRetriever.METADATA_KEY_TITLE)?.takeIf { it.isNotBlank() }?.let { song.title = it }
        song.artist = reader.extractMetadata(MediaMetadataRetriever.METADATA_KEY_ARTIST).orEmpty()
        song.genres = listOfNotNull(reader.extractMetadata(MediaMetadataRetriever.METADATA_KEY_GENRE)?.takeIf { it.isNotBlank() })
        song.album = reader.extractMetadata(MediaMetadataRetriever.METADATA_KEY_ALBUM)?.takeIf { it.isNotBlank() }
        song.durationMs = reader.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull() ?: 0L
        reader.embeddedPicture?.takeIf { it.size <= MAX_COVER_BYTES }?.let { bytes ->
            val cover = File(cacheDir, "covers/${UUID.nameUUIDFromBytes(uri.toString().toByteArray())}.img")
            cover.parentFile?.mkdirs()
            cover.writeBytes(bytes)
            song.cover = Uri.fromFile(cover).toString()
        }
    } catch (_: RuntimeException) {
        // Некоторые поставщики документов не разрешают произвольное чтение для разбора тегов.
    } catch (_: IOException) {
        // Кэш необязателен.
    } finally {
        try { reader.release() } catch (_: IOException) { /* API 33+ */ }
    }
    return song
}

private const val MAX_COVER_BYTES = 8 * 1024 * 1024
