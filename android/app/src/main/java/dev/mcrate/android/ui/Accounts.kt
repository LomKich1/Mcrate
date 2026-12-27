package dev.mcrate.android

import android.app.Activity
import android.content.Context
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.ActivityResult
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts.StartIntentSenderForResult
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Cloud
import androidx.compose.material.icons.rounded.LinkOff
import androidx.compose.material.icons.automirrored.rounded.Logout
import androidx.compose.material.icons.rounded.PlayCircle
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import com.google.android.gms.auth.api.identity.*
import com.google.android.gms.common.ConnectionResult
import com.google.android.gms.common.GoogleApiAvailability
import com.google.android.gms.common.api.ApiException
import com.google.android.gms.common.api.CommonStatusCodes
import com.google.android.gms.common.api.Scope
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import javax.net.ssl.HttpsURLConnection
import kotlinx.coroutines.*
import org.json.JSONException
import org.json.JSONObject

/// Единственное разрешение: не запрашиваем почту и профиль Google ради названия канала.
private const val ReadYouTube = "https://www.googleapis.com/auth/youtube.readonly"
private val youtubeScopes = listOf(Scope(ReadYouTube))

/// Открытие настроек само по себе не должно запускать авторизацию или запросы к YouTube.
@Composable
internal fun AccountOptions() {
    val context = LocalContext.current.applicationContext
    val scope = rememberCoroutineScope()
    val youtube = remember(context, scope) { YouTubeAccess(context, scope) }
    val consent = rememberLauncherForActivityResult(StartIntentSenderForResult(), youtube::onConsent)
    var confirm by remember { mutableStateOf(false) }
    val rows = buildList {
        val title = when {
            youtube.busy -> "YouTube"
            youtube.linked -> "Проверить доступ к YouTube"
            else -> "Подключить YouTube"
        }
        val connect: () -> Unit = { youtube.authorize { consent.launch(it) } }
        add(Setting(Icons.Rounded.PlayCircle, title, youtube.status, action = if (youtube.busy) null else connect))
        if (youtube.linked && !youtube.busy) {
            add(Setting(Icons.AutoMirrored.Rounded.Logout, "Выйти из Mcrate", "Разрешение в Google сохранится", action = youtube::signOut))
            if (youtube.canRevoke) add(Setting(Icons.Rounded.LinkOff, "Отозвать доступ", "Отключить Mcrate от Google") {
                confirm = true
            })
        }
    }
    SettingsGroup("YouTube", *rows.toTypedArray())
    SettingsGroup("SoundCloud", Setting(Icons.Rounded.Cloud, "Вход недоступен",
        "Нужно зарегистрировать Mcrate в SoundCloud и настроить сервер для безопасного обмена кода на токен."))
    if (confirm) AlertDialog(
        onDismissRequest = { confirm = false }, title = { Text("Отозвать доступ Mcrate?") },
        text = { Text("Google отменит все разрешения Mcrate для этого аккаунта. При следующем подключении потребуется новое согласие.") },
        confirmButton = { TextButton(onClick = { confirm = false; youtube.revoke() }) { Text("Отозвать") } },
        dismissButton = { TextButton(onClick = { confirm = false }) { Text("Отмена") } },
    )
}

private class YouTubeAccess(private val context: Context, private val scope: CoroutineScope) {
    private val client = Identity.getAuthorizationClient(context)
    // На диске только признак прошлого подключения. Ни результат Google, ни канал не попадают в Bundle.
    private val preferences = context.getSharedPreferences("accounts", Context.MODE_PRIVATE)
    private var grant: AuthorizationResult? = null
    val canRevoke get() = grant != null
    var linked by mutableStateOf(preferences.getBoolean("youtube", false))
        private set
    var busy by mutableStateOf(false)
        private set
    var status by mutableStateOf(if (linked) "Подключали ранее. Проверьте доступ для управления разрешением."
        else "Не подключён · Только чтение данных YouTube")
        private set

    private fun finish(message: String) {
        busy = false
        status = message
    }

    private fun setGrant(result: AuthorizationResult?) {
        grant = result
        linked = result != null
        preferences.edit().putBoolean("youtube", linked).apply()
    }

    fun authorize(launch: (IntentSenderRequest) -> Unit) {
        if (busy) return
        if (GoogleApiAvailability.getInstance().isGooglePlayServicesAvailable(context) != ConnectionResult.SUCCESS) {
            return finish("Установите или обновите сервисы Google Play.")
        }
        // При повторной проверке пользователь может выбрать другой аккаунт. Не отзываем старое разрешение по ошибке.
        grant = null
        busy = true
        status = "Проверяем доступ…"
        val request = AuthorizationRequest.builder().setRequestedScopes(youtubeScopes)
            .setOptOutIncludingGrantedScopes(true).build()
        client.authorize(request).addOnCompleteListener { task ->
            if (!scope.isActive) return@addOnCompleteListener
            if (!task.isSuccessful) return@addOnCompleteListener failed(task.exception)
            val result = task.result
            val pending = result.pendingIntent
            if (pending == null) loadChannel(result)
            else try {
                launch(IntentSenderRequest.Builder(pending).build())
            } catch (_: RuntimeException) {
                finish("Не удалось открыть окно Google.")
            }
        }
    }

    fun onConsent(response: ActivityResult) {
        val data = response.data
        if (data == null) return finish(if (response.resultCode == Activity.RESULT_CANCELED) "Подключение отменено."
            else "Google не вернул результат авторизации.")
        try {
            val result = client.getAuthorizationResultFromIntent(data)
            if (response.resultCode == Activity.RESULT_OK) loadChannel(result) else finish("Подключение отменено.")
        } catch (error: ApiException) {
            failed(error)
        }
    }

    private fun failed(error: Exception?) {
        finish(when ((error as? ApiException)?.statusCode) {
            CommonStatusCodes.CANCELED -> "Подключение отменено."
            CommonStatusCodes.NETWORK_ERROR -> "Нет связи с Google. Проверьте подключение к сети."
            CommonStatusCodes.DEVELOPER_ERROR -> "Нужна регистрация Android-клиента OAuth в Google Cloud: пакет Mcrate и SHA-1 подписи сборки."
            else -> "Google не подтвердил доступ. Проверьте регистрацию Mcrate в Google Cloud и настройки согласия OAuth."
        })
    }

    private fun loadChannel(result: AuthorizationResult) {
        val token = result.accessToken
        if (token.isNullOrBlank() || ReadYouTube !in result.grantedScopes) return finish("Доступ к YouTube не предоставлен.")
        setGrant(result)
        busy = true
        status = "Получаем название канала…"
        scope.launch {
            val message = withContext(Dispatchers.IO) { channelStatus(token) }
            if (message == null) {
                clearToken(token)
                setGrant(null)
                finish("Срок доступа истёк. Подключите YouTube заново.")
            } else finish(message)
        }
    }

    private fun clearToken(token: String) {
        client.clearToken(ClearTokenRequest.builder().setToken(token).build()).addOnCompleteListener { task ->
            if (!task.isSuccessful && !linked && !busy) status += " Не удалось очистить кеш доступа Google Play."
        }
    }

    fun signOut() {
        if (busy) return
        grant?.accessToken?.let(::clearToken)
        setGrant(null)
        finish("Вы вышли из Mcrate. Разрешение в Google сохранено.")
    }

    fun revoke() {
        if (busy) return
        val result = grant ?: return
        val token = result.accessToken ?: return
        busy = true
        status = "Отзываем доступ…"
        // При одном youtube.readonly Google может не вернуть Account. Для этого случая есть отзыв по токену.
        val account = result.toGoogleSignInAccount()?.account
        if (account != null) {
            val request = RevokeAccessRequest.builder().setAccount(account).setScopes(youtubeScopes).build()
            client.revokeAccess(request).addOnCompleteListener { revoked(it.isSuccessful) }
        } else scope.launch {
            // Закрытие страницы после подтверждения не должно прервать очистку кеша при успешном отзыве.
            withContext(NonCancellable) {
                val success = withContext(Dispatchers.IO) { revokeToken(token) }
                if (success) clearToken(token)
                revoked(success)
            }
        }
    }

    private fun revoked(success: Boolean) {
        if (success) setGrant(null)
        finish(if (success) "Доступ Mcrate отозван." else "Не удалось отозвать доступ. Проверьте сеть и повторите попытку.")
    }
}

/// Не следуем перенаправлениям: ни заголовок авторизации, ни тело отзыва не должны уйти другому узлу.
private inline fun <T> googleRequest(url: String, request: (HttpsURLConnection) -> T): T {
    val connection = URL(url).openConnection() as HttpsURLConnection
    return try {
        connection.instanceFollowRedirects = false
        connection.useCaches = false
        connection.connectTimeout = 10_000
        connection.readTimeout = 15_000
        request(connection)
    } finally {
        connection.disconnect()
    }
}

/// Только 401 означает, что токен следует удалить из кеша Google Play. Ошибка API не отменяет согласие.
private fun channelStatus(token: String): String? = try {
    googleRequest("https://www.googleapis.com/youtube/v3/channels?part=snippet&mine=true&fields=items(snippet(title))") { response ->
        response.setRequestProperty("Authorization", "Bearer $token")
        when (response.responseCode) {
            HttpURLConnection.HTTP_OK -> {
                val json = response.inputStream.bufferedReader().use { JSONObject(it.readText()) }
                val title = json.optJSONArray("items")?.optJSONObject(0)?.optJSONObject("snippet")?.optString("title")
                if (title.isNullOrBlank()) "Доступ предоставлен. Канал не найден." else "Подключён канал: $title"
            }
            HttpURLConnection.HTTP_UNAUTHORIZED -> null
            HttpURLConnection.HTTP_FORBIDDEN -> "Google предоставил доступ, но YouTube отклонил запрос. Проверьте включение YouTube Data API v3 и квоту проекта."
            else -> "Не удалось получить канал YouTube. Повторите попытку."
        }
    }
} catch (_: IOException) {
    "Нет связи с YouTube. Проверьте подключение к сети."
} catch (_: JSONException) {
    "Не удалось прочитать ответ YouTube."
}

private fun revokeToken(token: String): Boolean = try {
    googleRequest("https://oauth2.googleapis.com/revoke") { response ->
        response.requestMethod = "POST"
        response.doOutput = true
        response.setRequestProperty("Content-Type", "application/x-www-form-urlencoded")
        response.outputStream.bufferedWriter().use { it.write("token=" + URLEncoder.encode(token, "UTF-8")) }
        response.responseCode == HttpURLConnection.HTTP_OK
    }
} catch (_: IOException) {
    false
}
