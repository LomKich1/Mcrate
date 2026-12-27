package dev.mcrate.android

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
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

@Composable
internal fun HomePage(music: Music, list: LazyListState, padding: PaddingValues, actions: PageActions) {
    val library = music.library
    val recent = remember(library.history) { library.history.take(14) }
    LaunchedEffect(library.history.firstOrNull()?.id, library.likes.size) {
        if (library.history.isNotEmpty() || library.likes.isNotEmpty()) music.app.refreshFeed()
    }
    LazyColumn(Modifier.fillMaxSize().testTag("homeFeed"), state = list, contentPadding = padding) {
        if (library.picks.isNotEmpty()) item(key = "picks") {
            FeedSection("Подборки для тебя") { PickGrid(library.picks, music, actions.open) }
        }
        if (library.mixes.isNotEmpty()) item(key = "mixes") {
            FeedSection("Миксы") { MixCarousel(library.mixes, music, actions.open) }
        }
        item(key = "drops") { FeedSection("Дропы") { DropCards(music, actions.open) } }
        if (recent.isNotEmpty()) item(key = "recent") {
            FeedSection("Недавно слушали", music.playback.active) { RecentCarousel(recent, music) }
        }
    }
}

@Composable
private fun FeedSection(title: String, playing: Boolean = false, content: @Composable () -> Unit) {
    FeedEntry {
        Column {
            Row(Modifier.fillMaxWidth().padding(horizontal = Metrics.gutter).padding(top = Metrics.gutter, bottom = Metrics.gap),
                verticalAlignment = Alignment.CenterVertically) {
                Text(title, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                if (playing && LocalAppearance.current.wave && !LocalReduceMotion.current) {
                    SoundWave(Modifier.padding(start = Metrics.gap).weight(1f).height(28.dp))
                }
            }
            content()
        }
    }
}

/// Читаем пики PCM только в проходе рисования. На паузе и без анимаций нет подписки.
@Composable
private fun SoundWave(modifier: Modifier) {
    val tint = MaterialTheme.colorScheme.primary
    val levels = AudioLevels.levels.collectAsState()
    Canvas(modifier) {
        val snapshot = levels.value
        val step = size.width / snapshot.size
        val center = size.height * .5f
        for (index in snapshot.indices) {
            if (snapshot[index] <= 0f) continue
            val x = (index + .5f) * step
            val h = center * snapshot[index] * .94f
            drawLine(tint.copy(alpha = .72f), Offset(x, center - h), Offset(x, center + h), step * .6f, StrokeCap.Round)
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
