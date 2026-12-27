param([switch]$Install, [switch]$SmokeTest)
$ErrorActionPreference = 'Stop'
if ($Install -and $SmokeTest) { throw 'Choose either -Install or -SmokeTest.' }
if (!$env:ANDROID_HOME) { $env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk" }
if (!(Test-Path "$env:ANDROID_HOME\ndk\28.2.13676358")) { throw 'Install Android NDK 28.2.13676358 first.' }
$adb = if (Test-Path 'C:\platform-tools\adb.exe') { 'C:\platform-tools\adb.exe' } else { "$env:ANDROID_HOME\platform-tools\adb.exe" }

function Invoke-Checked($program, [string[]]$arguments) {
    & $program @arguments
    if ($LASTEXITCODE -ne 0) { throw "$program failed ($LASTEXITCODE)" }
}

Push-Location "$PSScriptRoot\..\android"
try {
    $tasks = @(':app:assembleDebug')
    if ($SmokeTest) { $tasks += @('-PsmokeTest', ':app:assembleDebugAndroidTest') }
    Invoke-Checked '.\gradlew.bat' $tasks
    $outputs = if ($SmokeTest) { 'app\build\smoke\outputs' } else { 'app\build\outputs' }
    $apk = "$outputs\apk\debug\app-debug.apk"
    if ($Install -or $SmokeTest) { Invoke-Checked $adb @('-d', 'install', '-r', $apk) }
    if ($Install) { Invoke-Checked $adb @('-d', 'shell', 'am', 'start', '-W', '-n', 'dev.mcrate.android/.MainActivity') }
    if ($SmokeTest) {
        $testApk = "$outputs\apk\androidTest\debug\app-debug-androidTest.apk"
        Invoke-Checked $adb @('-d', 'install', '-r', $testApk)
        $runner = 'dev.mcrate.android.smoke.test/androidx.test.runner.AndroidJUnitRunner'
        $result = Invoke-Checked $adb @('-d', 'shell', 'am', 'instrument', '-w', $runner)
        $result
        if (($result -join "`n") -notmatch 'OK \([1-9][0-9]* tests?\)') { throw 'Android smoke test failed.' }
        Invoke-Checked $adb @('-d', 'uninstall', 'dev.mcrate.android.smoke.test')
        Invoke-Checked $adb @('-d', 'uninstall', 'dev.mcrate.android.smoke')
    }
} finally {
    Pop-Location
}
