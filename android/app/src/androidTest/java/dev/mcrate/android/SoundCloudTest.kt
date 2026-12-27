package dev.mcrate.android

import androidx.activity.compose.setContent
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import java.io.File
import java.util.UUID
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class SoundCloudTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    @Test
    fun encryptedStoreSurvivesReopenRejectsTamperingAndClears() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val name = "test-${UUID.randomUUID()}"
        val token = "fabricated-${UUID.randomUUID()}"
        val store = TokenStore(activity, name)
        val file = File(activity.noBackupFilesDir, "$name.bin")
        try {
            check(store.load() == null)
            store.save(token)
            val first = file.readBytes()
            check(!first.decodeToString().contains(token))
            check(TokenStore(activity, name).load() == token)
            store.save(token)
            val bytes = file.readBytes()
            check(!first.contentEquals(bytes))
            bytes[bytes.lastIndex] = (bytes.last().toInt() xor 1).toByte()
            file.writeBytes(bytes)
            check(runCatching { store.load() }.isFailure)
            store.clear()
            check(!file.exists() && store.load() == null)
        } finally { store.clear() }
    }

    @Test
    fun dialogDoesNotSaveTextOrSubmitWhenDismissed() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val visible = mutableStateOf(true)
        var submitted = false
        runOnUiThread {
            activity.setContent { if (visible.value) TokenDialog({ visible.value = false }) { submitted = true } }
        }
        onNodeWithText("Войти").assertIsNotEnabled()
        onNodeWithTag("cloudToken").performTextInput("fabricated-for-ui-test")
        onNodeWithText("Войти").assertIsEnabled()
        onNodeWithText("Отмена").performClick()
        onNodeWithTag("cloudToken").assertDoesNotExist()
        runOnIdle { visible.value = true }
        onNodeWithText("Войти").assertIsNotEnabled()
        check(!submitted)
    }

    @Test
    fun invalidInputRejectedLocallyWithoutPersisting() = with(compose) {
        check(activity.packageName == "dev.mcrate.android.smoke")
        val name = "test-${UUID.randomUUID()}"
        val store = TokenStore(activity, name)
        val app = activity.application as McrateApplication
        val scope = kotlinx.coroutines.MainScope()
        try {
            val session = SoundCloudSession(scope, store) { uniffi.mcrate_ffi.OnlineCatalog.open(app.cacheDir.absolutePath) }
            runOnUiThread { session.login("not a token!") }
            val result = runBlocking { withTimeout(10000) { session.state.first { !it.busy } } }
            check(result.profile == null && !result.saved && store.load() == null)
            check(result.message?.contains("Введите только") == true)
        } finally {
            scope.coroutineContext[kotlinx.coroutines.Job]?.cancel()
            store.clear()
        }
    }
}
