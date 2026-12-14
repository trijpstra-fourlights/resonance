plugins {
    id("com.android.application") version "9.4.1" apply false
    id("com.android.library") version "9.4.1" apply false
    id("org.jetbrains.kotlin.plugin.compose") version "2.4.21" apply false
    // JVM screenshot tests of the phone screens (app/src/test/.../ui/screenshots).
    id("io.github.takahirom.roborazzi") version "1.82.0" apply false
}
