plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

val ndkRevision = "28.2.13676358"
val workspace = rootDir.parentFile
val smokeTest = providers.gradleProperty("smokeTest").isPresent
// Тестовый APK не должен перезаписывать обычную сборку, даже если тест прерван.
if (smokeTest) layout.buildDirectory.set(layout.projectDirectory.dir("build/smoke"))
val generated = layout.buildDirectory.dir("generated/rust")

android {
    namespace = "dev.mcrate.android"
    compileSdk { version = release(37) { minorApiLevel = 1 } }
    buildToolsVersion = "37.0.0"
    ndkVersion = ndkRevision

    defaultConfig {
        applicationId = if (smokeTest) "dev.mcrate.android.smoke" else "dev.mcrate.android"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        minSdk = 26
        targetSdk = 37
        versionCode = 1
        versionName = "0.1.0"
        ndk { abiFilters += "arm64-v8a" }
    }

    if (smokeTest) {
        sourceSets.getByName("debug").apply {
            manifest.srcFile("src/smoke/AndroidManifest.xml")
            res.directories.add("src/smoke/res")
        }
    }
    buildFeatures { compose = true }
    sourceSets.getByName("main").jniLibs.directories.add(generated.get().dir("jniLibs").asFile.path)
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

androidComponents.onVariants { variant ->
    variant.sources.kotlin?.addStaticSourceDirectory(generated.get().dir("kotlin").asFile.path)
}

val sdk = androidComponents.sdkComponents.sdkDirectory
val rustLibrary = tasks.register<Exec>("rustLibrary") {
    workingDir(workspace)
    inputs.files(fileTree(workspace) {
        include("Cargo.toml", "Cargo.lock")
        for (crate in listOf("core", "net", "providers", "ffi")) {
            include("mcrate-$crate/Cargo.toml", "mcrate-$crate/src/**/*.rs")
        }
    })
    inputs.property("ndk", ndkRevision)
    val output = generated.get().dir("jniLibs").asFile
    outputs.dir(output)
    environment("ANDROID_NDK_HOME", sdk.get().dir("ndk/$ndkRevision").asFile.absolutePath)
    commandLine("cargo", "ndk", "-t", "arm64-v8a", "-P", "26", "-o", output,
        "build", "--locked", "-p", "mcrate-ffi", "--lib")
}

val rustBindings = tasks.register<Exec>("rustBindings") {
    dependsOn(rustLibrary)
    workingDir(workspace)
    val library = generated.get().file("jniLibs/arm64-v8a/libmcrate_ffi.so").asFile
    val output = generated.get().dir("kotlin").asFile
    inputs.file(library)
    inputs.file(workspace.resolve("mcrate-ffi/src/bindgen.rs"))
    outputs.dir(output)
    commandLine("cargo", "run", "--locked", "-p", "mcrate-ffi", "--features", "bindgen", "--bin", "mcrate-bindgen",
        "--", "generate", "--library", library, "--language", "kotlin", "--out-dir", output, "--no-format")
}

tasks.named("preBuild") { dependsOn(rustBindings) }

dependencies {
    implementation(project(":glass"))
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
