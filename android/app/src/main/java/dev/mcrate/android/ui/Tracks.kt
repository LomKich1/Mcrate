package dev.mcrate.android

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.widget.Toast
import androidx.compose.animation.*
import androidx.compose.animation.core.animateDp
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.OpenInNew
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage

/// Действия над песнями всегда проходят через приложение, включая запуск текущей строки.
internal class Music(
    val app: McrateApplication,
    val library: LibraryState,
    val playback: Playback,
    val current: Song?,
    val likedIds: Set<String>,
)

internal fun sourceName(source: String) = when (source) {
    "soundcloud" -> "SoundCloud"
    "youtube" -> "YouTube Music"
    else -> "На устройстве"
}

/// Время Media3 и модели — в миллисекундах; неизвестную длину потока не выдаём за ноль.
internal fun timestamp(ms: Long): String {
    if (ms < 0) return "–:––"
    val seconds = ms / 1000
    val minutes = seconds / 60
    val prefix = if (minutes >= 60) "${minutes / 60}:${(minutes % 60).toString().padStart(2, '0')}" else "$minutes"
    return "$prefix:${(seconds % 60).toString().padStart(2, '0')}"
}

/// Единый список для поиска, главной и всех видов коллекции. История может повторять mediaId.
internal fun LazyListScope.trackList(music: Music, tracks: List<Song>, section: String) {
    itemsIndexed(tracks, key = { index, song -> "$section:$index:${song.id}" }, contentType = { _, _ -> "song" }) { _, song ->
        val colors = MaterialTheme.colorScheme
        val current = song.id == music.playback.item?.mediaId
        val highlight = if (current) colors.primary.copy(.11f) else Color.Transparent
        Row(Modifier.fillMaxWidth().padding(horizontal = Metrics.inset).pressAction("Слушать") { music.app.play(song) }
            .clip(RoundedCornerShape(Metrics.gutter)).background(highlight)
            .padding(start = Metrics.gap, top = Metrics.inset, bottom = Metrics.inset),
            verticalAlignment = Alignment.CenterVertically) {
            Cover(song.cover, Modifier.size(Metrics.artwork))
            SongLabel(song.title, song.artist.ifBlank { sourceName(song.source) },
                Modifier.weight(1f).padding(horizontal = Metrics.gap), current)
            if (current && music.playback.active) Icon(Icons.Rounded.Equalizer, "Играет", tint = colors.primary)
            else if (song.duration > 0) Text(timestamp(song.duration), style = MaterialTheme.typography.labelMedium,
                color = colors.onSurfaceVariant, maxLines = 1)
            if (song.source == "youtube") OpenYouTube(song)
            LikeButton(music, song)
        }
    }
}

/// Внешний проигрыватель — отдельное действие, обычное касание строки запускает Media3.
@Composable
private fun OpenYouTube(song: Song) {
    val context = LocalContext.current
    IconButton(onClick = {
        val uri = Uri.Builder().scheme("https").authority("music.youtube.com").appendPath("watch")
            .appendQueryParameter("v", song.id.substringAfter(':')).build()
        try {
            context.startActivity(Intent(Intent.ACTION_VIEW, uri))
        } catch (_: ActivityNotFoundException) {
            Toast.makeText(context, "Нет приложения для открытия YouTube Music", Toast.LENGTH_SHORT).show()
        } catch (_: SecurityException) {
            Toast.makeText(context, "Открытие YouTube Music запрещено", Toast.LENGTH_SHORT).show()
        }
    }) { Icon(Icons.AutoMirrored.Rounded.OpenInNew, "Открыть в YouTube Music") }
}

@Composable
internal fun SongLabel(title: String, artist: String, modifier: Modifier, current: Boolean = false, large: Boolean = false) {
    val colors = MaterialTheme.colorScheme
    val type = MaterialTheme.typography
    Column(modifier) {
        Text(title.ifBlank { "Без названия" }, maxLines = if (large) 2 else 1, overflow = TextOverflow.Ellipsis,
            style = if (large) type.headlineSmall else type.titleMedium, fontWeight = FontWeight.Bold,
            color = if (current) colors.primary else colors.onSurface)
        if (artist.isNotBlank()) Text(artist, maxLines = 1, overflow = TextOverflow.Ellipsis,
            style = if (large) type.bodyLarge else type.bodyMedium, color = colors.onSurfaceVariant)
    }
}

@Composable
internal fun LikeButton(music: Music, song: Song) {
    val liked = song.id in music.likedIds
    val scale by animateFloatAsState(if (liked && !LocalReduceMotion.current) 1.12f else 1f, label = "Сердце")
    IconToggleButton(checked = liked, onCheckedChange = { music.app.toggleLike(song) }) {
        Icon(if (liked) Icons.Rounded.Favorite else Icons.Rounded.FavoriteBorder,
            if (liked) "Убрать из любимых" else "Добавить в любимые",
            Modifier.graphicsLayer { scaleX = scale; scaleY = scale },
            tint = if (liked) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/// Подложка остаётся видимой и при пустой ссылке, и при ошибке загрузки Coil.
@Composable
internal fun Cover(url: String?, modifier: Modifier, radius: Dp = Metrics.gap) {
    val colors = MaterialTheme.colorScheme
    Box(modifier.clip(RoundedCornerShape(radius)).background(
        Brush.linearGradient(listOf(colors.primaryContainer, colors.secondaryContainer))),
        contentAlignment = Alignment.Center) {
        Icon(Icons.Rounded.MusicNote, null, Modifier.fillMaxSize(.52f), tint = colors.onPrimaryContainer)
        if (!url.isNullOrBlank()) AsyncImage(model = url, contentDescription = null,
            modifier = Modifier.matchParentSize(), contentScale = ContentScale.Crop)
    }
}

@Composable
internal fun PlayerCover(music: Music, modifier: Modifier, radius: Dp = Metrics.gap) {
    val url = music.current?.cover ?: music.playback.item?.mediaMetadata?.artworkUri?.toString()
    if (LocalReduceMotion.current || !LocalAppearance.current.coverMorph) {
        Cover(url, modifier, radius)
    } else MorphCover(url, modifier, radius)
}

/// При смене обложки края сходятся к кругу, затем раскрываются на новом изображении.
@Composable
private fun MorphCover(url: String?, modifier: Modifier, radius: Dp) {
    AnimatedContent(url, modifier, transitionSpec = {
        (fadeIn() + scaleIn(initialScale = .78f)) togetherWith (fadeOut() + scaleOut(targetScale = .78f))
    }, label = "Обложка") { cover ->
        val corner by transition.animateDp(label = "Угол обложки") { state ->
            if (state == EnterExitState.Visible) radius else radius * 6
        }
        Cover(cover, Modifier.fillMaxSize(), corner.coerceAtLeast(0.dp))
    }
}
