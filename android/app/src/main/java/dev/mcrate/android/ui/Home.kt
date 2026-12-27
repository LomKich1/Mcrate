package dev.mcrate.android

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.input.nestedscroll.*
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.graphics.vector.ImageVector

/// Весь жест принадлежит полке, даже если список дошёл до края в середине свайпа.
/// Вертикальный остаток и скорость возвращаются наружу для прокрутки страницы.
private object ShelfScroll : NestedScrollConnection {
    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource) = Offset(available.x, 0f)
    override suspend fun onPostFling(consumed: Velocity, available: Velocity) = Velocity(available.x, 0f)
}

internal val LocalShelfTouch = staticCompositionLocalOf { mutableStateOf(false) }

@Composable
internal fun Modifier.shelfInput(): Modifier {
    val touch = LocalShelfTouch.current
    return nestedScroll(ShelfScroll).pointerInput(touch) {
        awaitEachGesture {
            awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            touch.value = true
            try {
                do { val event = awaitPointerEvent(PointerEventPass.Final) } while (event.changes.any { it.pressed })
            } finally { touch.value = false }
        }
    }
}

private val genres = listOf("Indie", "Hip-hop", "Electronic", "Pop", "Rock", "R&B", "Jazz", "House")

@Composable
internal fun HomePage(music: Music, list: LazyListState, padding: PaddingValues, actions: PageActions, search: () -> Unit) {
    val groups = music.library.mixes
    val quick = groups.firstOrNull()?.songs.orEmpty()
    val mixes = groups.drop(1)
    val picks = music.library.picks
    LaunchedEffect(music.library.history.firstOrNull()?.id, music.library.likes.size) {
        if (music.library.history.isNotEmpty() || music.library.likes.isNotEmpty()) music.app.refreshFeed()
    }
    LazyColumn(Modifier.fillMaxSize().testTag("homeFeed"), state = list, contentPadding = padding) {
        item { Spotlight(quick.firstOrNull(), music.playback.active) {
            if (quick.isEmpty()) search() else music.app.playList(quick, 0)
        } }
        if (quick.size > 1) item { QuickGrid(quick, music) }
        if (picks.isNotEmpty()) item(key = "picks") {
            FeedEntry { Column {
                SectionTitleHome("Подборки для тебя")
                PickGrid(picks, music, actions.open)
            } }
        }
        if (mixes.isNotEmpty()) item(key = "mixes") {
            FeedEntry { Column {
                SectionTitleHome("Миксы")
                MixCarousel(mixes, music, actions.open)
            } }
        }
        item(key = "drops") { FeedEntry { Column {
            SectionTitleHome("Дропы")
            DropCards(music, actions.open)
        } } }
        item { SectionTitleHome("По жанрам") }
        item { DiscoveryGrid(genres.map { Destination.Genre(it) }, listOf(Icons.Rounded.Headphones, Icons.Rounded.Mic,
            Icons.Rounded.GraphicEq, Icons.Rounded.Album, Icons.Rounded.Bolt, Icons.Rounded.Favorite,
            Icons.Rounded.Piano, Icons.Rounded.Speaker), actions.open) }
        if (music.library.history.isNotEmpty()) {
            item { SectionTitleHome("Недавно слушали") }
            item { AlbumShelf(music.library.history.take(14), music) }
        }
    }
}

@Composable
private fun QuickGrid(songs: List<Song>, music: Music) {
    Column(Modifier.padding(horizontal = Metrics.gutter, vertical = Metrics.gap), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        songs.indices.drop(1).take(4).chunked(2).forEach { pair ->
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                pair.forEach { index ->
                    val song = songs[index]
                    val shape = RoundedCornerShape(14.dp)
                    Row(Modifier.weight(1f).pressAction(shape = shape) { music.app.playList(songs, index) }
                        .background(MaterialTheme.colorScheme.surfaceContainer).padding(6.dp), verticalAlignment = Alignment.CenterVertically) {
                        Cover(song.cover, Modifier.size(44.dp), 10.dp)
                        Text(song.title, Modifier.padding(horizontal = 8.dp), style = MaterialTheme.typography.titleSmall,
                            fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}

/// Первые подборки доступны даже без истории. Запрос к сервису выполняется только по выбору жанра.
@Composable
private fun DiscoveryGrid(pages: List<Destination>, icons: List<ImageVector>, open: (Destination) -> Unit) {
    val colors = MaterialTheme.colorScheme
    Column(Modifier.padding(horizontal = Metrics.gutter), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        repeat(pages.size / 2) { row ->
            Row(Modifier.height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                repeat(2) { column ->
                    val index = row * 2 + column
                    val page = pages[index]
                    val primary = row % 2 == column
                    Column(Modifier.weight(1f).fillMaxHeight().pressAction { open(page) }
                        .background(if (primary) colors.primaryContainer else colors.secondaryContainer).padding(16.dp),
                        verticalArrangement = Arrangement.spacedBy(16.dp)) {
                        Icon(icons[index], null, tint = if (primary) colors.onPrimaryContainer else colors.onSecondaryContainer)
                        Text(page.title, fontWeight = FontWeight.Bold, style = MaterialTheme.typography.titleMedium,
                            color = if (primary) colors.onPrimaryContainer else colors.onSecondaryContainer)
                    }
                }
            }
        }
    }
}

@Composable
internal fun AlbumShelf(songs: List<Song>, music: Music) {
    LazyRow(Modifier.shelfInput(), contentPadding = PaddingValues(horizontal = Metrics.gutter),
        horizontalArrangement = Arrangement.spacedBy(Metrics.gap)) {
        itemsIndexed(songs) { index, song ->
            Column(Modifier.width(144.dp).pressAction { music.app.playList(songs, index) }) {
                Cover(song.cover, Modifier.size(144.dp), Metrics.gutter)
                SongLabel(song.title, song.artist, Modifier.padding(vertical = Metrics.inset))
            }
        }
    }
}

@Composable
internal fun SectionTitleHome(title: String) {
    Text(title, Modifier.padding(start = Metrics.gutter, top = Metrics.gutter, bottom = Metrics.gap),
        style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
}

@Composable
private fun Spotlight(song: Song?, playing: Boolean, start: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Box(Modifier.padding(horizontal = Metrics.gutter).fillMaxWidth().clip(RoundedCornerShape(Metrics.cardRadius))
        .background(colors.primaryContainer)) {
        if (LocalAppearance.current.wave) SoundWave(Modifier.matchParentSize(), playing && !LocalReduceMotion.current)
        Row(Modifier.fillMaxWidth().padding(Metrics.gutter), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Metrics.gap)) {
            Column(Modifier.weight(1f)) {
                Text(if (song == null) "ПОИСК МУЗЫКИ" else "БЫСТРЫЙ ВЫБОР", style = MaterialTheme.typography.labelMedium,
                    color = colors.onPrimaryContainer, fontWeight = FontWeight.Bold)
                Spacer(Modifier.height(Metrics.inset))
                Text(song?.title ?: "Что послушаем?", style = MaterialTheme.typography.headlineSmall,
                    fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Text(song?.artist?.ifBlank { sourceName(song.source) } ?: "SoundCloud и YouTube Music",
                    style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Spacer(Modifier.height(Metrics.gutter))
                val input = remember { MutableInteractionSource() }
                Button(onClick = start, interactionSource = input, modifier = Modifier.heightIn(min = Metrics.touch).squish(pressProgress(input))) {
                    Icon(if (song == null) Icons.Rounded.Search else Icons.Rounded.PlayArrow, null)
                    Spacer(Modifier.width(Metrics.inset))
                    Text(if (song == null) "Найти музыку" else "Слушать", fontWeight = FontWeight.Bold)
                }
            }
            if (song != null) Cover(song.cover, Modifier.fillMaxWidth(.30f).widthIn(max = 142.dp).aspectRatio(1f), Metrics.gutter)
        }
    }
}

/// Читаем пики PCM только в проходе рисования. На паузе и без анимаций нет подписки.
@Composable
private fun SoundWave(modifier: Modifier, playing: Boolean) {
    val tint = MaterialTheme.colorScheme.primary
    if (!playing) return
    val levels = AudioLevels.levels.collectAsState()
    Canvas(modifier) {
        val snapshot = levels.value
        val step = size.width / snapshot.size
        val center = size.height * .5f
        for (index in snapshot.indices) {
            if (snapshot[index] <= 0f) continue
            val x = (index + .5f) * step
            val u = x / size.width
            val h = center * snapshot[index] * .94f
            drawLine(tint.copy(alpha = u * u * .56f), Offset(x, center - h), Offset(x, center + h), step * .56f, StrokeCap.Round)
        }
    }
}

@Composable
internal fun PageHeader(title: String, actions: PageActions, brand: Boolean = false, back: (() -> Unit)? = null) {
    Row(Modifier.fillMaxWidth().padding(start = Metrics.gutter, end = Metrics.gap, top = Metrics.gap, bottom = Metrics.gap),
        verticalAlignment = Alignment.CenterVertically) {
        if (brand) {
            Image(painterResource(R.drawable.ic_mcrate), null, Modifier.size(38.dp)
                .background(MaterialTheme.colorScheme.primary, CircleShape).padding(2.dp))
            Spacer(Modifier.width(Metrics.gap))
        }
        if (back != null) PlainAction("Назад", back) { Icon(Icons.AutoMirrored.Rounded.ArrowBack, null) }
        Text(title, Modifier.weight(1f), style = MaterialTheme.typography.headlineMedium, fontSize = 26.sp,
            fontWeight = FontWeight.Bold, overflow = TextOverflow.Ellipsis, maxLines = 1)
        PlainAction("Настройки", actions.theme) { Icon(Icons.Rounded.Settings, null) }
    }
}
