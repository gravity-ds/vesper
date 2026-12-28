import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

val stagedJniLibsDir = layout.buildDirectory.dir("vesper-jni-libs")

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

// Release signing: `keystore.properties` (git-ignored) is written by CI or by the
// developer. When absent, release builds stay unsigned instead of failing local
// experiments. CI falls back to the public debug-style Vesper CI key so GitHub
// Releases install over existing debug builds; configure ANDROID_KEY_* secrets
// for a private production key.
val keystorePropertiesFile = rootProject.file("keystore.properties")
val hasReleaseKeystore = keystorePropertiesFile.exists()
val keystoreProperties = Properties().apply {
    if (hasReleaseKeystore) {
        keystorePropertiesFile.inputStream().use { load(it) }
    }
}

// Release flavours: Android TV 9+ (API 28) and mobile Android 10+ (API 29).
// Override with VESPER_MIN_SDK=29 for the mobile release build.
val vesperMinSdk = System.getenv("VESPER_MIN_SDK")?.trim()?.toIntOrNull() ?: 28

android {
    compileSdk = 37
    namespace = "ru.vesper.client"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "true"
        applicationId = "ru.vesper.client"
        minSdk = vesperMinSdk
        targetSdk = 37
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    signingConfigs {
        create("release") {
            if (hasReleaseKeystore) {
                keyAlias = keystoreProperties.getProperty("keyAlias")
                keyPassword = keystoreProperties.getProperty("password")
                storeFile = file(keystoreProperties.getProperty("storeFile"))
                storePassword = keystoreProperties.getProperty("password")
            }
        }
    }
    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
        }
        getByName("release") {
            if (hasReleaseKeystore) {
                signingConfig = signingConfigs.getByName("release")
            }
            optimization {
               enable = true
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    buildFeatures {
        buildConfig = true
    }
    sourceSets {
        getByName("main") {
            jniLibs.setSrcDirs(listOf(stagedJniLibsDir.get().asFile))
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

rust {
    rootDirRel = "../../../"
}

// Tauri debug builds link unstripped Rust libraries (200+ MB each) and expose
// them in src/main/jniLibs as symlinks. AGP refuses to strip those and ships
// ~450 MB APKs. Copy the libs into build/ as regular files and strip them
// with the NDK's llvm-strip before AGP merges native libs into the APK.
val stageVesperLibs by tasks.registering {
    val sourceDir = layout.projectDirectory.dir("src/main/jniLibs").asFile
    val targetDir = stagedJniLibsDir.get().asFile
    outputs.upToDateWhen { false }
    doLast {
        targetDir.deleteRecursively()
        targetDir.mkdirs()
        val sdk = System.getenv("ANDROID_HOME") ?: System.getenv("ANDROID_SDK_ROOT")
        val strip = sdk?.let { File(it, "ndk") }?.listFiles()
            ?.filter { it.isDirectory }
            ?.maxByOrNull { it.name }
            ?.let { File(it, "toolchains/llvm/prebuilt") }?.listFiles()
            ?.firstOrNull { it.isDirectory }
            ?.let { p ->
                listOf("llvm-strip", "llvm-strip.exe")
                    .map { File(p, "bin/$it") }
                    .firstOrNull { it.exists() }
            }
        sourceDir.walkTopDown()
            .filter { it.isFile && it.name.endsWith(".so") && it.length() > 0 }
            .forEach { src ->
                val abi = src.parentFile.name
                val abiDir = File(targetDir, abi).apply { mkdirs() }
                val dst = File(abiDir, src.name)
                src.copyTo(dst, overwrite = true)
                if (strip != null) {
                    val proc = ProcessBuilder(strip.absolutePath, "--strip-unneeded", dst.absolutePath)
                        .redirectErrorStream(true)
                        .start()
                    val output = proc.inputStream.bufferedReader().readText()
                    if (proc.waitFor() != 0) {
                        throw GradleException("llvm-strip failed for $abi/${src.name}: $output")
                    }
                }
            }
    }
}
// The Rust build tasks (registered by Tauri's Gradle plugin in afterEvaluate)
// create the jniLibs symlinks during execution, so staging must run after them.
gradle.projectsEvaluated {
    val stageTask = stageVesperLibs.get()
    tasks.matching { it.name.startsWith("rustBuild") }.forEach { rustTask ->
        stageTask.mustRunAfter(rustTask)
    }
}
tasks.matching {
    it.name != stageVesperLibs.name && (it.name.contains("JniLib") || it.name.contains("NativeLib"))
}.configureEach {
    dependsOn(stageVesperLibs)
}

// AGP 9.5's debug APK packaging can reuse an existing APK file without
// truncating it when assets/native libs change, leaving stale bytes behind
// (a 43 MB APK turns into 70-450 MB). Start every packaging task from a clean
// outputs directory so the generated APK size always matches its contents.
tasks.matching { it.name.startsWith("package") && it.name.endsWith("Debug") }.configureEach {
    doFirst {
        val outputs = layout.buildDirectory.dir("outputs/apk").get().asFile
        if (outputs.exists()) {
            outputs.deleteRecursively()
        }
    }
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    // Native Android playback (unified PlayerEngine contract via VesperMediaPlugin).
    implementation("androidx.media3:media3-exoplayer:1.5.1")
    implementation("androidx.media3:media3-exoplayer-hls:1.5.1")
    implementation("androidx.media3:media3-exoplayer-dash:1.5.1")
    implementation("androidx.media3:media3-session:1.5.1")
    implementation("androidx.media3:media3-ui:1.5.1")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = file("tauri.build.gradle.kts"))
