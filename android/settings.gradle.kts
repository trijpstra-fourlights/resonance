pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositories {
        google()
        // Google's public mirror of Maven Central, asked first: Maven Central
        // answers 429 "Too Many Requests" to CI runners on a cold cache, and the
        // screenshot tests' Robolectric native runtime is a large download that
        // kept tripping it. Anything the mirror lacks still comes from
        // mavenCentral() below.
        maven("https://maven-central.storage-download.googleapis.com/maven2/")
        mavenCentral()
    }
}

rootProject.name = "Resonance"
include(":app")
include(":taste")
