package dev.mcrate.android

import uniffi.mcrate_ffi.LineInfo
import uniffi.mcrate_ffi.SongText
import uniffi.mcrate_ffi.WordInfo
import kotlin.math.abs

private val spaces = Regex("\\s+")
private val section = Regex("\\[[^]]+]")
private fun key(s: String) = s.lowercase().replace('ё', 'е').filter { it.isLetterOrDigit() }

/** Метки сервиса не заменяем. Ошибка в одной строке не отменяет разметку остальных. */
internal fun alignLyrics(source: SongText, heard: List<WordInfo>): SongText? {
    val lines = source.lines.filterNot { it.text.isBlank() || it.text.trim().matches(section) }
    if (lines.isEmpty() || heard.isEmpty()) return null
    val rows = lines.map { it.text.trim().split(spaces) }
    val timed = lines.all { it.timeMs >= 0 }
    val matches = if (timed) matchTimed(lines, rows, heard) else matchPlain(rows, heard)
    if (matches.none { it.isNotEmpty() }) return null
    val result = mutableListOf<LineInfo>()
    for ((i, line) in lines.withIndex()) {
        val words = line.words.ifEmpty { matches[i] }
        val time = if (timed) line.timeMs else words.firstOrNull()?.startMs
        if (time == null) {
            // Не придумываем время для пропущенных фраз: оставляем их рядом с ближайшей привязанной строкой.
            if (result.isNotEmpty()) {
                val prev = result.removeAt(result.lastIndex)
                result.add(prev.copy(text = prev.text + "\n" + line.text))
            }
            continue
        }
        val text = if (!timed && result.isEmpty() && i > 0) lines.take(i + 1).joinToString("\n") { it.text } else line.text
        result.add(LineInfo(time, text, words))
    }
    return SongText(result, false, source.source + " · Whisper")
}

private fun matchTimed(lines: List<LineInfo>, rows: List<List<String>>, heard: List<WordInfo>): List<List<WordInfo>> {
    var cursor = 0
    return lines.mapIndexed { i, line ->
        val start = line.timeMs
        val end = lines.getOrNull(i + 1)?.timeMs ?: (start + 20000)
        while (cursor < heard.size && heard[cursor].startMs < start - 650) cursor++
        var tail = cursor
        while (tail < heard.size && heard[tail].startMs < end + 350 && tail - cursor < 256) tail++
        val candidates = heard.subList(cursor, tail)
        val indexes = matchVoice(rows[i], candidates)
        val hits = indexes.count { it >= 0 }
        val strong = indexes.indices.any { indexes[it] >= 0 && key(rows[i][it]).length >= 4 }
        if (hits == 0 || (hits == 1 && !strong && rows[i].size > 1)) return@mapIndexed emptyList()
        val words = rows[i].mapIndexedNotNull { j, original ->
            val voice = candidates.getOrNull(indexes[j]) ?: return@mapIndexedNotNull null
            if (voice.startMs >= end || voice.endMs < start - 250) return@mapIndexedNotNull null
            val begin = maxOf(start, voice.startMs)
            WordInfo(begin, voice.endMs.coerceIn(begin, end), original)
        }
        if (words.isNotEmpty()) cursor += indexes.last { it >= 0 } + 1
        words
    }
}

private fun matchPlain(rows: List<List<String>>, heard: List<WordInfo>): List<List<WordInfo>> {
    val indexes = matchVoice(rows.flatten(), heard)
    var at = 0
    return rows.map { row ->
        val words = row.mapNotNull { original ->
            heard.getOrNull(indexes[at++])?.let { WordInfo(it.startMs, it.endMs, original) }
        }
        if (words.size >= 2 || words.singleOrNull()?.let { key(it.text).length >= 5 || row.size == 1 } == true) words else emptyList()
    }
}

/// Допускаем одну ошибку буквы у длинного слова, но точные совпадения всегда ценнее.
private fun similarity(a: String, b: String): Int {
    if (a.isEmpty() || b.isEmpty()) return 0
    if (a == b) return if (a.length < 3) 2 else 6
    if (minOf(a.length, b.length) < 5 || abs(a.length - b.length) > 1 || a.first() != b.first()) return 0
    var i = 0
    var j = 0
    var changed = false
    while (i < a.length && j < b.length) {
        if (a[i] == b[j]) { i++; j++; continue }
        if (changed) return 0
        changed = true
        if (a.length >= b.length) i++
        if (b.length >= a.length) j++
    }
    return 3
}

private fun matchVoice(text: List<String>, heard: List<WordInfo>): IntArray {
    val matches = IntArray(text.size) { -1 }
    if (text.size.toLong() * heard.size > 6000000L || heard.isEmpty()) return matches
    val tokens = heard.map { key(it.text) }
    val moves = Array(text.size) { ByteArray(tokens.size) }
    val best = IntArray(tokens.size + 1)
    for ((i, word) in text.withIndex()) {
        val target = key(word)
        var before = 0
        for ((j, token) in tokens.withIndex()) {
            val up = best[j + 1]
            val score = similarity(target, token)
            if (score > 0 && before + score > maxOf(up, best[j])) {
                moves[i][j] = 1
                best[j + 1] = before + score
            } else if (best[j] > up) {
                moves[i][j] = 2
                best[j + 1] = best[j]
            }
            before = up
        }
    }
    var i = text.lastIndex
    var j = tokens.lastIndex
    while (i >= 0 && j >= 0) when (moves[i][j].toInt()) {
        1 -> matches[i--] = j--
        2 -> j--
        else -> i--
    }
    return matches
}
