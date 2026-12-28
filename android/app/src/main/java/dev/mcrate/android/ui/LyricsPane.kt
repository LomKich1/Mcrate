package dev.mcrate.android

import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyLayoutScrollScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.media3.common.Player
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import uniffi.mcrate_ffi.CatalogException
import uniffi.mcrate_ffi.SongText
import kotlin.math.abs
import kotlin.math.exp

/// Поиск выполняется по явному открытию текста, без отправки пути к локальному файлу.
@Composable
internal fun LyricsPane(app: McrateApplication, song: Song, player: Player, modifier: Modifier, active: Boolean) = key(song.id, LocalAppearance.current.lyricsSource) {
    val prefs = LocalAppearance.current
    var attempt by remember { mutableIntStateOf(0) }
    var loading by remember { mutableStateOf(true) }
    var result by remember { mutableStateOf<SongText?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(attempt) {
        loading = true
        error = null
        try {
            if (prefs.lyricsSource != LyricsSource.Local) result = app.lyrics(song)
        } catch (_: CatalogException) {
            error = "Не удалось загрузить текст"
        } finally { loading = false }
    }
    LyricsReveal(loading, modifier) {
        val data = result
        when {
            data?.instrumental == true -> Text("Инструментальная композиция")
            prefs.lyricsSource != LyricsSource.Services && (data == null || data.lines.isEmpty() ||
                data.lines.first().timeMs < 0 || (prefs.wordLyrics && data.lines.none { it.words.isNotEmpty() })) ->
                RecognizedText(app, song, player, data?.takeIf { it.lines.isNotEmpty() }, active)
            data == null || data.lines.isEmpty() -> Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Text(error ?: "Текст не найден")
                TextButton(onClick = { attempt++ }) { Text("Повторить") }
            }
            data.lines.first().timeMs < 0 -> PlainLyrics(data)
            else -> LyricLines(data, player)
        }
    }
}

/// Ответ может прийти уже после ухода обложки. Тогда плавно заменяем индикатор самим текстом.
@Composable
internal fun LyricsReveal(loading: Boolean, modifier: Modifier, content: @Composable () -> Unit) {
    val still = LocalReduceMotion.current
    val reveal by animateFloatAsState(if (loading) 0f else 1f, if (still) snap() else tween(300), label = "Подъём текста")
    Crossfade(loading, modifier, animationSpec = if (still) snap() else tween(260), label = "Загрузка текста") { pending ->
        Box(Modifier.fillMaxSize().graphicsLayer {
            if (!pending) translationY = size.height * .18f * (1f - reveal)
        }, contentAlignment = Alignment.Center) {
            if (pending) LoadingMark() else content()
        }
    }
}

@Composable
internal fun PlainLyrics(data: SongText) {
    LazyColumn(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        items(data.lines) { line ->
            Text(line.text, Modifier.fillMaxWidth().padding(vertical = 5.dp),
                style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold,
                color = MaterialTheme.colorScheme.onSurface)
        }
        item { Text(data.source.uppercase(), style = MaterialTheme.typography.labelMedium) }
    }
}

/// Параметры движения и подсветки из mcrate-app/src/ui/lyrics_scroll.rs.
private const val LineMillis = 730
private const val ReturnMillis = 480
private const val BrowseMillis = 4_000L
private const val ReadingMillis = 220
private const val MaxAnimatedStep = 3
private val ScrollCurve = CubicBezierEasing(.44f, .25f, .25f, .93f)
/// За три постоянные времени проходит 95% перехода, за шесть — почти весь.
private const val HighlightTauMillis = 37
private const val HighlightPeriods = 6
private val HighlightCurve = Easing { t -> 1f - exp(-HighlightPeriods * t) }
private val LineAlpha = floatArrayOf(1f, .46f, .31f, .20f, .11f, .07f)
private const val ReadingAlpha = .65f
private const val ActiveSize = 17f
private const val InactiveScale = 15f / ActiveSize
private const val WrapRatio = .9f
private val LinePitch = 38.dp
private val LineAnchor = 40.dp

private data class Cue(val index: Int, val snap: Boolean, val seek: Int = 0)

/// Программная прокрутка тоже меняет isScrollInProgress, но не посылает жестов UserInput.
private class LyricsMotion(private val data: SongText, player: Player) : NestedScrollConnection, Player.Listener {
    var cue by mutableStateOf(Cue(indexAt(player.currentPosition), snap = true))
        private set
    var reading by mutableStateOf(false)

    private fun indexAt(position: Long) = data.lines.indexOfLast { it.timeMs <= position }

    fun advance(position: Long) {
        val index = indexAt(position)
        if (index != cue.index) cue = Cue(index, abs(index - cue.index) > MaxAnimatedStep, cue.seek)
    }

    override fun onPositionDiscontinuity(oldPosition: Player.PositionInfo, newPosition: Player.PositionInfo, reason: Int) {
        // Перемотка даже внутри одной строки должна прервать чтение и незавершённое движение.
        cue = Cue(indexAt(newPosition.positionMs), snap = true, seek = cue.seek + 1)
        reading = false
    }

    override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
        if (source == NestedScrollSource.UserInput && available.y != 0f) reading = true
        return Offset.Zero
    }
}

@Composable
internal fun LyricLines(data: SongText, player: Player) {
    val motion = remember(data, player) { LyricsMotion(data, player) }
    val list = rememberLazyListState(motion.cue.index.coerceAtLeast(0))
    val words = LocalAppearance.current.wordLyrics && remember(data) { data.lines.any { it.words.isNotEmpty() } }
    var time by remember(motion) { mutableLongStateOf(player.currentPosition) }
    val reduced = LocalReduceMotion.current
    DisposableEffect(motion) {
        player.addListener(motion)
        onDispose { player.removeListener(motion) }
    }
    LaunchedEffect(motion, words) {
        while (true) {
            time = player.currentPosition
            motion.advance(time)
            if (words && player.isPlaying) withFrameNanos { } else delay(if (player.isPlaying) 50 else 150)
        }
    }
    LaunchedEffect(motion, list) {
        // Отсчёт начинается после инерционной прокрутки и не зависит от смены строки.
        snapshotFlow { motion.reading && !list.isScrollInProgress }.collectLatest { idle ->
            if (idle) {
                delay(BrowseMillis)
                motion.reading = false
            }
        }
    }
    LaunchedEffect(motion, list, reduced) { motion.follow(list, reduced) }
    val reading by animateFloatAsState(if (motion.reading) 1f else 0f,
        if (reduced) snap() else tween(ReadingMillis), label = "Чтение текста")
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val anchor = minOf(LineAnchor, ((maxHeight - LinePitch) / 2).coerceAtLeast(0.dp))
        // Запас снизу позволяет поднять и последнюю строку до общей отметки.
        val bottom = (maxHeight - anchor - LinePitch).coerceAtLeast(0.dp)
        LazyColumn(Modifier.fillMaxSize().nestedScroll(motion), state = list,
            contentPadding = PaddingValues(top = anchor, bottom = bottom), horizontalAlignment = Alignment.CenterHorizontally) {
            itemsIndexed(data.lines) { index, line ->
                val distance = index - motion.cue.index
                val action = if ((distance >= 0 || motion.reading) && line.text.isNotBlank() &&
                    player.isCommandAvailable(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM)) {
                    Modifier.pressAction("Перейти к строке") { player.seekTo(line.timeMs) }
                } else Modifier
                LyricLine(line, distance, reduced || motion.cue.snap, action, if (words) ({ time }) else null) { reading }
            }
            item { Text(data.source.uppercase(), style = MaterialTheme.typography.labelMedium) }
        }
    }
}

private suspend fun LyricsMotion.follow(list: LazyListState, reduced: Boolean) {
    var previous: Cue? = null
    var browsing = false
    snapshotFlow { cue to reading }.collectLatest { (current, manual) ->
        val target = current.index.coerceAtLeast(0)
        val duration = when {
            reduced || previous?.seek != current.seek -> 0
            browsing -> ReturnMillis
            current.snap -> 0
            else -> LineMillis
        }
        previous = current
        browsing = manual
        if (manual) return@collectLatest
        if (duration == 0) list.scrollToItem(target) else list.moveToLine(target, duration)
    }
}

/// collectLatest прерывает старую анимацию на текущем пикселе. За пределами экрана
/// расстояние оценочное, поэтому по мере появления переносов уточняем остаток пути.
private suspend fun LazyListState.moveToLine(target: Int, duration: Int) = scroll {
    val scope = LazyLayoutScrollScope(this@moveToLine, this)
    var previous = 0f
    animate(0f, 1f, animationSpec = tween(duration, easing = ScrollCurve)) { progress, _ ->
        if (previous < 1f) {
            val fraction = (progress - previous) / (1f - previous)
            scope.scrollBy(scope.calculateDistanceTo(target) * fraction)
        }
        previous = progress
    }
    scope.snapToItem(target)
}

/// Текст всегда набран крупным шрифтом: слой меняет масштаб вокруг центра без перевёрстки.
@Composable
private fun LyricLine(line: uniffi.mcrate_ffi.LineInfo, distance: Int, instant: Boolean, action: Modifier, time: (() -> Long)?, reading: () -> Float) {
    val spec: AnimationSpec<Float> = if (instant) snap() else tween(HighlightTauMillis * HighlightPeriods, easing = HighlightCurve)
    val brightness by animateFloatAsState(if (distance < 0) 0f else LineAlpha[distance.coerceAtMost(LineAlpha.lastIndex)],
        spec, label = "Яркость строки")
    val scale by animateFloatAsState(if (distance == 0) 1f else InactiveScale, spec, label = "Масштаб строки")
    Box(Modifier.fillMaxWidth().heightIn(min = LinePitch).then(action), contentAlignment = Alignment.Center) {
        val layer = Modifier.fillMaxWidth(WrapRatio).graphicsLayer {
            alpha = brightness + (ReadingAlpha - brightness).coerceAtLeast(0f) * reading()
            scaleX = scale
            scaleY = scale
        }
        if (distance == 0 && time != null && line.words.isNotEmpty()) SingingLine(line, layer, time)
        else Text(line.text, layer, color = MaterialTheme.colorScheme.onSurface, fontWeight = FontWeight.Bold,
            fontSize = ActiveSize.sp, lineHeight = 22.sp, textAlign = TextAlign.Center)
    }
}
