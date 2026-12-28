package dev.mcrate.android

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.widget.Toast
import androidx.compose.animation.*
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.media3.common.Player
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.PagerDefaults
import androidx.compose.foundation.pager.PagerState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.ui.platform.testTag
import kotlin.math.abs
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.ui.zIndex
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.selection.toggleable
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import kotlin.math.sin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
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
internal fun LazyListScope.trackList(music: Music, tracks: List<Song>, section: String, playlist: ULong? = null, limit: Int = tracks.size,
    onSelect: ((Song) -> Unit)? = null, likes: LikeMotion? = null, order: PlaylistOrder? = null) {
    // Превью ограничивает только строки, при запуске в очередь попадает вся секция.
    val rows = likes?.rows ?: if (limit < tracks.size) tracks.take(limit) else tracks
    itemsIndexed(rows, key = { index, song -> if (likes != null || order != null) "$section:${song.id}" else "$section:$index:${song.id}" }, contentType = { _, _ -> "song" }) { index, song ->
        val colors = MaterialTheme.colorScheme
        val current = song.id == music.playback.item?.mediaId
        val source = remember { MutableInteractionSource() }
        val progress = pressProgress(source)
        val inner = androidx.compose.ui.unit.lerp(4.dp, Metrics.gutter, progress.value.coerceIn(0f, 1f))
        val edges = if (likes?.leaving != null && likes.dust != null) tracks else rows
        @Composable fun corner(outer: Boolean): Dp {
            if (likes == null) return if (outer) Metrics.gutter else inner
            val radius by animateFloatAsState(if (outer) 1f else 0f,
                if (likes.leaving != null) tween(300) else tween(420, easing = likeRevealEasing), label = "Угол любимых")
            return androidx.compose.ui.unit.lerp(inner, Metrics.gutter, radius)
        }
        val top = corner(if (likes == null) index == 0 else song.id == edges.firstOrNull()?.id)
        val bottom = corner(if (likes == null) index == rows.lastIndex else song.id == edges.lastOrNull()?.id)
        val shape = RoundedCornerShape(top, top, bottom, bottom)
        val moving = order?.dragged == song.id
        val motion = when {
            moving -> Modifier.zIndex(1f).graphicsLayer { translationY = order!!.offset(song.id) }
            order?.editing == true && !LocalReduceMotion.current -> Modifier.animateItem(fadeInSpec = null, fadeOutSpec = null)
            else -> likes?.rowModifier(song.id) ?: Modifier
        }
        val hold: (() -> Unit)? = if (order != null && rows.size > 1) ({ order.editing = true }) else null
        Card(modifier = motion.fillMaxWidth().padding(horizontal = 16.dp, vertical = 1.dp).squish(progress)
            .clip(shape).combinedClickable(interactionSource = source, indication = pressRipple(),
                onLongClickLabel = if (hold != null) "Изменить порядок" else null, onLongClick = hold) {
                if (order?.editing == true) order.editing = false else {
                    val target = if (likes == null) index else tracks.indexOfFirst { it.id == song.id }
                    if (target >= 0) { onSelect?.invoke(song); music.app.playList(tracks, target) }
                }
            }, shape = shape,
            colors = CardDefaults.cardColors(containerColor = if (current) colors.primaryContainer else colors.surfaceContainer)) {
            Row(Modifier.fillMaxWidth().heightIn(min = 72.dp).padding(start = Metrics.gap, top = Metrics.inset, bottom = Metrics.inset),
                verticalAlignment = Alignment.CenterVertically) {
            TrackArtwork(music.app.downloadVisuals, song)
            val subtitle = if (section == "all") listOf(sourceName(song.source), song.artist).filter { it.isNotBlank() }.joinToString(" · ")
                else song.artist.ifBlank { sourceName(song.source) }
            SongLabel(song.title, subtitle,
                Modifier.weight(1f).padding(horizontal = Metrics.gap), current)
            if (current && music.playback.active) PlayingBars(colors.primary)
            else if (song.duration > 0) Text(timestamp(song.duration), style = MaterialTheme.typography.labelMedium,
                color = colors.onSurfaceVariant, maxLines = 1)
            if (order?.editing == true) OrderHandle(order, song) else TrackMenu(music, song, playlist)
            }
        }
    }
}

@Composable
private fun TrackArtwork(downloads: DownloadVisuals, song: Song) {
    Box(Modifier.size(Metrics.artwork)) {
        Cover(song.cover, Modifier.fillMaxSize())
        downloads[song.id]?.let { DownloadOverlay(song.id, it, Modifier.matchParentSize()) }
    }
}

/// Двигаются только столбики активной строки. При отсутствии PCM остаётся плавное движение по фазе.
@Composable
internal fun PlayingBars(tint: Color) {
    if (LocalReduceMotion.current) {
        Icon(Icons.Rounded.Equalizer, "Играет", tint = tint)
        return
    }
    val phase = rememberInfiniteTransition(label = "Эквалайзер").animateFloat(0f, 6.2831855f,
        infiniteRepeatable(tween(2200, easing = LinearEasing)), label = "Столбики")
    val levels = AudioLevels.levels.collectAsState()
    Canvas(Modifier.size(24.dp).semantics { contentDescription = "Играет" }) {
        val peaks = levels.value
        val base = size.height * .83f
        for (i in 0..2) {
            val x = size.width * (.25f + i * .25f)
            val wave = .5f + .5f * sin(phase.value * (3 + i) + i * 2f)
            val level = peaks[peaks.lastIndex - i * 3].coerceIn(0f, 1f)
            val height = size.height * (.15f + .33f * wave + .20f * level)
            drawLine(tint, Offset(x, base), Offset(x, base - height), 3.dp.toPx(), StrokeCap.Round)
        }
    }
}

/// Внешний проигрыватель — отдельное действие, обычное касание строки запускает Media3.
@Composable
internal fun OpenService(song: Song) {
    val context = LocalContext.current
    PlainAction("Открыть в ${sourceName(song.source)}", {
        val uri = if (song.source == "soundcloud") Uri.Builder().scheme("https").authority("soundcloud.com")
            .appendPath("search").appendPath("sounds").appendQueryParameter("q", "${song.artist} ${song.title}").build()
        else Uri.Builder().scheme("https").authority("music.youtube.com").appendPath("watch")
            .appendQueryParameter("v", song.id.substringAfter(':')).build()
        try {
            context.startActivity(Intent(Intent.ACTION_VIEW, uri))
        } catch (_: ActivityNotFoundException) {
            Toast.makeText(context, "Нет приложения для открытия ссылки", Toast.LENGTH_SHORT).show()
        } catch (_: SecurityException) {
            Toast.makeText(context, "Открытие ссылки запрещено", Toast.LENGTH_SHORT).show()
        }
    }) { Icon(Icons.AutoMirrored.Rounded.OpenInNew, null) }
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
    val remote = song.id in music.library.cloudIds
    val input = remember { MutableInteractionSource() }
    val press = pressProgress(input)
    val color = if (liked) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant
    val fill by animateFloatAsState(if (liked) 1f else 0f, if (LocalReduceMotion.current) androidx.compose.animation.core.snap()
        else MaterialTheme.motionScheme.fastEffectsSpec(), label = "Лайк")
    // Симметричные кривые из widgets/buttons.rs. Сжимается сердце, но не область касания.
    val path = remember { Path().apply {
        moveTo(0f, -5f)
        cubicTo(3.5f, -10f, 9f, -8f, 9f, -3.5f)
        cubicTo(9f, 0f, 5.5f, 3.5f, 0f, 8f)
        cubicTo(-5.5f, 3.5f, -9f, 0f, -9f, -3.5f)
        cubicTo(-9f, -8f, -3.5f, -10f, 0f, -5f)
        close()
    } }
    Canvas(Modifier.size(Metrics.touch).semantics {
        contentDescription = if (remote) "В любимых SoundCloud" else if (liked) "Убрать из любимых" else "Добавить в любимые"
    }.toggleable(liked, interactionSource = input, indication = null, role = Role.Checkbox) {
        if (remote) music.app.report("Этот лайк можно снять в SoundCloud. Локальной отметкой можно управлять через меню трека.")
        else music.app.toggleLike(song)
    }) {
        val scale = density * (1f - .2f * press.value)
        withTransform({ translate(center.x, center.y); scale(scale, scale, Offset.Zero) }) {
            drawPath(path, color, alpha = fill)
            drawPath(path, color, style = Stroke(2f))
        }
    }
}

/// Подложка остаётся видимой и при пустой ссылке, и при ошибке загрузки Coil.
@Composable
internal fun Cover(url: String?, modifier: Modifier, radius: Dp = Metrics.gap) {
    val colors = MaterialTheme.colorScheme
    Box(modifier.clip(RoundedCornerShape(radius)).background(colors.secondaryContainer),
        contentAlignment = Alignment.Center) {
        Icon(Icons.Rounded.MusicNote, null, Modifier.fillMaxSize(.52f), tint = colors.onPrimaryContainer)
        if (!url.isNullOrBlank()) AsyncImage(model = url, contentDescription = null,
            modifier = Modifier.matchParentSize(), contentScale = ContentScale.Crop)
    }
}

/// Направление задаёт команда, а не порядок индексов: очередь может быть перемешана или зациклена.
internal class TrackSkip(val player: Player) {
    private var backward: Pair<Int, Int>? = null

    fun previous() {
        if (!player.isCommandAvailable(Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM) || !player.hasPreviousMediaItem()) return
        backward = player.currentMediaItemIndex to player.previousMediaItemIndex
        player.seekToPreviousMediaItem()
    }

    fun next() {
        if (!player.isCommandAvailable(Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM) || !player.hasNextMediaItem()) return
        backward = null
        player.seekToNextMediaItem()
    }

    fun direction(from: Int, target: Int) = if (backward == (from to target)) -1 else 1
}

private data class Artwork(val index: Int, val id: String?, val url: String?)

@Composable
internal fun PlayerCover(music: Music, skip: TrackSkip, enabled: Boolean, scale: Float, modifier: Modifier, radius: Dp) {
    val state = music.playback
    val player = skip.player
    val animate = !LocalReduceMotion.current && LocalAppearance.current.coverMorph
    val url = music.current?.cover ?: state.item?.mediaMetadata?.artworkUri?.toString()
    val artwork = Artwork(state.index, state.item?.mediaId ?: music.current?.id, url)
    // После свайпа соседняя страница уже на месте. Не запускаем второй переход поверх неё.
    var swipedTo by remember(player) { mutableIntStateOf(-1) }
    val arrived = swipedTo == artwork.index
    LaunchedEffect(artwork.index) { swipedTo = -1 }
    AnimatedContent(artwork, modifier, contentKey = { it.index to it.id }, transitionSpec = {
        if (!animate || arrived) return@AnimatedContent EnterTransition.None togetherWith ExitTransition.None
        val direction = skip.direction(initialState.index, targetState.index)
        val enter = slideInHorizontally(tween(360)) { direction * it * 11 / 10 } + scaleIn(tween(360), initialScale = .88f)
        val exit = slideOutHorizontally(tween(360)) { -direction * it * 11 / 10 } + scaleOut(tween(360), targetScale = .88f)
        (enter togetherWith exit).using(SizeTransform(clip = false))
    }, label = "Обложка") { frame ->
        if (frame.index != artwork.index || frame.id != artwork.id) {
            Cover(frame.url, Modifier.fillMaxSize().graphicsLayer { scaleX = scale; scaleY = scale }, radius)
            return@AnimatedContent
        }
        val home = if (state.previous) 1 else 0
        val count = home + 1 + if (state.next) 1 else 0
        // Только окно из трёх страниц: соседей определяет Media3, включая shuffle и повтор.
        val pager = remember(frame.index, frame.id, home, count) { PagerState(currentPage = home) { count } }
        LaunchedEffect(pager, enabled) {
            if (!enabled) return@LaunchedEffect
            snapshotFlow { pager.settledPage }.collect { page ->
                if (page == home || player.currentMediaItemIndex != frame.index) return@collect
                val next = page > home
                swipedTo = if (next) player.nextMediaItemIndex else player.previousMediaItemIndex
                if (next) skip.next() else skip.previous()
                if (swipedTo == frame.index || swipedTo < 0) pager.scrollToPage(home)
            }
        }
        HorizontalPager(pager, Modifier.fillMaxSize(), userScrollEnabled = enabled,
            flingBehavior = PagerDefaults.flingBehavior(pager, snapAnimationSpec = if (animate) spring() else snap())) { page ->
            val index = when {
                page < home -> player.previousMediaItemIndex
                page > home -> player.nextMediaItemIndex
                else -> frame.index
            }
            val image = if (page == home) frame.url else if (index in 0 until player.mediaItemCount)
                player.getMediaItemAt(index).mediaMetadata.artworkUri?.toString() else null
            Cover(image, Modifier.fillMaxSize().testTag("coverPage:$index").graphicsLayer {
                val distance = abs(pager.currentPage - page + pager.currentPageOffsetFraction).coerceAtMost(1f)
                scaleX = scale * if (animate) 1f - .12f * distance else 1f
                scaleY = scaleX
            }, radius)
        }
    }
}
