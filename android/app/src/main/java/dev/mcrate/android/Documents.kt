package dev.mcrate.android

import android.content.Context
import android.content.Intent
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.provider.OpenableColumns
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import uniffi.mcrate_ffi.SongInfo
import java.io.File
import java.io.IOException
import java.util.UUID

/** Отсутствие тегов или обложки не должно мешать открытию самого документа. */
internal fun Context.readDocument(uri: Uri, treeName: String? = null): SongInfo? {
    if (uri.scheme != "content") return null
    // Для дочернего документа достаточно одного разрешения на всё выбранное дерево.
    val name = treeName ?: try {
        contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }
    } catch (_: RuntimeException) {
        return null
    }
    val song = SongInfo("local:$uri", name?.takeIf { it.isNotBlank() } ?: "Аудиофайл", "", null, 0L, null, null, emptyList())
    val reader = MediaMetadataRetriever()
    var opened = false
    try {
        reader.setDataSource(this, uri)
        // Поставщик может отдать файл с аудиорасширением, но без звуковой дорожки.
        if (treeName != null && reader.extractMetadata(MediaMetadataRetriever.METADATA_KEY_HAS_AUDIO) != "yes") return null
        opened = true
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
        // Для выбранного вручную документа оставляем прежний резервный вариант без тегов.
        if (!opened && treeName != null) return null
    } catch (_: IOException) {
        if (!opened && treeName != null) return null // Ошибка записи обложки не отменяет импорт.
    } finally {
        try { reader.release() } catch (_: IOException) { /* API 33+ */ }
    }
    return song
}

private const val MAX_COVER_BYTES = 8 * 1024 * 1024

/// Один и тот же документ может быть выбран отдельно или через разные родительские папки.
internal fun documentKey(uri: Uri) = try {
    uri.authority to DocumentsContract.getDocumentId(uri)
} catch (_: IllegalArgumentException) { uri.authority to uri.toString() }

/// Повторная проверка после чтения тегов: другой импорт мог уже добавить документ через другой URI.
internal fun newDocuments(known: List<Song>, batch: List<SongInfo>): List<SongInfo> {
    val seen = known.mapTo(hashSetOf()) { documentKey(Uri.parse(it.id.removePrefix("local:"))) }
    return batch.filter { seen.add(documentKey(Uri.parse(it.id.removePrefix("local:")))) }
}

internal data class FolderEntry(val id: String, val name: String, val mime: String)
private val genericMime = setOf("", "application/octet-stream", "application/ogg")
private val audioExtensions = setOf("mp3", "flac", "wav", "wave", "m4a", "aac", "opus", "ogg", "oga", "amr", "aif", "aiff", "mka")

/// Обходим в ширину, закрывая курсор перед переходом в следующую папку. Ошибка в одной ветке не отменяет импорт.
internal fun scanAudio(root: String, children: (String) -> List<FolderEntry>, visit: (FolderEntry) -> Unit): Int {
    val pending = ArrayDeque(listOf(root))
    val seen = hashSetOf(root)
    var failed = 0
    while (pending.isNotEmpty()) {
        val folder = pending.removeFirst()
        val entries = try { children(folder) } catch (_: RuntimeException) { failed++; continue }
            catch (_: IOException) { failed++; continue }
        for (entry in entries) {
            if (!seen.add(entry.id)) continue
            when {
                entry.mime == Document.MIME_TYPE_DIR -> pending.addLast(entry.id)
                entry.mime.startsWith("audio/") || (entry.mime in genericMime &&
                    entry.name.substringAfterLast('.', "").lowercase() in audioExtensions) -> visit(entry)
            }
        }
    }
    return failed
}

internal fun Context.folderChildren(tree: Uri, id: String): List<FolderEntry> {
    val uri = DocumentsContract.buildChildDocumentsUriUsingTree(tree, id)
    val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE)
    return contentResolver.query(uri, columns, null, null, null)?.use { cursor ->
        buildList {
            while (cursor.moveToNext()) {
                val child = cursor.getString(0) ?: continue
                add(FolderEntry(child, cursor.getString(1).orEmpty(), cursor.getString(2).orEmpty()))
            }
        }
    } ?: throw java.io.FileNotFoundException()
}
