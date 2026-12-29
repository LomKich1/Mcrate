package dev.mcrate.android

import android.net.Uri
import android.provider.DocumentsContract
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.*
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.first
import uniffi.mcrate_ffi.AccountException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.mcrate_ffi.CloudList
import uniffi.mcrate_ffi.encodeLikesCache
import java.io.File
import java.util.UUID

@RunWith(AndroidJUnit4::class)
class CollectionTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    private val song = Song("soundcloud:17", "Трек из аккаунта", "Автор", null, 17000)

    @Test
    fun encryptedLikesAvailableWithoutNetworkAndRemovedOnLogout() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val name = "fixture-${UUID.randomUUID()}"
        val store = TokenStore(activity, name)
        val scope = MainScope()
        try {
            store.save("synthetic-data")
            store.saveLikes(checkNotNull(encodeLikesCache("123", listOf(song.info()))))
            val file = File(activity.noBackupFilesDir, "$name.likes.bin")
            check(!file.readBytes().decodeToString().contains(song.title))
            val fresh = TokenStore(activity, name)
            val refresh = CloudRefresh(scope, Dispatchers.IO, fresh, { error("Сеть не нужна") }, { emptyList() })
            refresh.cached()
            check(refresh.state.value.owner == "123" && refresh.state.value.likes == listOf(song))
            val oldSnapshot = file.readBytes()
            refresh.clear()
            fresh.save("other-synthetic-data")
            check(!file.exists())
            file.writeBytes(oldSnapshot)
            refresh.cached()
            check(refresh.state.value.owner == null)
            fresh.clear()
            check(refresh.state.value.likes.isEmpty() && !file.exists() && store.loadLikes() == null)
        } finally { scope.cancel(); store.clear() }
    }

    @Test
    fun networkErrorKeepsSnapshotAndOldResponseCannotReplaceNewOwner() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val store = TokenStore(activity, "fixture-${UUID.randomUUID()}")
        val scope = MainScope()
        val io = Dispatchers.IO.limitedParallelism(1)
        val pending = CountDownLatch(1)
        val release = CountDownLatch(1)
        val next = song.copy(id = "soundcloud:25")
        var call = 0
        val refresh = CloudRefresh(scope, io, store, {
            when (++call) {
                1 -> throw AccountException.Network()
                2 -> { pending.countDown(); release.await(5, TimeUnit.SECONDS); listOf(song.info()) }
                else -> listOf(next.info())
            }
        }, { emptyList() })
        try {
            store.save("synthetic-data")
            val snapshot = checkNotNull(encodeLikesCache("123", listOf(song.info())))
            store.saveLikes(snapshot)
            runBlocking {
                withContext(io) { refresh.cached(); refresh.connect("123", true) }
                val failed = withTimeout(5000) { refresh.state.first { !it.refreshing && it.likesError != null } }
                check(failed.likes == listOf(song) && store.loadLikes() == snapshot)
                withContext(io) { refresh.connect("123", true) }
                check(pending.await(5, TimeUnit.SECONDS))
                withContext(io) { refresh.connect("456", true); check(refresh.state.value.likes.isEmpty()) }
                withTimeout(5000) { refresh.state.first { !it.refreshing && it.likes == listOf(next) } }
                release.countDown()
                withContext(io) { refresh.clear() }
                scope.coroutineContext.job.cancelAndJoin()
                refresh.cached()
                check(refresh.state.value.owner == "456" && refresh.state.value.likes == listOf(next))
            }
        } finally { release.countDown(); scope.cancel(); store.clear() }
    }

    @Test
    fun localLikesSurviveEmptyResponsesLogoutAndRestart() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val name = "likes-${UUID.randomUUID()}"
        val dir = File(activity.cacheDir, name).apply { mkdirs() }
        val tokens = TokenStore(activity, name)
        val scope = MainScope()
        val io = Dispatchers.IO.limitedParallelism(1)
        val extra = song.copy(id = "soundcloud:29")
        val local = song.copy(id = "youtube-music:aB_123-xYz0")
        try {
            tokens.save("synthetic-data")
            tokens.saveLikes(checkNotNull(encodeLikesCache("123", listOf(song.info(), extra.info()))))
            uniffi.mcrate_ffi.MusicLibrary.open(dir.path).use { library ->
                library.toggleLike(local.info())
                val refresh = CloudRefresh(scope, io, tokens, { emptyList() }, { emptyList() }) {
                    library.importCloudLikes("soundcloud", it)
                }
                runBlocking {
                    withContext(io) { refresh.cached() }
                    check(library.collection().likes.map { it.id } == listOf(local.id, song.id, extra.id))
                    withContext(io) { refresh.connect("123", true) }
                    withTimeout(5000) { refresh.state.first { !it.refreshing && it.likes.isEmpty() } }
                    check(library.collection().likes.size == 3)
                    library.toggleLike(song.info())
                    withContext(io) { refresh.clear(); tokens.clear() }
                }
            }
            uniffi.mcrate_ffi.MusicLibrary.open(dir.path).use { library ->
                check(library.importCloudLikes("soundcloud", listOf(song.info(), extra.info())) == 0u)
                check(library.collection().likes.map { it.id } == listOf(local.id, extra.id))
            }
        } finally { scope.cancel(); tokens.clear(); dir.deleteRecursively() }
        Unit
    }

    @Test
    fun oneLibraryWithNoDuplicatesAndNoCloudOverlay() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val app = activity.application as McrateApplication
        val local = song.copy(id = "youtube-music:17", title = "На устройстве")
        val original = LibraryState(likes = listOf(local, song), playlists = listOf(Mix("Локальный", listOf(local), 1uL)))
        val more = song.copy(id = "soundcloud:18", title = "Ещё трек")
        val cloud = CloudCollection("123", listOf(song, more), listOf(CloudList("1", "Из облака", null, 8u)))
        check(original.withAccount(cloud).likes == listOf(local, song))
        val merged = original.copy(likes = listOf(local, song, more)).withAccount(cloud)
        check(merged.withAccount(CloudCollection()).likes == listOf(local, song, more))
        check(original.likes == listOf(local, song) && original.playlists.size == 1)
        val page = mutableStateOf<CollectionKind?>(null)
        var opened: Destination? = null
        runOnUiThread {
            activity.setContent {
                val music = Music(app, merged, Playback(), null, merged.likes.mapTo(hashSetOf()) { it.id })
                val actions = PageActions({}, {}) { page.value = (it as Destination.Category).kind }
                CompositionLocalProvider(LocalDetail provides { opened = it }) {
                    key(page.value) { CollectionPage(music, rememberLazyListState(), PaddingValues(0.dp), actions, page.value) }
                }
            }
        }
        onNodeWithText("Лайки SoundCloud").assertDoesNotExist()
        onNodeWithText("Плейлисты SoundCloud").assertDoesNotExist()
        onNodeWithText("Любимые").performClick()
        for (item in merged.likes) onNodeWithText(item.title).assertIsDisplayed()
        runOnIdle { page.value = CollectionKind.Lists }
        onNodeWithText("Локальный").performClick()
        runOnIdle { check(opened is Detail) }
        onNodeWithText("Из облака").performClick()
        runOnIdle { check(opened == CloudPage("123", CloudKind.Playlist, "Из облака", "1")) }
        runOnIdle { page.value = CollectionKind.Local }
        onNodeWithText("Выбрать аудиофайлы").assertIsDisplayed()
        onNodeWithText("Выбрать папку").assertIsDisplayed()
        Unit
    }

    @Test
    fun playlistDownloadButtonSavesBothTracks() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val app = activity.application as McrateApplication
        val fixtures = PlaybackTest()
        val songs = List(2) { fixtures.wave(app, "playlist-${UUID.randomUUID()}", 1).song() }
        val playlist = Mix("Проверка загрузки", songs, 42uL)
        runBlocking { app.offline.ready() }
        runOnUiThread {
            activity.setContent {
                val music = Music(app, LibraryState(playlists = listOf(playlist)), Playback(), null, emptySet())
                DetailPage(music, Detail(CollectionKind.Lists, playlist), PaddingValues(0.dp))
            }
        }
        for (label in listOf("Слушать", "Перемешать", "Поделиться", "Меню плейлиста")) {
            onNodeWithContentDescription(label).assertIsDisplayed()
        }
        onNodeWithContentDescription("Скачать все").assertIsDisplayed().performClick()
        waitUntil(10000) { app.offline.batch.value == null && songs.all { item -> app.library.value.downloaded.any { it.id == item.id } } }
        for (item in songs) check(app.offlineFile(item.id)?.length() == 32044L)
        onNodeWithContentDescription("Скачать все").assertIsDisplayed()
        Unit
    }

    @Test
    fun folderRecursionSkipsCyclesAndHandlesInaccessibleBranches() {
        val dir = DocumentsContract.Document.MIME_TYPE_DIR
        val tree = mapOf(
            "a" to listOf(FolderEntry("b", "B", dir), FolderEntry("1", "01.bin", "audio/flac"), FolderEntry("c", "C", dir)),
            "b" to listOf(FolderEntry("a", "A", dir), FolderEntry("1", "01.bin", "audio/flac"),
                FolderEntry("2", "02.MP3", "application/octet-stream"), FolderEntry("3", "img.png", "image/png")),
        )
        val found = mutableListOf<String>()
        val errors = scanAudio("a", { tree[it] ?: throw SecurityException() }) { found.add(it.id) }
        check(errors == 1 && found == listOf("1", "2"))
        val raw = DocumentsContract.buildDocumentUri("test.provider", "music/1")
        val folder = DocumentsContract.buildTreeDocumentUri("test.provider", "music")
        val child = DocumentsContract.buildDocumentUriUsingTree(folder, "music/1")
        check(documentKey(raw) == documentKey(child))
        val file = song.copy(id = "local:$raw")
        val nested = song.copy(id = "local:$child")
        check(newDocuments(emptyList(), listOf(file.info(), nested.info())).size == 1)
        check(newDocuments(listOf(file), listOf(nested.info())).isEmpty())
        check(newDocuments(listOf(nested), listOf(file.info())).isEmpty())
        check(documentKey(Uri.parse("content://test.provider/f/1")) != documentKey(raw))
    }

    @Test
    fun barsMoveOnlyWithAnimationEnabled() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val reduced = mutableStateOf(false)
        runOnUiThread {
            activity.setContent {
                CompositionLocalProvider(LocalReduceMotion provides reduced.value) {
                    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                        Box(Modifier.size(24.dp).background(Color.Black).testTag("bars")) { PlayingBars(Color.White) }
                    }
                }
            }
        }
        fun pixels(): Int {
            val p = onNodeWithTag("bars").captureToImage().toPixelMap()
            return (0 until p.width).sumOf { x -> (0 until p.height).count { y -> p[x, y].red > .5f } }
        }
        mainClock.autoAdvance = false
        try {
            for (mode in listOf(false, true)) {
                runOnUiThread { reduced.value = mode }
                val frames = List(5) { mainClock.advanceTimeBy(96); pixels() }
                check((frames.distinct().size == 1) == mode) { "$mode: $frames" }
            }
        } finally { mainClock.autoAdvance = true }
    }

    @Test
    fun materialHeaderFadesOnlyAtItsBottomEdge() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        runOnUiThread {
            activity.setContent {
                MaterialTheme(colorScheme = darkColorScheme(surface = Color.Black)) {
                    Box(Modifier.size(200.dp).background(Color.White).testTag("fade")) { PageEdge(100.dp) }
                }
            }
        }
        val p = onNodeWithTag("fade").captureToImage().toPixelMap()
        fun at(dp: Int) = p[15, dp * p.height / 200].red
        check(at(92) < .02f && at(104) in .42f.. .58f && at(116) > .98f && at(190) > .98f)
    }
}
