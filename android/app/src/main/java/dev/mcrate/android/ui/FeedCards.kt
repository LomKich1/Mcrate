package dev.mcrate.android

import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.material3.carousel.HorizontalMultiBrowseCarousel
import androidx.compose.material3.carousel.rememberCarouselState
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coil3.BitmapImage
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import coil3.request.allowHardware
import kotlinx.coroutines.launch

/// У карточки две независимые цели нажатия — открыть список и сразу запустить очередь.
@Composable
private fun BoxScope.FeedPlay(title: String, play: () -> Unit) {
    Box(Modifier.align(Alignment.BottomEnd).padding(10.dp).size(44.dp)
        .pressAction("Слушать: $title", CircleShape, play).background(MaterialTheme.colorScheme.primary),
        contentAlignment = Alignment.Center) {
        Icon(Icons.Rounded.PlayArrow, "Слушать: $title", tint = MaterialTheme.colorScheme.onPrimary)
    }
}

/// В отличие от AnimatedVisibility с начальным visible=true, проигрываем вход только при первой раскладке.
@Composable
internal fun FeedEntry(content: @Composable () -> Unit) {
    val reduced = LocalReduceMotion.current
    val entry = remember { MutableTransitionState(reduced).apply { targetState = true } }
    AnimatedVisibility(entry, enter = fadeIn(tween(260)) + slideInVertically(tween(320, easing = FastOutSlowInEasing)) { it / 2 }) {
        content()
    }
}

/// Широкие карточки feed.rs: 112 dp, до трёх колонок, квадратная обложка слева.
@Composable
internal fun PickGrid(groups: List<Mix>, music: Music, open: (Destination) -> Unit) {
    BoxWithConstraints(Modifier.fillMaxWidth().padding(horizontal = Metrics.gutter)) {
        val count = ((maxWidth + Metrics.gap) / (300.dp + Metrics.gap)).toInt().coerceIn(1, 3)
        Column(verticalArrangement = Arrangement.spacedBy(Metrics.gap)) {
            groups.chunked(count).forEach { row ->
                Row(horizontalArrangement = Arrangement.spacedBy(Metrics.gap)) {
                    row.forEach { mix ->
                        Box(Modifier.weight(1f)) {
                            WideMix(mix, "Треков: ${mix.songs.size}", { open(Destination.Selection(mix)) }) {
                                music.app.playList(mix.songs, 0)
                            }
                        }
                    }
                    repeat(count - row.size) { Spacer(Modifier.weight(1f)) }
                }
            }
        }
    }
}

@Composable
private fun WideMix(mix: Mix, subtitle: String, open: () -> Unit, play: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    val cover = mix.songs.firstNotNullOfOrNull { it.cover }
    var edge by remember(cover) { mutableStateOf<Color?>(null) }
    val tint = lerp(colors.surfaceContainerHigh, edge ?: colors.primaryContainer, .45f)
    val background by animateColorAsState(tint, if (LocalReduceMotion.current) snap() else tween(260), label = "Цвет обложки")
    Box(Modifier.fillMaxWidth().height(112.dp).pressAction(shape = RoundedCornerShape(18.dp), action = open)
        .background(background)) {
        Row(Modifier.fillMaxSize()) {
            Box(Modifier.fillMaxHeight().aspectRatio(1f).background(colors.secondaryContainer), contentAlignment = Alignment.Center) {
                if (cover == null) Icon(Icons.Rounded.LibraryMusic, null, Modifier.size(44.dp), tint = colors.onSecondaryContainer)
                else {
                    val context = LocalContext.current
                    val request = remember(context, cover) { ImageRequest.Builder(context).data(cover).allowHardware(false).build() }
                    AsyncImage(request, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop, onSuccess = { result ->
                        val bitmap = (result.result.image as? BitmapImage)?.bitmap ?: return@AsyncImage
                        // Четыре замера у правого края как в ПК-клиенте, без декоративного градиента.
                        val samples = List(4) { Color(bitmap.getPixel(bitmap.width - 1, (2 * it + 1) * bitmap.height / 8)) }
                        edge = lerp(lerp(samples[0], samples[1], .5f), lerp(samples[2], samples[3], .5f), .5f)
                    })
                }
            }
            Column(Modifier.weight(1f).padding(start = 16.dp, top = 16.dp, end = 12.dp)) {
                Text(mix.title, fontWeight = FontWeight.Bold, style = MaterialTheme.typography.titleMedium,
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(subtitle, Modifier.padding(top = 4.dp, end = 50.dp), style = MaterialTheme.typography.bodySmall,
                    maxLines = 3, overflow = TextOverflow.Ellipsis, color = colors.onSurfaceVariant)
            }
        }
        if (mix.songs.isNotEmpty()) FeedPlay(mix.title, play)
    }
}

@Composable
internal fun DropCards(music: Music, open: (Destination) -> Unit) {
    val scope = rememberCoroutineScope()
    Column(Modifier.padding(horizontal = Metrics.gutter), verticalArrangement = Arrangement.spacedBy(Metrics.gap)) {
        for (page in listOf(Destination.Feed.Daily, Destination.Feed.Weekly)) {
            val week = page == Destination.Feed.Weekly
            val songs by produceState(emptyList<Song>(), music.library, week) { value = music.app.dropTracks(week, preview = true) }
            val description = if (week) "За семь дней" else "За сегодня"
            WideMix(Mix(page.title, songs), if (songs.isEmpty()) description else "$description · ${songs.size}", { open(page) }) {
                scope.launch {
                    val tracks = music.app.dropTracks(week)
                    if (tracks.isEmpty()) open(page) else music.app.playList(tracks, 0)
                }
            }
        }
    }
}

private data class ShelfCard(val title: String, val subtitle: String, val cover: String?)

@Composable
internal fun MixCarousel(groups: List<Mix>, music: Music, open: (Destination) -> Unit) {
    val cards = remember(groups) { groups.map { mix ->
        val authors = mix.songs.map { it.artist }.filter { it.isNotBlank() }.distinct().take(3).joinToString(", ")
        ShelfCard(mix.title, authors.ifBlank { "Треков: ${mix.songs.size}" }, mix.songs.firstNotNullOfOrNull { it.cover })
    } }
    FeedCarousel("mixShelf", cards, { open(Destination.Selection(groups[it])) }) { music.app.playList(groups[it].songs, 0) }
}

@Composable
internal fun RecentCarousel(songs: List<Song>, music: Music) {
    val cards = remember(songs) { songs.map { ShelfCard(it.title, it.artist.ifBlank { sourceName(it.source) }, it.cover) } }
    val play: (Int) -> Unit = { music.app.playList(songs, it) }
    FeedCarousel("recentShelf", cards, play, play)
}

/// Маска Material 3 сжимает соседнюю карточку, а подпись и кнопка проявляются только в раскрытой.
@Composable
private fun FeedCarousel(tag: String, cards: List<ShelfCard>, open: (Int) -> Unit, play: (Int) -> Unit) {
    if (cards.isEmpty()) return
    val state = rememberCarouselState { cards.size }
    val reduced = LocalReduceMotion.current
    val scope = rememberCoroutineScope()
    val shape = RoundedCornerShape(24.dp)
    HorizontalMultiBrowseCarousel(state, preferredItemWidth = 184.dp, itemSpacing = Metrics.gap,
        modifier = Modifier.fillMaxWidth().height(184.dp).shelfInput().testTag(tag),
        contentPadding = PaddingValues(horizontal = Metrics.gutter)) { index ->
        val card = cards[index]
        val info = carouselItemDrawInfo
        val full by remember(info) { derivedStateOf { info.maxSize > 0 && info.size >= info.maxSize * .84f } }
        val alpha by animateFloatAsState(if (full) 1f else 0f,
            if (reduced) snap() else tween(260, easing = FastOutSlowInEasing), label = "Подпись карточки")
        Box(Modifier.fillMaxSize().maskClip(shape).pressAction(shape = shape) {
            if (full || reduced) open(index) else scope.launch { state.animateScrollToItem(index) }
        }) {
            Cover(card.cover, Modifier.fillMaxSize(), 0.dp)
            if (alpha > .01f) Box(Modifier.fillMaxSize().graphicsLayer { this.alpha = alpha }) {
                Column(Modifier.align(Alignment.BottomStart).fillMaxWidth().background(Color.Black.copy(.64f))
                    .padding(start = 12.dp, top = 10.dp, end = 58.dp, bottom = 10.dp)) {
                    Text(card.title, color = Color.White, fontWeight = FontWeight.Bold, style = MaterialTheme.typography.titleSmall,
                        maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(card.subtitle, color = Color.White.copy(.82f),
                        style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                if (full) FeedPlay(card.title) { play(index) }
            }
        }
    }
}
