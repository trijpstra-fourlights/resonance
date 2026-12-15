import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
    // Screenshot tests on the JVM: Robolectric draws the real composables in
    // native graphics mode and Roborazzi writes/compares the PNGs
    // (`./screenshots.sh record|verify`, see AGENTS.md).
    id("io.github.takahirom.roborazzi")
}

android {
    namespace = "com.resonance.music"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.resonance.music"
        // The original app's own floor, from the APK's file name: minAPI23.
        minSdk = 23
        targetSdk = 35
        // The same version the desktop build carries in its Cargo.toml, so
        // "which build am I holding?" is answered the same way on every copy.
        // `build-all.sh` writes both numbers from one place before it builds
        // (one version number, major*10000+minor*100+patch), so no copy can be
        // left behind on an older version.
        versionCode = 13100
        versionName = "1.31.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"

        // The shared engine is a Rust library loaded through UniFFI's JNA
        // bindings. The same source produces the phone's `.so` files (cargo ndk,
        // see ../build.sh, into the `:taste` module's jniLibs) and the host
        // library the JVM unit tests load.
        ndk {
            abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86_64")
        }
    }

    // The phone updates itself, and Android installs an update only over a copy
    // signed with the same key. The release workflow and CI decode the fixed
    // debug keystore (the ANDROID_DEBUG_KEYSTORE_B64 secret) and name it here
    // by path. Until 2026-12-15 they put it at ~/.android/debug.keystore and
    // left the rest to AGP's default, but every dev APK still came out signed
    // with a key made during that very build (its certificate dated minutes
    // before the release), so each update needed an uninstall first. A path
    // that does not exist fails the build instead of signing with a fresh key,
    // and ../scripts/apk-signer-check.sh compares the APK with the keystore
    // afterwards. Unset (a local build), the default debug keystore is used as
    // before. The store keeps the debug defaults: alias androiddebugkey,
    // passwords "android".
    signingConfigs {
        getByName("debug") {
            System.getenv("RESONANCE_DEBUG_KEYSTORE")?.takeIf { it.isNotBlank() }?.let { path ->
                storeFile = file(path)
                storePassword = "android"
                keyAlias = "androiddebugkey"
                keyPassword = "android"
            }
        }
    }

    buildTypes {
        debug {
            signingConfig = signingConfigs.getByName("debug")
        }
        release {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
    }

    packaging {
        resources.excludes += "/META-INF/{AL2.0,LGPL2.1}"
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
        // The JVM tests load the host build of the engine (`cargo build -p
        // resonance_taste_ffi`). Gradle runs from android/, so the workspace's
        // target/debug is one directory up.
        // A git worktree can point CARGO_TARGET_DIR at the main checkout's
        // target/ instead of building the engine again.
        unitTests.all {
            val cargoTarget = System.getenv("CARGO_TARGET_DIR")?.takeIf { it.isNotBlank() }
                ?.let { file(it) }
                ?: rootProject.projectDir.parentFile.resolve("target")
            it.systemProperty("jna.library.path", cargoTarget.resolve("debug").absolutePath)
            // Where the phone screenshot tests write or read their PNGs
            // (screenshots.sh passes it); unset means app/build/outputs/roborazzi/phone.
            (project.findProperty("resonanceShotsDir") as String?)?.let { dir ->
                it.systemProperty("resonance.shots.dir", dir)
            }
        }
        // Robolectric reads the merged manifest and resources: the screenshot
        // tests draw the real activity theme and the real PlaybackService entry.
        unitTests.isIncludeAndroidResources = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2025.02.00")
    implementation(composeBom)
    androidTestImplementation(composeBom)

    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")

    // The same media stack the original app declares: AndroidX Media3.
    implementation("androidx.media3:media3-exoplayer:1.4.1")
    implementation("androidx.media3:media3-session:1.4.1")
    implementation("androidx.media3:media3-common:1.4.1")
    implementation("androidx.media3:media3-datasource-okhttp:1.4.1")

    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    // The hourly update tick (update/UpdateWorker.kt): kept across restarts
    // and reboots, and run only with a network.
    implementation("androidx.work:work-runtime-ktx:2.10.0")

    // The shared engine: the `:taste` library module (UniFFI bindings, the
    // engine's `.so` files and JNA, which it exposes as `api`). The same module
    // is published as the AAR other apps take (taste/README.md).
    implementation(project(":taste"))
    // The JVM tests run on the desktop JVM, where JNA's plain jar carries the
    // host libjnidispatch.
    testImplementation("net.java.dev.jna:jna:5.14.0")

    debugImplementation("androidx.compose.ui:ui-tooling")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
    // A stand-in GitHub for the updater's tests (GitHubReleasesTest): never the
    // real one.
    testImplementation("com.squareup.okhttp3:mockwebserver:4.12.0")

    // The phone's screenshot tests (ui/screenshots): the real screens drawn by
    // Robolectric on the JVM, captured by Roborazzi. No emulator needed.
    testImplementation(composeBom)
    testImplementation("androidx.compose.ui:ui-test-junit4")
    testImplementation("org.robolectric:robolectric:4.18.1")
    testImplementation("io.github.takahirom.roborazzi:roborazzi:1.82.0")
    testImplementation("io.github.takahirom.roborazzi:roborazzi-compose:1.82.0")

    // The car check: an instrumentation test opens the media service the way
    // Android Auto's launcher does and reads its browse tree.
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test:rules:1.6.1")
}
