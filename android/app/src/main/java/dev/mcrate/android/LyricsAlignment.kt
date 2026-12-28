package dev.mcrate.android

import uniffi.mcrate_ffi.LineInfo
import uniffi.mcrate_ffi.SongText
import uniffi.mcrate_ffi.WordInfo

/** Сопоставляем слова по порядку, чтобы одинаковые припевы не привязались к первому. */
internal fun alignLyrics(source: SongText, heard: List<WordInfo>): SongText? {
    val lines = source.lines.filterNot { it.text.isBlank() || it.text.trim().matches(Regex("\\[[^]]+]")) }
    val rows = lines.map { it.text.trim().split(Regex("\\s+")) }
    val text = rows.flatten()
    if (text.isEmpty() || heard.isEmpty() || text.size.toLong() * heard.size > 6000000L) return null
    val matched = matchVoice(text, heard)
    val result = mutableListOf<LineInfo>()
    var at = 0
    for ((index, row) in rows.withIndex()) {
        val line = lines[index]
        val times = row.mapIndexedNotNull { j, word ->
            heard.getOrNull(matched[at + j])?.let { WordInfo(it.startMs, it.endMs, word) }
        }
        at += row.size
        val anchor = line.timeMs.takeIf { it >= 0 } ?: times.firstOrNull()?.startMs ?: return null
        if (result.lastOrNull()?.timeMs?.let { it > anchor } == true) return null
        val full = times.size == row.size && times.first().startMs >= anchor - 500 &&
            (lines.getOrNull(index + 1)?.timeMs?.takeIf { it >= 0 } ?: Long.MAX_VALUE) > times.last().startMs
        result += LineInfo(anchor, line.text, if (full) times else emptyList())
    }
    if (source.lines.first().timeMs >= 0 && result.none { it.words.isNotEmpty() }) return null
    return SongText(result, false, source.source + " · Whisper")
}

private fun matchVoice(text: List<String>, heard: List<WordInfo>): IntArray {
    fun clean(s: String) = s.lowercase().replace('ё', 'е').filter { it.isLetterOrDigit() }
    val tokens = heard.map { clean(it.text) }
    val moves = Array(text.size) { ByteArray(tokens.size) }
    val best = IntArray(tokens.size + 1)
    for ((i, word) in text.withIndex()) {
        val key = clean(word)
        var before = 0
        for ((j, token) in tokens.withIndex()) {
            val up = best[j + 1]
            if (key.isNotEmpty() && token == key) {
                moves[i][j] = 1
                best[j + 1] = before + 1
            } else if (best[j] > up) {
                moves[i][j] = 2
                best[j + 1] = best[j]
            }
            before = up
        }
    }
    val matches = IntArray(text.size) { -1 }
    var i = text.lastIndex
    var j = tokens.lastIndex
    while (i >= 0 && j >= 0) when (moves[i][j].toInt()) {
        1 -> matches[i--] = j--
        2 -> j--
        else -> i--
    }
    return matches
}
