package dev.mcrate.android

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.widget.Toast

internal data class LinkImport(val source: ImportSource) : Destination {
    override val title = source.title
}

/// Стороннему сайту передаём только фиксированный адрес, без данных Mcrate и содержимого плейлиста.
internal fun ImportSource.exportUrl(): String? {
    val path = when (this) {
        ImportSource.Spotify -> return "https://exportify.net/"
        ImportSource.SoundCloud -> "soundcloud"
        ImportSource.Youtube -> "youtube-music"
        ImportSource.Apple -> "apple-music"
        ImportSource.Amazon -> "amazon-music"
        ImportSource.Tidal -> "tidal"
        ImportSource.Yandex -> "yandex-music"
        ImportSource.Deezer -> "deezer"
        else -> return null
    }
    return "https://www.tunemymusic.com/transfer/$path-to-file"
}

internal fun Context.launchExport(url: String) {
    try {
        startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addCategory(Intent.CATEGORY_BROWSABLE))
    } catch (_: ActivityNotFoundException) {
        Toast.makeText(this, "Не найден браузер для экспорта CSV", Toast.LENGTH_LONG).show()
    }
}
