pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "gehihi-android"
include(":uniffi-bindings-gewibu-voice-mobile-control", ":uniffi-bindings-gehihi-voice-mobile-control", ":app")
