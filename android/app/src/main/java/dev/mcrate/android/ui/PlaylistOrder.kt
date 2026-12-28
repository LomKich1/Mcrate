package dev.mcrate.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Menu
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.*
import kotlinx.coroutines.delay

internal class PlaylistOrder(val list: LazyListState, val section: String, initial: List<Song>, val save: (Song, Int) -> Unit) {
    var editing by mutableStateOf(false)
    var rows by mutableStateOf(initial)
    var dragged by mutableStateOf<String?>(null)
    var top by mutableFloatStateOf(0f)
    private var height = 0
    private var firstRow = 0
    private fun visible(id: String) = list.layoutInfo.visibleItemsInfo.firstOrNull { it.key == "$section:$id" }
    fun offset(id: String) = top - (visible(id)?.offset ?: top.toInt())
    fun start(song: Song) {
        val info = visible(song.id) ?: return
        firstRow = info.index - rows.indexOf(song)
        height = info.size
        top = info.offset.toFloat()
        dragged = song.id
    }
    fun drag(delta: Float) {
        val id = dragged ?: return
        val layout = list.layoutInfo
        top = (top + delta).coerceIn(0f, (layout.viewportEndOffset - height).coerceAtLeast(0).toFloat())
        val hit = layout.visibleItemsInfo.firstOrNull { top + height / 2 in it.offset.toFloat()..(it.offset + it.size).toFloat() } ?: return
        val to = hit.index - firstRow
        val from = rows.indexOfFirst { it.id == id }
        if (from < 0 || to !in rows.indices || to == from) return
        // Не даём LazyColumn прокрутить весь список вслед за ключом первой строки.
        if (list.firstVisibleItemIndex == hit.index || list.firstVisibleItemIndex == visible(id)?.index)
            list.requestScrollToItem(list.firstVisibleItemIndex, list.firstVisibleItemScrollOffset)
        rows = rows.toMutableList().apply { add(to, removeAt(from)) }
    }
    suspend fun scroll() {
        while (dragged != null) {
            delay(16)
            val edge = height * .55f
            val bottom = list.layoutInfo.viewportEndOffset - height - top
            val by = when {
                top < edge -> top - edge
                bottom < edge -> edge - bottom
                else -> 0f
            }
            if (by != 0f && list.scrollBy(by * .22f) != 0f) drag(0f)
        }
    }
}

@Composable
internal fun rememberOrder(list: LazyListState, section: String, songs: List<Song>, id: ULong, app: McrateApplication): PlaylistOrder {
    val order = remember(id) { PlaylistOrder(list, section, songs) { song, to -> app.moveTrack(id, song, to) } }
    LaunchedEffect(songs) {
        order.dragged = null
        order.rows = songs
        if (songs.size < 2) order.editing = false
    }
    LaunchedEffect(order.dragged) { if (order.dragged != null) order.scroll() }
    BackHandler(order.editing) { order.dragged = null; order.rows = songs; order.editing = false }
    return order
}

@Composable
internal fun OrderHandle(order: PlaylistOrder, song: Song) {
    fun move(delta: Int): Boolean {
        val index = order.rows.indexOf(song) + delta
        if (index !in order.rows.indices) return false
        order.save(song, index)
        return true
    }
    Box(Modifier.size(Metrics.touch).semantics {
        contentDescription = "Переместить ${song.title}"
        customActions = listOf(CustomAccessibilityAction("Выше") { move(-1) }, CustomAccessibilityAction("Ниже") { move(1) })
    }.pointerInput(order, song.id) {
        var before = order.rows
        detectDragGestures(onDragStart = { before = order.rows; order.start(song) }, onDragCancel = {
            if (order.dragged == song.id) { order.rows = before; order.dragged = null }
        }, onDragEnd = {
            if (order.dragged == song.id) {
                order.dragged = null
                if (before != order.rows) order.save(song, order.rows.indexOf(song))
            }
        }) { change, amount -> change.consume(); order.drag(amount.y) }
    }, contentAlignment = Alignment.Center) {
        Icon(Icons.Rounded.Menu, null, tint = MaterialTheme.colorScheme.primary)
    }
}
