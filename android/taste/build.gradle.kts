// The shared Resonance taste engine as an Android library (AAR).
//
// One module, two consumers: the phone app (`:app`) compiles it as a project
// dependency, and any other Android app takes the same thing as
// `com.resonance:resonance-taste-android:<version>` from Maven. So the AAR that
// another app installs is the engine the phone ships, not a second copy.
//
// What is inside:
//   - the generated UniFFI bindings (`com.resonance.music.taste.ffi`, regenerated
//     by ../../taste-ffi/bindgen.sh, never edited by hand);
//   - the Qobuz-keyed helper (`com.resonance.music.taste.qobuz`), which maps a
//     host app's Qobuz ids onto the engine's positional ids and back;
//   - `libresonance_taste_ffi.so` for arm64-v8a, armeabi-v7a and x86_64, built
//     by ../build.sh (cargo ndk) into src/main/jniLibs, which is git-ignored;
//   - consumer R8 rules (consumer-rules.pro) so a minified host keeps JNA and the
//     bindings.
//
// How to use it from another app: README.md next to this file.

// Kotlin here is AGP's built-in Kotlin (9.0+): there is no
// `org.jetbrains.kotlin.android` plugin to apply, and the language level comes
// from the same AGP/KGP pair the app uses.

import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.library")
    `maven-publish`
}

// The version is the program's own: the root Cargo.toml's [package] version.
// `build-all.sh` writes that number into the phone's files; this module reads it
// straight from the source, so there is no further copy to keep level.
val cargoToml = rootProject.projectDir.parentFile.resolve("Cargo.toml")
val resonanceVersion: String = run {
    var inPackage = false
    var found: String? = null
    for (raw in cargoToml.readLines()) {
        val line = raw.trim()
        if (line.startsWith("[")) {
            inPackage = line == "[package]"
            continue
        }
        if (inPackage) {
            val m = Regex("""^version\s*=\s*"([^"]+)"""").find(line)
            if (m != null) {
                found = m.groupValues[1]
                break
            }
        }
    }
    found ?: error("no [package] version in $cargoToml")
}

val engineAbis = listOf("arm64-v8a", "armeabi-v7a", "x86_64")

android {
    namespace = "com.resonance.music.taste.ffi"
    compileSdk = 35

    defaultConfig {
        // The phone's own floor (the original APK's minAPI23).
        minSdk = 23
        consumerProguardFiles("consumer-rules.pro")
        ndk {
            abiFilters += engineAbis
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
        // The JVM tests load the host build of the engine (`cargo build -p
        // resonance_taste_ffi`, run by ../build.sh). Gradle runs from android/,
        // so the workspace's target/debug is one directory up.
        // Cargo builds into CARGO_TARGET_DIR when that is set (a git worktree
        // with its own target folder, or one pointed at the main checkout's), so
        // the library is read from there, the same way as in :app.
        unitTests.all {
            val cargoTarget = System.getenv("CARGO_TARGET_DIR")?.takeIf { it.isNotBlank() }
                ?.let { file(it) }
                ?: rootProject.projectDir.parentFile.resolve("target")
            it.systemProperty("jna.library.path", cargoTarget.resolve("debug").absolutePath)
        }
    }

    publishing {
        singleVariant("release") {
            withSourcesJar()
        }
    }
}

kotlin {
    // Built-in Kotlin's replacement for `android.kotlinOptions`; it also defaults
    // to compileOptions.targetCompatibility, but state it so the AAR's bytecode
    // level is explicit.
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

dependencies {
    // UniFFI's Kotlin bindings call into the Rust engine through JNA. `api`, so a
    // host app gets JNA (the Android AAR with its own libjnidispatch.so) with the
    // engine and never declares it itself.
    api("net.java.dev.jna:jna:5.14.0@aar")

    // The JVM tests run on the desktop JVM, where JNA's plain jar carries the
    // host libjnidispatch.
    testImplementation("net.java.dev.jna:jna:5.14.0")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
}

// An AAR without the engine's native code would install and then fail on the
// first call with UnsatisfiedLinkError. The `.so` files are build output (cargo
// ndk), not checked in, so refuse to package the module until they are there.
val checkEngineJniLibs by tasks.registering {
    val jniDir = layout.projectDirectory.dir("src/main/jniLibs")
    val required = engineAbis.map { jniDir.file("$it/libresonance_taste_ffi.so").asFile }
    inputs.files(required).optional()
    doLast {
        val missing = required.filterNot { it.isFile }
        if (missing.isNotEmpty()) {
            throw GradleException(
                "The engine's native libraries are missing:\n" +
                    missing.joinToString("\n") { "  $it" } +
                    "\nRun ./build.sh from android/ (it builds them with cargo ndk) " +
                    "instead of calling Gradle directly."
            )
        }
    }
}
tasks.configureEach {
    if (name.startsWith("merge") && name.endsWith("JniLibFolders")) {
        dependsOn(checkEngineJniLibs)
    }
}

// gpr.user / gpr.key from ~/.gradle/gradle.properties (or -P), else the
// GITHUB_ACTOR / GITHUB_TOKEN environment a CI job provides.
fun publishCredential(property: String, env: String): String? =
    (findProperty(property) as String?) ?: System.getenv(env)

publishing {
    publications {
        register<MavenPublication>("release") {
            groupId = "com.resonance"
            artifactId = "resonance-taste-android"
            version = resonanceVersion

            afterEvaluate {
                from(components["release"])
            }

            pom {
                name.set("Resonance taste engine for Android")
                description.set(
                    "The Resonance recommender (taste profile, item rating, track, album " +
                        "and shelf suggestions, cold start, mixes) and search engine as an " +
                        "in-process Android library, with a Qobuz-keyed helper. No IO, no network."
                )
                url.set("https://github.com/trijpstra-fourlights/resonance")
                scm {
                    url.set("https://github.com/trijpstra-fourlights/resonance")
                    connection.set("scm:git:https://github.com/trijpstra-fourlights/resonance.git")
                }
            }
        }
    }
    repositories {
        mavenLocal()
        maven {
            name = "GitHubPackages"
            url = uri("https://maven.pkg.github.com/trijpstra-fourlights/resonance")
            credentials {
                username = publishCredential("gpr.user", "GITHUB_ACTOR")
                password = publishCredential("gpr.key", "GITHUB_TOKEN")
            }
        }
    }
}
