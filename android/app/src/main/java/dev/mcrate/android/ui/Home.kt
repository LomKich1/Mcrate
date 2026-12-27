package dev.mcrate.android

import androidx.compose.animation.core.*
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
import androidx.compose.runtime.saveable.rememberSaveable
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
import uniffi.mcrate_ffi.CatalogException
import kotlin.math.PI
import kotlin.math.sin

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

private val genres = listOf("Indie", "Hip-hop", "Electronic", "Pop", "Rock", "R&B", "Jazz")

@Composable
internal fun HomePage(music: Music, list: LazyListState, padding: PaddingValues, actions: PageActions, search: () -> Unit) {
    val mixes = music.library.mixes
    val quick = mixes.firstOrNull()?.songs.orEmpty()
    var genre by rememberSaveable { mutableStateOf<String?>(null) }
    var retry by remember { mutableIntStateOf(0) }
    val results by produceState<SearchState>(SearchState(), genre, retry) {
        val name = genre ?: return@produceState
        value = SearchState(loading = true)
        value = try { SearchState(tracks = music.app.discover(name)) }
        catch (error: CatalogException) { SearchState(error = error.userMessage()) }
    }
    LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = padding) {
        item { PageHeader("Mcrate", actions, brand = true) }
        item { Spotlight(quick.firstOrNull(), music.playback.active) {
            if (quick.isEmpty()) search() else music.app.playList(quick, 0)
        } }
        if (quick.size > 1) item { QuickGrid(quick, music) }
        mixes.drop(1).forEach { mix ->
            item { SectionTitleHome(mix.title) }
            item { AlbumShelf(mix.songs, music) }
        }
        item { SectionTitleHome("По жанрам") }
        item {
            LazyRow(Modifier.shelfInput().testTag("genres"), contentPadding = PaddingValues(horizontal = Metrics.gutter),
                horizontalArrangement = Arrangement.spacedBy(Metrics.inset)) {
                items(genres) { name ->
                    FilterChip(selected = genre == name, onClick = { genre = name }, label = { Text(name) }, shape = CircleShape)
                }
            }
        }
        when {
            genre == null -> item { DiscoveryGrid { genre = it } }
            results.loading -> item { Box(Modifier.fillMaxWidth().padding(24.dp), Alignment.Center) { CircularProgressIndicator() } }
            results.tracks.isEmpty() -> item { TextButton(onClick = { retry++ }, Modifier.padding(Metrics.gutter)) {
                Text((results.error ?: "Нет треков") + " Повторить")
            } }
            else -> trackList(music, results.tracks, "genre:$genre")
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
private fun DiscoveryGrid(open: (String) -> Unit) {
    val colors = MaterialTheme.colorScheme
    val icons = listOf(Icons.Rounded.Headphones, Icons.Rounded.Mic, Icons.Rounded.GraphicEq, Icons.Rounded.Album)
    Column(Modifier.padding(Metrics.gutter), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        repeat(2) { row ->
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                repeat(2) { column ->
                    val index = row * 2 + column
                    val name = genres[index]
                    val primary = row == column
                    Column(Modifier.weight(1f).pressAction { open(name) }
                        .background(if (primary) colors.primaryContainer else colors.secondaryContainer).padding(16.dp),
                        verticalArrangement = Arrangement.spacedBy(16.dp)) {
                        Icon(icons[index], null, tint = if (primary) colors.onPrimaryContainer else colors.onSecondaryContainer)
                        Text(name, fontWeight = FontWeight.Bold, style = MaterialTheme.typography.titleMedium)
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

/// Декоративная волна, на паузе нет таймера.
@Composable
private fun SoundWave(modifier: Modifier, playing: Boolean) {
    val tint = MaterialTheme.colorScheme.primary
    val phase = if (playing) rememberInfiniteTransition(label = "Волна").animateFloat(
        0f, (2 * PI).toFloat(), infiniteRepeatable(tween(4200, easing = LinearEasing)), label = "Фаза") else null
    Canvas(modifier) {
        val step = 6.dp.toPx()
        val center = size.height * .52f
        val t = phase?.value ?: 0f
        for (index in 0..(size.width / step).toInt()) {
            val x = index * step
            val u = x / size.width
            val wave = sin(14f * u + t) * .22f + sin(25f * u - t) * .15f + .49f
            val h = center * wave * u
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
