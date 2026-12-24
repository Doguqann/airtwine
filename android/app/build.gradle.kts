import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "io.github.airtwine"
    compileSdk = 37

    defaultConfig {
        applicationId = "io.github.doguqann.airtwine"
        minSdk = 29
        targetSdk = 36
        versionCode = 2
        versionName = "0.1.1"
    }

    // Where the key for publishing is. Without it the app is signed for trying out only.
    val signing = Properties().apply {
        rootProject.file("signing.properties").takeIf { it.exists() }?.reader()?.use(::load)
    }
    if (!signing.isEmpty) signingConfigs.create("publish") {
        storeFile = file(signing.getProperty("file"))
        storePassword = signing.getProperty("password")
        keyAlias = signing.getProperty("alias")
        keyPassword = signing.getProperty("password")
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.findByName("publish") ?: signingConfigs.getByName("debug")
        }
    }

    splits {
        abi {
            isEnable = true
            reset()
            include("arm64-v8a", "armeabi-v7a")
            if (providers.gradleProperty("emulator").isPresent) include("x86_64")
            isUniversalApk = false
        }
    }

    // Compressed libraries make the download smaller; Android unpacks them on install.
    packaging.jniLibs.useLegacyPackaging = true

    androidResources.generateLocaleConfig = true
    buildFeatures {
        compose = true
        buildConfig = true
    }
}

dependencies {
    // Newer ones need the Android 37.1 platform.
    implementation(platform("androidx.compose:compose-bom:2026.09.00"))
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.activity:activity-compose:1.13.1")
    implementation("androidx.camera:camera-camera2:1.7.0")
    implementation("androidx.camera:camera-compose:1.7.0")
    implementation("androidx.camera:camera-lifecycle:1.7.0")
    implementation("com.google.zxing:core:3.6.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.11.0")
    implementation("net.java.dev.jna:jna:5.19.1@aar")
}
