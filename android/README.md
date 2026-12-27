# Mcrate для Android

Нативный клиент Compose для ARM64, Android 8.0+ (API 26). `mcrate-core` хранит очередь в приватном `filesDir/queue.txt`. `mcrate-ffi` экспортирует её через UniFFI. Android получает доступ только к выбранным через системный диалог документам. Media3 воспроизводит их в `PlaybackService`, в том числе после сворачивания экрана. Индекс текущего трека возвращается в Rust. Позиция внутри трека пока не сохраняется.

## Windows

Для сборки нужны JDK 17, Rust stable MSVC, Android SDK Command-line Tools и следующие компоненты:

```powershell
rustup target add aarch64-linux-android
cargo install cargo-ndk --version 4.1.2 --locked
$env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk"
$cli = "$env:ANDROID_HOME\cmdline-tools\latest\bin\android.exe"
foreach ($pkg in 'platforms;android-37.0', 'build-tools;37.0.0', 'ndk;28.2.13676358', 'platform-tools') {
    & $cli --no-metrics sdk install $pkg
}
```

Из корня репозитория:

```powershell
.\tools\build_android.ps1              # собрать debug APK
.\tools\build_android.ps1 -Install     # установить и открыть на одном USB-устройстве
.\tools\build_android.ps1 -SmokeTest   # отдельный пакет, без изменения пользовательской очереди
```

Альтернатива: `cd android` и `./gradlew :app:assembleDebug` с настроенным `ANDROID_HOME`. Gradle собирает `.so` через `cargo ndk` и генерирует Kotlin-код в `app/build/`. Глобальный Gradle, Android Studio и эмулятор не требуются. APK: `android/app/build/outputs/apk/debug/app-debug.apk`.

`-SmokeTest` генерирует два беззвучных WAV в кэше `dev.mcrate.android.smoke`. Проверяет загрузку Rust-библиотеки, открытие `content://`, фактический запуск Media3, автоматический переход после сворачивания Activity и чтение сохранённой позиции новой очередью. При успехе скрипт удаляет оба тестовых пакета. Это не проверка качества звука или выбора реальных документов.
