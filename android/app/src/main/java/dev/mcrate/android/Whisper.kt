package dev.mcrate.android

import android.util.AtomicFile
import java.io.File
import java.security.MessageDigest
import kotlin.coroutines.resume
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONArray
import uniffi.mcrate_ffi.LineInfo
import uniffi.mcrate_ffi.SongText
import uniffi.mcrate_ffi.WordInfo

// При неизвестном составе ядер или недоступном cpuinfo используем базовую ARM64-сборку.
internal fun supportsFastWhisper(cpuInfo: String): Boolean {
    val features = cpuInfo.lineSequence().filter { it.substringBefore(':').trim() == "Features" }
        .map { it.substringAfter(':').trim().split(Regex("\\s+")).toSet() }.toList()
    val required = setOf("asimdhp", "fphp", "asimddp", "atomics", "crc32")
    return features.isNotEmpty() && features.all { it.containsAll(required) }
}

internal object Whisper {
    val accelerated = runCatching { supportsFastWhisper(File("/proc/cpuinfo").readText()) }.getOrDefault(false) &&
        runCatching { System.loadLibrary("mcrate_whisper_fast") }.isSuccess
    init { if (!accelerated) System.loadLibrary("mcrate_whisper") }
    private external fun open(path: String): Long
    private external fun decode(ptr: Long, pcm: FloatArray): ByteArray?
    private external fun cancel(ptr: Long)
    private external fun close(ptr: Long)
    private val lock = Mutex()

    suspend fun run(app: McrateApplication, song: Song, model: SpeechModel, progress: (Int) -> Unit): List<WordInfo> =
        withContext(Dispatchers.Default) {
            lock.withLock {
                var ptr = 0L
                try {
                    process(app, song, progress) {
                        if (ptr == 0L) ptr = open(model.file(app).path)
                        check(ptr != 0L)
                        ptr
                    }
                } finally { if (ptr != 0L) close(ptr) }
            }
        }

    private suspend fun process(app: McrateApplication, song: Song, progress: (Int) -> Unit, session: () -> Long): List<WordInfo> {
        val words = mutableListOf<WordInfo>()
        var offset = 0L
        app.voiceAudio(song) { pcm ->
            currentCoroutineContext().ensureActive()
            require(offset < 1200000L)
            val ptr = session()
            val result = suspendCancellableCoroutine<ByteArray?> { cont ->
                cont.invokeOnCancellation { cancel(ptr) }
                cont.resume(decode(ptr, pcm))
            }
            val end = offset + pcm.size * 1000L / VoiceRate
            for (row in checkNotNull(result).decodeToString().lineSequence()) {
                val columns = row.split('\t', limit = 3)
                if (columns.size != 3 || columns[2].isBlank()) continue
                val start = (offset + columns[0].toLong()).coerceIn(offset, end)
                val finish = (offset + columns[1].toLong()).coerceIn(start, end)
                words.add(WordInfo(start, finish, columns[2]))
            }
            offset = end
            progress((offset / 1000).toInt())
        }
        return words.sortedBy { it.startMs }
    }
}

internal class Transcript(app: McrateApplication, song: Song, private val model: SpeechModel) {
    private val key = MessageDigest.getInstance("SHA-256").digest("${model.sha}:${song.id}:${song.duration}".toByteArray())
        .joinToString("") { "%02x".format(it) }
    private val file = AtomicFile(File(folder(app), "$key.json"))

    companion object {
        private fun folder(app: McrateApplication) = File(app.noBackupFilesDir, "lyrics")
        fun count(app: McrateApplication) = folder(app).listFiles()?.count { it.extension == "json" } ?: 0
        fun clear(app: McrateApplication): Boolean {
            val dir = folder(app)
            return !dir.exists() || dir.deleteRecursively()
        }
    }

    suspend fun read(): List<WordInfo>? = withContext(Dispatchers.IO) {
        runCatching {
            val json = JSONArray(file.readFully().decodeToString())
            List(json.length()) { i -> json.getJSONArray(i).let { WordInfo(it.getLong(0), it.getLong(1), it.getString(2)) } }
        }.getOrNull()
    }

    suspend fun save(words: List<WordInfo>) = withContext(Dispatchers.IO) {
        val data = JSONArray()
        words.forEach { data.put(JSONArray().put(it.startMs).put(it.endMs).put(it.text)) }
        val out = file.startWrite()
        try {
            out.write(data.toString().toByteArray())
            file.finishWrite(out)
        } catch (e: Exception) { file.failWrite(out); throw e }
    }

    fun text(words: List<WordInfo>): SongText {
        val lines = mutableListOf<LineInfo>()
        var start = 0
        for (i in words.indices) {
            val next = words.getOrNull(i + 1)
            if (next != null && next.startMs - words[i].endMs < 650 && i - start < 6) continue
            val row = words.subList(start, i + 1)
            lines.add(LineInfo(row.first().startMs, row.joinToString(" ") { it.text }, row.toList()))
            start = i + 1
        }
        return SongText(lines, false, "Whisper ${model.title}")
    }
}
