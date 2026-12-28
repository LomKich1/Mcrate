plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

val ndkRevision = "28.2.13676358"
val workspace = rootDir.parentFile
val smokeTest = providers.gradleProperty("smokeTest").isPresent
// Тестовый APK не должен перезаписывать обычную сборку, даже если тест прерван.
if (smokeTest) layout.buildDirectory.set(layout.projectDirectory.dir("build/smoke"))

android {
    namespace = "dev.mcrate.android"
    compileSdk { version = release(37) { minorApiLevel = 1 } }
    buildToolsVersion = "37.0.0"
    ndkVersion = ndkRevision
    externalNativeBuild.cmake {
        path = file("src/main/cpp/CMakeLists.txt")
        version = "3.31.6"
    }

    defaultConfig {
        applicationId = if (smokeTest) "dev.mcrate.android.smoke" else "dev.mcrate.android"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        minSdk = 26
        targetSdk = 37
        versionCode = 1
        versionName = "0.1.0"
        ndk { abiFilters += "arm64-v8a" }
        externalNativeBuild.cmake {
            arguments += listOf("-DANDROID_STL=c++_static", "-DANDROID_SUPPORT_FLEXIBLE_PAGE_SIZES=ON")
            targets += listOf("mcrate_whisper", "mcrate_whisper_fast")
        }
    }

    buildTypes.getByName("release") {
        isMinifyEnabled = true
        isShrinkResources = true
        proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        // Только для локального обновления поверх debug, не для публикации.
        signingConfig = signingConfigs.getByName("debug")
    }

    if (smokeTest) {
        sourceSets.getByName("debug").apply {
            manifest.srcFile("src/smoke/AndroidManifest.xml")
            res.directories.add("src/smoke/res")
        }
    }
    buildFeatures { compose = true }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

androidComponents.beforeVariants { variant ->
    if (smokeTest && variant.buildType != "debug") variant.enable = false
}

val sdk = androidComponents.sdkComponents.sdkDirectory
val rustInputs = fileTree(workspace) {
    include("Cargo.toml", "Cargo.lock")
    for (crate in listOf("core", "net", "providers", "lyrics", "ffi", "palette")) {
        include("mcrate-$crate/Cargo.toml", "mcrate-$crate/src/**/*.rs")
    }
}

androidComponents.onVariants { variant ->
    val release = variant.buildType == "release"
    val suffix = variant.name.replaceFirstChar { it.uppercaseChar() }
    val generated = layout.buildDirectory.dir("generated/rust/${variant.name}").get()
    val jniLibs = generated.dir("jniLibs").asFile
    val kotlinDir = generated.dir("kotlin").asFile
    val rustLibrary = tasks.register<Exec>("rustLibrary$suffix") {
        workingDir(workspace)
        inputs.files(rustInputs)
        inputs.property("ndk", ndkRevision)
        inputs.property("release", release)
        outputs.dir(jniLibs)
        environment("ANDROID_NDK_HOME", sdk.get().dir("ndk/$ndkRevision").asFile.absolutePath)
        commandLine("cargo", "ndk", "-t", "arm64-v8a", "-P", "26", "-o", jniLibs,
            "build", "--locked", "-p", "mcrate-ffi", "--lib")
        if (release) args("--release")
    }

    // Генератор работает на ПК в одном профиле, но читает библиотеку своего варианта до удаления символов AGP.
    val rustBindings = tasks.register<Exec>("rustBindings$suffix") {
        dependsOn(rustLibrary)
        workingDir(workspace)
        val library = jniLibs.resolve("arm64-v8a/libmcrate_ffi.so")
        inputs.file(library)
        inputs.file(workspace.resolve("mcrate-ffi/src/bindgen.rs"))
        outputs.dir(kotlinDir)
        commandLine("cargo", "run", "--locked", "-p", "mcrate-ffi", "--features", "bindgen", "--bin", "mcrate-bindgen",
            "--", "generate", "--library", library, "--language", "kotlin", "--out-dir", kotlinDir, "--no-format")
    }

    variant.sources.jniLibs?.addStaticSourceDirectory(jniLibs.path)
    variant.sources.kotlin?.addStaticSourceDirectory(kotlinDir.path)
    variant.lifecycleTasks.registerPreBuild(rustBindings)
}

dependencies {
    implementation(project(":glass"))
    implementation("com.google.android.gms:play-services-auth:21.5.1")
    implementation(platform("androidx.compose:compose-bom:2026.12.00"))
    implementation("androidx.activity:activity-compose:1.13.1")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended:1.7.8")
    implementation("io.coil-kt.coil3:coil-compose:3.3.0")
    implementation("io.coil-kt.coil3:coil-network-okhttp:3.3.0")
    implementation("androidx.media3:media3-exoplayer:1.11.2")
    implementation("androidx.media3:media3-session:1.11.2")
    implementation("androidx.media3:media3-exoplayer-hls:1.11.2")
    implementation("net.java.dev.jna:jna:5.18.1@aar")
    androidTestImplementation(platform("androidx.compose:compose-bom:2026.12.00"))
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
}
