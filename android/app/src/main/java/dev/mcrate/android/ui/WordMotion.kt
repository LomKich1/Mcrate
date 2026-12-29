package dev.mcrate.android

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.sp
import uniffi.mcrate_ffi.LineInfo
import uniffi.mcrate_ffi.WordInfo

private fun smooth(time: Long, duration: Float): Float {
    val x = (time / duration).coerceIn(0f, 1f)
    return x * x * (3f - 2f * x)
}

internal fun wordLight(ms: Long, start: Long, still: Boolean): Float {
    val lit = if (still) { if (ms >= start) 1f else 0f } else smooth(ms - start + 50, 125f)
    return .38f + .62f * lit
}

private data class Fragment(val bounds: Rect, val word: WordInfo?, val stop: Long)

private fun TextLayoutResult.fragments(line: LineInfo): List<Fragment> {
    val result = mutableListOf<Fragment>()
    var index = 0
    for (token in Regex("\\S+").findAll(line.text)) {
        val start = token.range.first
        val cursor = token.range.last + 1
        val word = line.words.getOrNull(index)?.takeIf { it.text == token.value }
        if (word != null) index++
        val stop = if (word == null) 0L else minOf(word.endMs + 160, (line.words.getOrNull(index)?.startMs ?: word.endMs + 160) + 80)
        for (row in getLineForOffset(start)..getLineForOffset(cursor - 1)) {
            val first = maxOf(start, getLineStart(row))
            val end = minOf(cursor, getLineEnd(row))
            if (end <= first) continue
            var bounds = getBoundingBox(first)
            for (offset in first + 1 until end) {
                val box = getBoundingBox(offset)
                bounds = Rect(minOf(bounds.left, box.left), minOf(bounds.top, box.top),
                    maxOf(bounds.right, box.right), maxOf(bounds.bottom, box.bottom))
            }
            result.add(Fragment(bounds, word, stop))
        }
    }
    return if (index == line.words.size) result else emptyList()
}

/** Используем готовую раскладку строки: изменение масштаба слова не сдвигает соседей. */
@Composable
internal fun SingingLine(line: LineInfo, modifier: Modifier, time: () -> Long) {
    val still = LocalReduceMotion.current
    val color = MaterialTheme.colorScheme.onSurface
    var layout by remember(line) { mutableStateOf<TextLayoutResult?>(null) }
    Text(line.text, modifier.drawWithCache {
        val measured = layout
        val pieces = measured?.fragments(line).orEmpty()
        onDrawWithContent {
            if (measured == null || pieces.isEmpty()) { drawContent(); return@onDrawWithContent }
            val ms = time()
            for ((bounds, word, stop) in pieces) {
                val t = if (still || word == null) 0f else minOf(smooth(ms - word.startMs + 50, 125f), smooth(stop - ms, 140f))
                val zoom = 1f + minOf(.12f, 5.sp.toPx() / bounds.width.coerceAtLeast(1f)) * t
                val lift = 2.7.sp.toPx() * t
                withTransform({
                    translate(0f, -lift)
                    scale(zoom, zoom, bounds.center)
                }) {
                    clipRect(bounds.left - 1f, bounds.top, bounds.right + 1f, bounds.bottom) {
                        drawText(measured, color = color.copy(alpha = if (word == null) 1f else wordLight(ms, word.startMs, still)))
                    }
                }
            }
        }
    }, onTextLayout = { layout = it }, color = color, fontWeight = FontWeight.Bold,
        fontSize = 17.sp, lineHeight = 22.sp, textAlign = TextAlign.Center)
}
