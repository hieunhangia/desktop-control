plugins {
    id("com.android.application")
}

android {
    namespace = "com.gehihi.android"
    compileSdk = 37
    buildToolsVersion = "37.0.0"
    ndkVersion = "30.0.16248370"

    val requestedAbis = (project.findProperty("androidAbis") as? String)
        ?.split(",")
        ?.map { it.trim() }
        ?.filter { it.isNotEmpty() }
        ?.takeIf { it.isNotEmpty() }
        ?: listOf("arm64-v8a")

    defaultConfig {
        minSdk = 30
        targetSdk = 37
        versionCode = 1
        versionName = "0.1.0"

        ndk {
            abiFilters += requestedAbis
        }
    }

    flavorDimensions += "variant"
    productFlavors {
        create("gewibuVoiceControlMobile") {
            dimension = "variant"
            applicationId = "com.gewibuvoicecontrolmobile.android"
            proguardFile("src/gewibuVoiceControlMobile/proguard-rules-gewibu.pro")
        }
        create("gehihiVoiceControlMobile") {
            dimension = "variant"
            applicationId = "com.gehihivoicecontrolmobile.android"
        }
        create("promptControlMobile") {
            dimension = "variant"
            applicationId = "com.promptcontrolmobile.android"
        }
    }

    sourceSets {
        getByName("gehihiVoiceControlMobile") {
            kotlin.directories.add("src/voiceControl/java")
            res.directories.add("src/voiceControl/res")
        }
        getByName("gewibuVoiceControlMobile") {
            kotlin.directories.add("src/voiceControl/java")
            res.directories.add("src/voiceControl/res")
        }
        getByName("testGehihiVoiceControlMobile") {
            kotlin.directories.add("src/testVoiceControl/java")
        }
        getByName("testGewibuVoiceControlMobile") {
            kotlin.directories.add("src/testVoiceControl/java")
        }
    }

    androidResources {
        localeFilters += listOf("vi", "en")
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            signingConfig = signingConfigs.getByName("debug")
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        viewBinding = true
    }

    lint {
        abortOnError = true
        warningsAsErrors = true
        checkReleaseBuilds = true
        explainIssues = true
        disable += setOf(
            "GradleDependency",
            "AndroidGradlePluginVersion",
            "NewerVersionAvailable",
            "ChromeOsAbiSupport"
        )
    }

    packaging {
        jniLibs {
            useLegacyPackaging = false
        }
        resources {
            excludes += setOf(
                "DebugProbesKt.bin",
                "META-INF/AL2.0",
                "META-INF/LGPL2.1",
                "META-INF/*.version",
                "META-INF/androidx/**"
            )
        }
    }
}

tasks.withType<org.jetbrains.kotlin.gradle.tasks.KotlinCompile>().configureEach {
    compilerOptions {
        allWarningsAsErrors.set(true)
    }
}

dependencies {
    "gewibuVoiceControlMobileImplementation"(project(":uniffi-bindings-gewibu-voice-control-mobile"))
    "gehihiVoiceControlMobileImplementation"(project(":uniffi-bindings-gehihi-voice-control-mobile"))
    "promptControlMobileImplementation"(project(":uniffi-bindings-prompt-control-mobile"))
    implementation("androidx.core:core-ktx:1.20.0")
    implementation("androidx.appcompat:appcompat:1.8.0")
    implementation("com.google.android.material:material:1.14.0")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.11.1")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.11.0")

    testImplementation("junit:junit:4.13.2")
    testImplementation("net.java.dev.jna:jna:5.17.0")
}
