package dev.mcrate.android

import android.content.Context
import androidx.compose.runtime.*
import java.io.File
import java.io.IOException
import java.net.URL
import java.security.MessageDigest
import javax.net.ssl.HttpsURLConnection
import kotlinx.coroutines.*

internal enum class LyricsSource(val title: String) { Services("Сервисы"), Hybrid("Сервисы + ИИ"), Local("Только ИИ") }

internal enum class SpeechModel(val title: String, val bytes: Long, val sha: String) {
    Tiny("Tiny", 32152673, "818710568da3ca15689e31a743197b520007872ff9576237bda97bd1b469c3d7"),
    Base("Base", 59707625, "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898"),
    Small("Small", 190085487, "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb");
    val filename get() = "ggml-${title.lowercase()}-q5_1.bin"
    fun file(context: Context) = File(context.noBackupFilesDir, filename)
}

internal class SpeechModels(private val context: Context, private val scope: CoroutineScope) {
    var ready by mutableStateOf(SpeechModel.entries.filter { it.file(context).length() == it.bytes }.toSet())
        private set
    var current by mutableStateOf<SpeechModel?>(null)
        private set
    var progress by mutableIntStateOf(0)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    private var job: Job? = null

    fun cancel() { job?.cancel() }
    fun remove(model: SpeechModel) {
        if (model.file(context).delete()) ready -= model
    }

    fun download(model: SpeechModel) {
        if (current != null || model in ready) return
        current = model
        progress = 0
        error = null
        job = scope.launch {
            try {
                withContext(Dispatchers.IO) { receive(model) }
            } catch (_: IOException) {
                error = "Не удалось загрузить модель. Проверьте сеть и свободное место."
            } finally {
                if (model.file(context).length() == model.bytes) ready += model
                current = null
            }
        }
    }

    private suspend fun receive(model: SpeechModel) {
        val revision = "5359861c739e955e79d9a303bcbc70fb988958b1"
        val url = URL("https://huggingface.co/ggerganov/whisper.cpp/resolve/$revision/${model.filename}?download=true")
        val conn = url.openConnection() as HttpsURLConnection
        val dest = model.file(context)
        val temp = File(dest.path + ".part")
        val hash = MessageDigest.getInstance("SHA-256")
        try {
            conn.connectTimeout = 15000
            conn.readTimeout = 20000
            if (conn.responseCode != 200) throw IOException()
            conn.inputStream.use { input -> temp.outputStream().use { out ->
                val buf = ByteArray(65536)
                var total = 0L
                while (true) {
                    currentCoroutineContext().ensureActive()
                    val n = input.read(buf)
                    if (n < 0) break
                    total += n
                    if (total > model.bytes) throw IOException()
                    hash.update(buf, 0, n)
                    out.write(buf, 0, n)
                    progress = (total * 100 / model.bytes).toInt()
                }
            } }
            val actual = hash.digest().joinToString("") { "%02x".format(it) }
            if (actual != model.sha || temp.length() != model.bytes) throw IOException()
            currentCoroutineContext().ensureActive()
            if (!temp.renameTo(dest)) throw IOException()
        } finally {
            conn.disconnect()
            temp.delete()
        }
    }
}
