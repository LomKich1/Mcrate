package dev.mcrate.android

import android.content.Intent
import android.net.Uri
import android.os.Build
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

private enum class Section(val title: String) {
    Root("Настройки"), Accounts("Аккаунты"), Proxy("Прокси"), Design("Оформление"), Background("Фон приложения"),
    Lyrics("Текст и нейросети"), Effects("Эффекты"), Glass("Параметры стекла"), About("О приложении"),
}
internal typealias Change = (Appearance) -> Unit

/// Библиотека и каждый родительский раздел остаются в композиции со своей прокруткой.
@Composable
internal fun SettingsHost(underlay: @Composable (open: () -> Unit) -> Unit, change: Change) {
    SettingsPush<Section>(underlay = { open -> underlay { open(Section.Root) } }) { section, close ->
        SettingsScreen(section, close, change)
    }
}

@Composable
private fun SettingsScreen(section: Section, close: () -> Unit, change: Change) {
    SettingsPush<Section>(underlay = { open ->
        SettingsPage(section, close) {
            val a = LocalAppearance.current
            when (section) {
                Section.Root -> MainOptions(a, change, open)
                Section.Design -> DesignOptions(a, change) { open(Section.Glass) }
                Section.Background -> BackgroundOptions(a, change)
                Section.Effects -> EffectOptions(a, change)
                Section.Glass -> GlassOptions(a, change)
                Section.About -> AboutOptions()
                Section.Accounts -> AccountOptions()
                Section.Proxy -> ProxyOptions()
                Section.Lyrics -> LyricsOptions(a, change)
            }
        }
    }) { child, back -> SettingsScreen(child, back, change) }
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun SettingsPage(section: Section, close: () -> Unit, content: @Composable () -> Unit) {
    val behavior = TopAppBarDefaults.exitUntilCollapsedScrollBehavior()
    Scaffold(modifier = Modifier.nestedScroll(behavior.nestedScrollConnection), topBar = {
        if (section == Section.Proxy) {
            TopAppBar(title = { Text("Настройки прокси", Modifier.padding(start = 8.dp)) }, navigationIcon = {
                FilledTonalIconButton(onClick = close, modifier = Modifier.padding(start = 8.dp).size(48.dp)) {
                    Icon(Icons.AutoMirrored.Rounded.ArrowBack, "Назад")
                }
            })
        } else LargeFlexibleTopAppBar(title = { Text(section.title, fontWeight = FontWeight.Bold,
            style = androidx.compose.ui.text.lerp(MaterialTheme.typography.headlineLarge, MaterialTheme.typography.titleLarge,
                behavior.state.collapsedFraction)) },
            colors = TopAppBarDefaults.topAppBarColors(titleContentColor = MaterialTheme.colorScheme.primary),
            navigationIcon = {
                PlainAction("Назад", close) { Icon(Icons.AutoMirrored.Rounded.ArrowBack, null) }
            }, scrollBehavior = behavior)
    }) { padding ->
        Box(Modifier.fillMaxSize().padding(padding), contentAlignment = Alignment.TopCenter) {
            val body: @Composable () -> Unit = {
                Column(Modifier.widthIn(max = Metrics.pageWidth).fillMaxSize().verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(20.dp)) {
                    content()
                }
            }
            body()
        }
    }
}

@Composable
private fun MainOptions(a: Appearance, change: Change, open: (Section) -> Unit) {
    val design = if (a.glass) "Liquid Glass" else "Material 3 Expressive"
    SettingsGroup("Внешний вид",
        Setting(Icons.Rounded.Palette, "Оформление", "$design · ${a.palette.title}") { open(Section.Design) },
        Setting(Icons.Rounded.Wallpaper, "Фон приложения", if (a.photo == null) "Выбрать фото" else "Настроить фото") { open(Section.Background) },
        Setting(Icons.Rounded.AutoAwesome, "Эффекты", "Анимации, обложки и главный экран") { open(Section.Effects) })
    val search = (LocalContext.current.applicationContext as McrateApplication).searchCoordinator
    val selected by search.sources.collectAsState()
    SettingsGroup("Сервисы поиска", *search.services.map { source ->
        val enabled = source in selected
        val last = enabled && selected.size == 1
        Setting(Icons.Rounded.Search, sourceName(source),
            if (last) "Нужен хотя бы один сервис" else "Искать треки и исполнителей", enabled,
            action = if (last) null else ({ search.toggle(source) }))
    }.toTypedArray())
    SettingsGroup("Воспроизведение",
        Setting(Icons.Rounded.Lyrics, "Текст и нейросети", a.lyricsSource.title) { open(Section.Lyrics) },
        Setting(Icons.Rounded.PlayCircle, "Автовоспроизведение", "Переходить к следующему треку в очереди", a.autoplay) {
            change(a.copy(autoplay = !a.autoplay))
        },
        Setting(Icons.Rounded.GraphicEq, "Нормализация громкости", "Целевой уровень −14 LUFS", a.normalize) {
            change(a.copy(normalize = !a.normalize))
        })
    Choices("Кроссфейд", fadeOptions.map { if (it == 0) "Выкл" else "$it с" }, fadeOptions.indexOf(a.crossfade)) {
        change(a.copy(crossfade = fadeOptions[it]))
    }
    CacheOptions()
    val network by (LocalContext.current.applicationContext as McrateApplication).routes.state.collectAsState()
    SettingsGroup("Mcrate",
        Setting(Icons.Rounded.VpnLock, "Прокси", network.mode.title) { open(Section.Proxy) },
        Setting(Icons.Rounded.AccountCircle, "Аккаунты", "YouTube и SoundCloud") { open(Section.Accounts) },
        Setting(Icons.Rounded.Info, "О приложении", "Версия и система") { open(Section.About) })
}

@Composable
private fun DesignOptions(a: Appearance, change: Change, optics: () -> Unit) {
    Choices("Дизайн", listOf("Material 3 Expressive", "Liquid Glass"), if (a.glass) 1 else 0) { change(a.copy(glass = it == 1)) }
    if (a.glass) {
        if (liveGlass()) SettingsGroup("Liquid Glass", Setting(Icons.Rounded.Tune, "Параметры стекла",
            "Оптика, прозрачность и качество", action = optics))
        else Text("Для преломления нужен Android 13 или новее с аппаратным ускорением. Сейчас используется плотная подложка.")
    }
    ThemeMenu(a, change)
    Choices("Размер текста", TextScale.entries.map { it.title }, a.text.ordinal) { change(a.copy(text = TextScale.entries[it])) }
}

@Composable
private fun EffectOptions(a: Appearance, change: Change) {
    SettingsGroup("Интерфейс", Setting(Icons.Rounded.AutoAwesome, "Анимации", "Плавные переходы и отклик на нажатие", a.animations) {
        change(a.copy(animations = !a.animations))
    })
    if (a.animations) SettingsGroup("Плеер", Setting(Icons.Rounded.Album, "Анимация обложки", "Листать обложки при смене трека", a.coverMorph) {
        change(a.copy(coverMorph = !a.coverMorph))
    })
    Choices("Главный экран", listOf("Волна", "Без эффектов"), if (a.wave) 0 else 1) { change(a.copy(wave = it == 0)) }
}

@Composable
private fun BackgroundOptions(a: Appearance, change: Change) {
    val context = LocalContext.current
    val resolver = context.contentResolver
    fun setPhoto(photo: Uri?) {
        val old = a.photo
        change(a.copy(photo = photo?.toString(), brightness = 0f, photoBlur = 0f))
        if (old != null && old != photo?.toString()) runCatching {
            resolver.releasePersistableUriPermission(Uri.parse(old), Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
    }
    val picker = rememberLauncherForActivityResult(OpenDocument()) { uri ->
        if (uri != null) try {
            resolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            setPhoto(uri)
        } catch (_: SecurityException) {
            Toast.makeText(context, "Не удалось сохранить доступ к фото", Toast.LENGTH_SHORT).show()
        }
    }
    SettingsGroup("Фотография", Setting(Icons.Rounded.Photo, "Выбрать фото", "Из файлов на устройстве") {
        picker.launch(arrayOf("image/*"))
    })
    if (a.photo != null) {
        Box(Modifier.fillMaxWidth().height(156.dp)) { PhotoBackground(a) }
        Adjustment("Яркость", a.brightness, -.5f.. .5f) { change(a.copy(brightness = it)) }
        if (Build.VERSION.SDK_INT >= 31) Adjustment("Размытие", a.photoBlur, 0f..20f) { change(a.copy(photoBlur = it)) }
        OutlinedButton(onClick = { setPhoto(null) }) { Text("Убрать фон") }
    }
}

@Composable
private fun AboutOptions() {
    val context = LocalContext.current
    val version = remember { context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty() }
    val renderer = if (liveGlass()) "AGSL · RuntimeShader" else if (LocalView.current.isHardwareAccelerated) "Android HWUI" else "Android Canvas"
    SettingsGroup("Mcrate", Setting(Icons.Rounded.Info, "Версия", version),
        Setting(Icons.Rounded.Memory, "Графический API", renderer),
        Setting(Icons.Rounded.PhoneAndroid, "Система", "Android ${Build.VERSION.RELEASE} · API ${Build.VERSION.SDK_INT}"))
}
