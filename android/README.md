# Mcrate для Android

Нативный клиент Compose для ARM64, Android 8.0+ (API 26). `mcrate-core` хранит очередь в приватном `filesDir/queue.txt`. `mcrate-ffi` экспортирует её через UniFFI. Android получает доступ только к выбранным через системный диалог документам. Media3 воспроизводит их в `PlaybackService`, в том числе после сворачивания экрана. Индекс текущего трека возвращается в Rust. Позиция внутри трека пока не сохраняется.

## Интерфейс

Свайп по странице или протягивание по нижней панели меняет раздел. Поиск по SoundCloud и YouTube Music работает через Rust. Media3 открывает доступные прямые источники и HLS. Если прямого потока YouTube Music нет, используйте кнопку открытия официального сервиса. Лайки и история локальные, не синхронизируются с аккаунтами.

Настройки открываются шестерёнкой. Доступны выбор дизайна, тёмная, светлая и монохромная палитры, размер текста, фото фона, анимации, морфинг обложки, волна на главной и автоматический переход по очереди. Размытие фото требует API 31. Модуль `:glass` переносит оптику `vendor/egui_glass` на Kotlin и AGSL: живой фон, пирамиду Jimenez, линзу, блики, тени и адаптивный контраст. Круги и капсулы используют точное расстояние вместо ломаной. Для шейдеров требуются API 33 и аппаратное ускорение, иначе используется плотная подложка. Лицензия MIT включена в assets модуля.

Ориентиры для компоновки и типографики — [Lune 1.5.6](https://github.com/MrDemonc/Lune/tree/1.5.6) и ScheduleApp. Quicksand 3.006 Regular и Bold из `app/src/main/res/font` Lune распространяются по SIL OFL 1.1 (`app/src/main/assets/quicksand-OFL.txt`). Для отсутствующих глифов, включая кириллицу, используется системная подстановка Android.

## Windows

Для сборки нужны JDK 17, Rust stable MSVC, Android SDK Command-line Tools и следующие компоненты:

```powershell
rustup target add aarch64-linux-android
cargo install cargo-ndk --version 4.1.2 --locked
$env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk"
$cli = "$env:ANDROID_HOME\cmdline-tools\latest\bin\android.exe"
foreach ($pkg in 'platforms;android-37.1', 'build-tools;37.0.0', 'ndk;28.2.13676358', 'platform-tools') {
    & $cli --no-metrics sdk install $pkg
}
```

Из корня репозитория:

```powershell
.\tools\build_android.ps1                    # собрать debug APK
.\tools\build_android.ps1 -Install           # установить и открыть debug на одном USB-устройстве
.\tools\build_android.ps1 -Release           # собрать локальный release APK
.\tools\build_android.ps1 -Release -Install  # обновить приложение поверх debug и открыть
.\tools\build_android.ps1 -SmokeTest         # только debug, отдельный тестовый пакет
```

Альтернатива: `cd android` и `./gradlew :app:assembleDebug` или `./gradlew :app:assembleRelease` с настроенным `ANDROID_HOME`. Глобальный Gradle, Android Studio и эмулятор не требуются. APK: `android/app/build/outputs/apk/debug/app-debug.apk` и `android/app/build/outputs/apk/release/app-release.apk`.

**Release только для локальной установки, не для публикации.** Для обновления без удаления данных нужен тот же локальный debug-ключ, которым подписан установленный `dev.mcrate.android`. Gradle берёт его из стандартной конфигурации `debug`. Release использует R8, удаление неиспользуемых ресурсов и `cargo ndk … build --release`. Для каждого варианта Gradle генерирует Kotlin-код UniFFI из соответствующей `.so` в отдельном каталоге. `-SmokeTest` использует `app/build/smoke/` и несовместим с `-Release` и `-Install`.

`cd android; ./gradlew :glass:testDebugUnitTest` проверяет геометрию углов и размеры пирамиды. На устройстве `-SmokeTest` проверяет настройки, жесты, смену дизайна, а на API 33+ — пиксели живого фона, фильтрацию, геометрию круга и блик под пальцем. Сетевой тест по умолчанию пропускается. Скрипт генерирует два беззвучных WAV в кэше `dev.mcrate.android.smoke`. Проверяет загрузку Rust-библиотеки, открытие `content://`, фактический запуск Media3, автоматический переход после сворачивания Activity и чтение сохранённой позиции новой очередью. При успехе скрипт удаляет оба тестовых пакета. Это не проверка качества звука или выбора реальных документов.
