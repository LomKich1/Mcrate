package dev.mcrate.android

import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.mcrate_ffi.AccountException
import uniffi.mcrate_ffi.CloudProfile
import uniffi.mcrate_ffi.OnlineCatalog

/// Состояние для Compose не содержит секрета. При отсутствии сети сохранённый вход можно проверить повторно.
internal data class CloudSessionState(
    val profile: CloudProfile? = null,
    val busy: Boolean = false,
    val saved: Boolean = false,
    val message: String? = null,
)

internal fun AccountException.description() = when (this) {
    is AccountException.Invalid -> "Введите только значение OAuth-токена SoundCloud, без cookies и других заголовков."
    is AccountException.Rejected -> "SoundCloud не принял токен. Возможно, срок его действия истёк."
    is AccountException.Challenge -> "SoundCloud требует подтверждения. Откройте официальный сайт и повторите попытку позже."
    is AccountException.Network -> "Не удалось связаться с SoundCloud. Проверьте подключение и повторите попытку."
    else -> "SoundCloud не вернул данные. Попробуйте позже."
}

/// Один владелец токена на процесс. Сетевые вызовы не блокируют очередь плеера и главный поток.
internal class SoundCloudSession(
    private val scope: CoroutineScope, private val store: TokenStore,
    keepLikes: (List<uniffi.mcrate_ffi.SongInfo>) -> Unit = {}, private val catalog: () -> OnlineCatalog,
) {
    private val io = Dispatchers.IO.limitedParallelism(1)
    private val current = MutableStateFlow(CloudSessionState())
    val state = current.asStateFlow()
    private val refresh = CloudRefresh(scope, io, store, { catalog().soundcloudLikes() }, { catalog().soundcloudLists() }, keepLikes)
    val collection = refresh.state

    fun updateCollection() {
        scope.launch(io) {
            val session = current.value
            if (session.saved && !session.busy && session.profile == null) restore()
            else session.profile?.let { refresh.connect(it.id, session.saved) }
        }
    }

    fun restore() = authenticate(null)
    fun login(token: String) = authenticate(token.trim())

    private fun authenticate(input: String?) {
        if (current.value.busy || current.value.profile != null) return
        current.value = current.value.copy(busy = true, message = null)
        scope.launch(io) {
            val token = try { input ?: store.load() } catch (_: Exception) {
                current.value = CloudSessionState(saved = true, message = "Не удалось прочитать токен. Удалите его и войдите заново.")
                return@launch
            }
            if (token == null) {
                current.value = CloudSessionState()
                return@launch
            }
            if (input == null) refresh.cached() else refresh.clear()
            val profile = try {
                catalog().soundcloudLogin(token)
            } catch (e: AccountException) {
                val expired = input == null && (e is AccountException.Invalid || e is AccountException.Rejected)
                if (expired) refresh.clear()
                val removed = expired && runCatching { store.clear() }.isSuccess
                current.value = CloudSessionState(saved = input == null && !removed, message = e.description())
                return@launch
            } catch (_: Exception) {
                current.value = CloudSessionState(saved = input == null, message = "Каталог недоступен. Повторите попытку.")
                return@launch
            }
            val saved = input == null || runCatching { store.save(token) }.isSuccess
            refresh.connect(profile.id, saved)
            current.value = CloudSessionState(profile = profile, saved = saved,
                message = if (saved) null else "Не удалось сохранить токен в защищённом хранилище. Вход только до закрытия приложения.")
        }
    }

    fun logout() {
        if (current.value.busy) return
        val linked = current.value.profile != null
        current.value = CloudSessionState(busy = true)
        scope.launch(io) {
            refresh.clear()
            if (linked) catalog().soundcloudLogout()
            current.value = if (runCatching { store.clear() }.isSuccess) CloudSessionState()
                else CloudSessionState(saved = true, message = "Не удалось полностью удалить сохранённый вход. Повторите удаление.")
        }
    }
}
