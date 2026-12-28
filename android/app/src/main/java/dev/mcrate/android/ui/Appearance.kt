package dev.mcrate.android

import android.content.Context
import android.content.SharedPreferences
import androidx.compose.runtime.*
import dev.mcrate.glass.LiveBackdropQuality

internal enum class Palette(val title: String, val sample: Int) {
    Dark("Тёмная", 0xAAC7FF), Light("Светлая", 0x415F91), Mono("Монохром", 0xFFFFFF),
    Embermire("Эмбермайр", 0xE9312F), VelvetRose("Бархатная роза", 0xEEB0CB), MistyWave("Туманная волна", 0x96E5E3),
    Glacier("Ледник", 0x94D3EE), GreenDusk("Зелёные сумерки", 0xE2E27C), UrbanGray("Городской серый", 0xC9C6C9),
    SilentDawn("Безмолвный рассвет", 0x88D89C), Sky("Голубая", 0x58C4DC), Custom("Свой цвет", 0x4F7CFF),
}
internal enum class TextScale(val title: String, val factor: Float) {
    Small("Маленький", .9f), Medium("Средний", 1f), Large("Крупный", 1.1f),
}

/// Совпадают с диапазонами GraphicsSettings. Настройки графики не принадлежат аудиодвижку.
internal enum class Optic(val title: String, val initial: Float, val range: ClosedFloatingPointRange<Float> = 0f..1f) {
    Blur("Размытие", 22f, 2f..48f), Bend("Преломление", 5f, 0f..14f),
    Chroma("Хроматическая аберрация", .04f), Edge("Блик на кромке", 1f, 0f..2f),
    Pointer("Блик при касании", .55f), Contrast("Адаптивный контраст", .88f),
    Shadow("Интенсивность тени", 1f, 0f..2f), Saturation("Насыщенность", 1.35f, 0f..2f),
    Opacity("Плотность стекла", .28f),
}

internal data class Appearance(
    val glass: Boolean = false,
    val palette: Palette = Palette.Dark,
    val accent: Int = Palette.Custom.sample,
    val customDark: Boolean = true,
    val text: TextScale = TextScale.Medium,
    val animations: Boolean = true,
    val coverMorph: Boolean = true,
    val wave: Boolean = true,
    val quiet: Boolean = false,
    val quality: LiveBackdropQuality = LiveBackdropQuality.Balanced,
    val optics: Map<Optic, Float> = emptyMap(),
    val photo: String? = null,
    val brightness: Float = 0f,
    val photoBlur: Float = 0f,
    val autoplay: Boolean = true,
    val crossfade: Int = 3,
    val normalize: Boolean = true,
    val lyricsSource: LyricsSource = LyricsSource.Services,
    val wordLyrics: Boolean = true,
    val autoLyrics: Boolean = false,
    val speechModel: SpeechModel = SpeechModel.Base,
) {
    val light get() = palette == Palette.Light || (palette == Palette.Custom && !customDark)
    operator fun get(key: Optic) = optics[key] ?: key.initial
    fun resetMaterial() = copy(quiet = false, optics = emptyMap())
}

internal val LocalAppearance = compositionLocalOf { Appearance() }
internal val LocalReduceMotion = compositionLocalOf { false }
internal val LocalGlass = compositionLocalOf { false }
internal const val CROSSFADE = "crossfadeSeconds"
internal const val NORMALIZE = "normalizeVolume"
internal val fadeOptions = listOf(0, 1, 3, 5, 10)
internal const val AUTO_PLAY = "autoPlayQueue"
internal fun Context.preferences(): SharedPreferences = getSharedPreferences("appearance", Context.MODE_PRIVATE)

private inline fun <reified T : Enum<T>> SharedPreferences.choice(key: String, default: T): T {
    val name = getString(key, null)
    return enumValues<T>().firstOrNull { it.name == name } ?: default
}

internal fun SharedPreferences.appearance() = Appearance(
    lyricsSource = choice("lyricsSource", LyricsSource.Services), speechModel = choice("speechModel", SpeechModel.Base),
    wordLyrics = getBoolean("wordLyrics", true), autoLyrics = getBoolean("autoLyrics", false),
    accent = getInt("accent", Palette.Custom.sample) and 0xFFFFFF, customDark = getBoolean("customDark", true),
    glass = getBoolean("glass", false), palette = choice("palette", Palette.Dark), text = choice("text", TextScale.Medium),
    animations = getBoolean("animations", true), coverMorph = getBoolean("coverMorph", true), wave = getBoolean("wave", true),
    quiet = getBoolean("quiet", false), quality = choice("quality", LiveBackdropQuality.Balanced),
    optics = Optic.entries.associateWith { getFloat(it.name, it.initial).coerceIn(it.range) },
    photo = getString("photo", null), brightness = getFloat("brightness", 0f).coerceIn(-.5f, .5f),
    photoBlur = getFloat("photoBlur", 0f).coerceIn(0f, 20f), autoplay = getBoolean(AUTO_PLAY, true),
    crossfade = getInt(CROSSFADE, 3).takeIf { it in fadeOptions } ?: 3, normalize = getBoolean(NORMALIZE, true),
)

internal fun SharedPreferences.save(value: Appearance) = with(value) {
    val editor = edit().putInt("accent", accent).putBoolean("customDark", customDark)
        .putBoolean("glass", glass).putString("palette", palette.name).putString("text", text.name)
        .putBoolean("animations", animations).putBoolean("coverMorph", coverMorph).putBoolean("wave", wave)
        .putBoolean("quiet", quiet).putString("quality", quality.name).putString("photo", photo)
        .putFloat("brightness", brightness).putFloat("photoBlur", photoBlur).putBoolean(AUTO_PLAY, autoplay)
        .putInt(CROSSFADE, crossfade).putBoolean(NORMALIZE, normalize)
        .putString("lyricsSource", lyricsSource.name).putString("speechModel", speechModel.name)
        .putBoolean("wordLyrics", wordLyrics).putBoolean("autoLyrics", autoLyrics)
    for (key in Optic.entries) editor.putFloat(key.name, value[key])
    editor.apply()
}
