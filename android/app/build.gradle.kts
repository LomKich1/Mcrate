plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

val ndkRevision = "28.2.13676358"
val generated = layout.buildDirectory.dir("generated/rust")
val workspace = rootDir.parentFile

android {
    namespace = "dev.mcrate.android"
    compileSdk = 37
    buildToolsVersion = "37.0.0"
    ndkVersion = ndkRevision

    defaultConfig {
        applicationId = "dev.mcrate.android"
        minSdk = 26
        targetSdk = 37
        versionCode = 1
        versionName = "0.1.0"
        ndk { abiFilters += "arm64-v8a" }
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
        include("Cargo.toml", "Cargo.lock", "mcrate-core/Cargo.toml", "mcrate-ffi/Cargo.toml",
            "mcrate-core/src/**/*.rs", "mcrate-ffi/src/**/*.rs")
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
    implementation(platform("androidx.compose:compose-bom:2026.06.01"))
    implementation("androidx.activity:activity-compose:1.13.1")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-core:1.7.8")
    implementation("androidx.media3:media3-exoplayer:1.11.2")
    implementation("androidx.media3:media3-session:1.11.2")
    implementation("net.java.dev.jna:jna:5.18.1@aar")
}
