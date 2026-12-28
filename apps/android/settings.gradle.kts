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
include(":uniffi-bindings-gewibu-voice-control-mobile", ":uniffi-bindings-gehihi-voice-control-mobile", ":uniffi-bindings-prompt-control-mobile", ":app")
