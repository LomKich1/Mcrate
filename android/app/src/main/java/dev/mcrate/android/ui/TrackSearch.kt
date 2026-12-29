package dev.mcrate.android

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.*
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.unit.dp
import kotlin.math.*

/** Две половины окружности распрямляются в наконечник, ручка — в стержень стрелки. */
@Composable
internal fun SearchMorph(back: Boolean) {
    val progress by animateFloatAsState(if (back) 1f else 0f, if (LocalReduceMotion.current) snap() else tween(240), label = "Лупа")
    val color = LocalContentColor.current
    val path = remember { Path() }
    Canvas(Modifier.size(24.dp)) {
        val p = progress
        val scale = size.minDimension / 24f
        fun point(x: Float, y: Float, endX: Float, endY: Float) =
            Offset((x + (endX - x) * p) * scale, (y + (endY - y) * p) * scale)
        path.rewind()
        val origin = (PI * (.25 + .75 * p)).toFloat()
        for (sign in -1..1 step 2) {
            for (i in 0..24) {
                val t = i / 24f
                val angle = origin + PI.toFloat() * sign * t
                val v = point(10f + 6.5f * cos(angle), 10f + 6.5f * sin(angle), 4f + 7f * t, 12f - sign * 7f * t)
                if (i == 0) path.moveTo(v.x, v.y) else path.lineTo(v.x, v.y)
            }
        }
        drawPath(path, color, style = Stroke(width = 2f * scale, cap = StrokeCap.Round))
        val joint = point(10f + 6.5f * cos(origin), 10f + 6.5f * sin(origin), 4f, 12f)
        drawLine(color, joint, point(20f, 20f, 20f, 12f), 2f * scale, StrokeCap.Round)
    }
}

private val separators = Regex("[^\\p{L}\\p{N}]+")
private val fieldTag = Regex("(?:^|\\s)(?:artist|track|album|трек|исполнитель):")
internal fun String.searchTerms(): List<String> {
    val query = lowercase().replace('ё', 'е').trim()
    if (query.isBlank()) return emptyList()
    return query.replace(fieldTag, " ").split(separators).filter { it.isNotBlank() }.ifEmpty { listOf(query) }
}
internal fun String.matchesTerms(terms: List<String>): Boolean {
    if (terms.isEmpty()) return true
    val haystack = lowercase().replace('ё', 'е')
    return terms.all { it in haystack }
}

internal fun List<Song>.matching(terms: List<String>) = if (terms.isEmpty()) this else filter {
    "${it.title} ${it.artist} ${it.album.orEmpty()}".matchesTerms(terms)
}

/** Редактор находится вне LazyColumn: прокрутка списка не меняет его высоту и фокус. */
@Composable
internal fun TrackSearch(padding: PaddingValues, list: LazyListState, enabled: Boolean, playlists: Boolean = false,
    content: @Composable (PaddingValues, List<String>) -> Unit) {
    var query by rememberSaveable { mutableStateOf("") }
    var focused by remember { mutableStateOf(false) }
    val focus = LocalFocusManager.current
    val terms = remember(query, enabled) { if (enabled) query.searchTerms() else emptyList() }
    val active = enabled && (focused || query.isNotEmpty())
    fun change(value: String) {
        query = value
        list.requestScrollToItem(0)
    }
    fun close() { focus.clearFocus(); change("") }
    BackHandler(active) { close() }
    Column(Modifier.fillMaxSize()) {
        if (enabled) SearchField(Modifier.padding(top = padding.calculateTopPadding()).onFocusChanged { focused = it.isFocused },
            query, ::change, { focus.clearFocus() }, if (active) ::close else null,
            if (playlists) "Название плейлиста" else "Трек или исполнитель")
        content(if (enabled) PaddingValues(bottom = padding.calculateBottomPadding()) else padding, terms)
    }
}

internal fun LazyListScope.noMatches() {
    item { Text("Ничего не найдено", Modifier.padding(Metrics.gutter)) }
}
