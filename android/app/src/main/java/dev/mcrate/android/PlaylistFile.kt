package dev.mcrate.android

import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.util.JsonReader
import android.util.JsonToken
import androidx.core.content.FileProvider
import androidx.core.content.IntentCompat
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.net.URI
import java.util.UUID

class PlaylistProvider : FileProvider()

private const val FORMAT = "mcrate.playlist"
private const val MAX_TRACKS = 5000
private val onlineId = Regex("soundcloud:[1-9][0-9]{0,19}|youtube-music:[a-zA-Z0-9_-]{11}")
private val authorId = Regex("[a-zA-Z0-9_-]{1,128}")
private val artworkHosts = setOf("i1.sndcdn.com", "i2.sndcdn.com", "i.ytimg.com", "img.youtube.com", "lh3.googleusercontent.com", "lh3.ggpht.com")

// Не разрешаем присланному JSON открывать произвольные URL, content:// и файлы устройства.
private fun artwork(url: String?): String? = url?.takeIf {
    it.length <= 2048 && runCatching {
        val uri = URI(it)
        uri.scheme == "https" && uri.rawAuthority in artworkHosts && uri.query == null && uri.fragment == null
    }.getOrDefault(false)
}

internal data class PlaylistFile(val name: String, val songs: List<Song>) {
    fun encode(): ByteArray {
        require(songs.size in 1..MAX_TRACKS)
        val tracks = JSONArray()
        for (song in songs) {
            val row = JSONObject().put("title", song.title.take(1024)).put("artist", song.artist.take(1024))
                .put("durationMs", song.duration)
            if (onlineId.matches(song.id)) {
                row.put("id", song.id).put("cover", artwork(song.cover))
                    .put("artistId", song.artistId?.takeIf(authorId::matches)).put("album", song.album?.take(512))
            }
            tracks.put(row)
        }
        val output = JSONObject().put("format", FORMAT).put("version", 1).put("name", name.take(120))
            .put("tracks", tracks).toString().toByteArray()
        require(output.size <= MAX_LIST_BYTES)
        return output
    }

    companion object {
        fun decode(bytes: ByteArray): PlaylistFile {
            require(bytes.size <= MAX_LIST_BYTES)
            val songs = mutableListOf<Song>()
            var name = "Импорт"
            var format = ""
            var version = 0
            // Читаем по одному треку, не строим дерево из произвольного внешнего JSON.
            JsonReader(bytes.inputStream().reader()).use { reader ->
                reader.beginObject()
                while (reader.hasNext()) when (reader.nextName()) {
                    "format" -> format = reader.nextString()
                    "version" -> version = reader.nextInt()
                    "name" -> name = reader.nextString().trim().take(120).ifBlank { "Импорт" }
                    "tracks" -> {
                        reader.beginArray()
                        while (reader.hasNext()) {
                            require(songs.size < MAX_TRACKS)
                            songs.add(reader.readSong())
                        }
                        reader.endArray()
                    }
                    else -> reader.skipValue()
                }
                reader.endObject()
                require(reader.peek() == JsonToken.END_DOCUMENT)
            }
            require(format == FORMAT && version == 1 && songs.isNotEmpty())
            return PlaylistFile(name, songs)
        }
    }
}

private fun JsonReader.readSong(): Song {
    val fields = mutableMapOf<String, String>()
    beginObject()
    while (hasNext()) when (val key = nextName()) {
        "title", "artist", "id", "album", "cover", "durationMs", "artistId" -> fields[key] = nextString()
        else -> skipValue()
    }
    endObject()
    val id = fields["id"].orEmpty()
    require(id.isEmpty() || onlineId.matches(id))
    val title = fields.getValue("title").trim().take(1024)
    require(title.isNotEmpty())
    return Song(id, title, fields.getValue("artist").take(1024), artwork(fields["cover"]),
        fields["durationMs"]?.toLong()?.coerceIn(0, 604800000) ?: 0, fields["album"]?.take(512),
        fields["artistId"]?.takeIf(authorId::matches))
}

internal fun Context.playlistIntent(list: PlaylistFile): Intent {
    val directory = File(cacheDir, "shared-playlists")
    val expiry = System.currentTimeMillis() - 24 * 60 * 60 * 1000L
    directory.listFiles()?.filter { it.lastModified() < expiry }?.forEach { it.deleteRecursively() }
    val folder = File(directory, UUID.randomUUID().toString())
    check(folder.mkdirs())
    val label = list.name.filter { it.isLetterOrDigit() || it in " -_" }.trim().take(48).ifBlank { "Mcrate" }
    val file = File(folder, "$label.mcrate.json")
    file.writeBytes(list.encode())
    val uri = FileProvider.getUriForFile(this, "$packageName.playlists", file)
    return Intent(Intent.ACTION_SEND).apply {
        type = "application/json"
        putExtra(Intent.EXTRA_STREAM, uri)
        clipData = ClipData.newRawUri(label, uri)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }
}

internal fun Intent.playlistUri(): Uri? = when (action) {
    Intent.ACTION_VIEW -> data
    Intent.ACTION_SEND -> IntentCompat.getParcelableExtra(this, Intent.EXTRA_STREAM, Uri::class.java) ?: clipData?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.uri
    else -> null
}?.takeIf { it.scheme == "content" }
