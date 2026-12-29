package dev.mcrate.android

import androidx.activity.compose.setContent
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.*
import org.junit.*
import uniffi.mcrate_ffi.*

class SpeechTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test fun highlightAndAlignment() = with(compose) {
        val words = listOf(WordInfo(120, 420, "один"), WordInfo(510, 810, "два"), WordInfo(980, 1300, "три"))
        val source = SongText(listOf(LineInfo(-1, "Один, два"), LineInfo(-1, "три")), false, "test")
        val data = checkNotNull(alignLyrics(source, words))
        check(data.lines.map { it.timeMs } == listOf(120L, 980L))
        check(data.lines.first().words.first().text == "Один,")
        check(wordLight(300, 510, false) < .45f && wordLight(650, 510, false) == 1f)
        val clock = mutableLongStateOf(240L)
        runOnUiThread { activity.setContent { SingingLine(data.lines.first(), Modifier.testTag("words")) { clock.longValue } } }
        val line = onNodeWithTag("words")
        val before = line.fetchSemanticsNode().boundsInRoot
        line.captureToImage()
        runOnIdle { clock.longValue = 650 }
        check(line.fetchSemanticsNode().boundsInRoot == before)
        line.captureToImage()
        Unit
    }

    @Test fun partialLyricsKeepOriginalTextAndSeparateRefrains() {
        val lines = listOf(LineInfo(1000, "Яркая синяя комета"), LineInfo(4000, "Облака"), LineInfo(6000, "Яркая синяя комета"))
        val heard = listOf(WordInfo(1100, 1300, "яркая"), WordInfo(2000, 2200, "кометы"), WordInfo(6400, 6600, "комета"))
        val result = checkNotNull(alignLyrics(SongText(lines, false, "test"), heard))
        check(result.lines.map { it.text } == lines.map { it.text })
        check(result.lines.map { it.timeMs } == lines.map { it.timeMs })
        check(result.lines.map { it.words.size } == listOf(2, 0, 1))
        check(result.lines.last().words.single().startMs == 6400L)
        val plain = SongText(lines.map { it.copy(timeMs = -1) }, false, "test")
        check(checkNotNull(alignLyrics(plain, heard)).lines.joinToString("\n") { it.text } == lines.joinToString("\n") { it.text })
        check(alignLyrics(plain, listOf(WordInfo(1, 2, "другое"))) == null)
    }

    @Test fun chooseModel() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val prefs = activity.preferences()
        val original = prefs.appearance()
        try {
            onNode(hasContentDescription("Настройки") and SemanticsMatcher("Видимая") { !it.boundsInRoot.isEmpty }).performClick()
            onNodeWithText("Текст и нейросети").performScrollTo().performClick()
            onNodeWithText("Только ИИ").performClick()
            onNodeWithText("Small").performClick()
            waitForIdle()
            check(prefs.appearance().speechModel == SpeechModel.Small && prefs.appearance().lyricsSource == LyricsSource.Local)
        } finally { prefs.save(original) }
    }

    @Test fun clearingTranscriptsDoesNotRemoveModels() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val app = activity.application as McrateApplication
        val file = Transcript(app, Song("soundcloud:1", "Тест", "", null, 5000), SpeechModel.Base)
        val sizes = SpeechModel.entries.map { it.file(app).length() }
        runBlocking { file.save(listOf(WordInfo(10, 300, "тест"))) }
        runOnUiThread { activity.setContent { LyricsCacheOptions() } }
        onNodeWithText("Очистить кэш текстов").performClick()
        onNodeWithText("Отмена").performClick()
        check(runBlocking { file.read() } != null)
        onNodeWithText("Очистить кэш текстов").performClick()
        onNodeWithText("Очистить").performClick()
        waitUntil(5000) { Transcript.count(app) == 0 }
        check(runBlocking { file.read() } == null)
        check(sizes == SpeechModel.entries.map { it.file(app).length() })
    }

    @Test fun armCapabilities() {
        val full = "Features : fp asimdhp fphp asimddp atomics crc32 i8mm"
        check(supportsFastWhisper(full))
        check(!supportsFastWhisper(""))
        check(!supportsFastWhisper(full.replace("asimddp", "asimddp2")))
        check(!supportsFastWhisper("$full\nFeatures: fp asimd"))
    }

    @Test fun mobileWhisper() = with(compose) {
        Assume.assumeTrue(InstrumentationRegistry.getArguments().getString("speech") == "true")
        check(activity.packageName == "dev.mcrate.android.smoke")
        val app = activity.application as McrateApplication
        val models = app.speechModels
        val args = InstrumentationRegistry.getArguments()
        val model = SpeechModel.valueOf(args.getString("model") ?: "Tiny")
        if (model !in models.ready) {
            runOnUiThread { models.download(model) }
            waitUntil(120000) { models.current == null }
            check(model in models.ready) { models.error.orEmpty() }
        }
        val fixture = java.io.File(app.cacheDir, "fixtures/spoken.wav")
        val song = if (fixture.exists()) {
            val uri = androidx.core.content.FileProvider.getUriForFile(app, "${app.packageName}.fixtures", fixture)
            Song("local:$uri", "Тест", "", null, 0L)
        } else PlaybackTest().wave(activity, "voice", 3).song()
        var seconds = 0
        runBlocking {
            val started = android.os.SystemClock.elapsedRealtime()
            val words = Whisper.run(app, song, model) { seconds = it }
            val elapsed = android.os.SystemClock.elapsedRealtime() - started
            android.util.Log.i("McrateBench", "$model fast=${Whisper.accelerated} audio=$seconds elapsedMs=$elapsed words=${words.size}")
            if (fixture.exists()) {
                check(words.size >= 3 && words.last().startMs > words.first().startMs) { "Нет слов или меток: ${words.size}" }
            } else check(seconds == 3)
            val transcript = Transcript(app, song, model)
            transcript.save(words)
            check(words == transcript.read())
        }
    }
}
