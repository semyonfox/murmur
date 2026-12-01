import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import java.net.URI

val releaseKeystore = providers.environmentVariable("MURMUR_ANDROID_KEYSTORE").orNull
val releaseStorePassword = providers.environmentVariable("MURMUR_ANDROID_STORE_PASSWORD").orNull
val releaseKeyAlias = providers.environmentVariable("MURMUR_ANDROID_KEY_ALIAS").orNull
val releaseKeyPassword = providers.environmentVariable("MURMUR_ANDROID_KEY_PASSWORD").orNull
val releaseSigningValues = listOf(releaseKeystore, releaseStorePassword, releaseKeyAlias, releaseKeyPassword)
val legacyBridge = providers.gradleProperty("murmurLegacyBridge").map(String::toBoolean).getOrElse(false)
require(releaseSigningValues.all { it.isNullOrBlank() } || releaseSigningValues.all { !it.isNullOrBlank() }) {
    "Set all four MURMUR_ANDROID signing variables or none of them"
}

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "dev.local.murmur"
    compileSdk = 37

    externalNativeBuild {
        cmake { path = file("src/main/cpp/CMakeLists.txt") }
    }

    buildFeatures {
        buildConfig = true
        compose = true
    }

    if (releaseSigningValues.all { !it.isNullOrBlank() }) {
        signingConfigs {
            create("murmurRelease") {
                storeFile = file(releaseKeystore!!)
                storePassword = releaseStorePassword
                keyAlias = releaseKeyAlias
                keyPassword = releaseKeyPassword
            }
        }
        buildTypes.getByName("release").signingConfig = signingConfigs.getByName("murmurRelease")
    }

    defaultConfig {
        ndk { abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86_64", "x86") }
        externalNativeBuild { cmake { targets += "murmur_whisper" } }
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        applicationId = if (legacyBridge) "dev.local.murmur" else "ie.semyon.murmur"
        minSdk = 26
        targetSdk = 36
        versionCode = if (legacyBridge) 6 else 30
        versionName = if (legacyBridge) "0.1.5-bridge" else "0.1.29"
        manifestPlaceholders["migrationProviderEnabled"] = legacyBridge.toString()
        val updateManifestUrl = providers.gradleProperty("murmurUpdateManifestUrl").orNull
            ?: "https://github.com/semyonfox/murmur/releases/latest/download/android-update.json"
        require(updateManifestUrl.isEmpty() || updateManifestUrl.startsWith("https://")) {
            "murmurUpdateManifestUrl must use HTTPS"
        }
        buildConfigField("String", "UPDATE_MANIFEST_URL", "\"${updateManifestUrl.replace("\\", "\\\\").replace("\"", "\\\"")}\"")
        val telemetryEndpoint = providers.gradleProperty("murmurTelemetryEndpoint").orNull ?: ""
        require(telemetryEndpoint.isEmpty() || runCatching {
            val uri = URI(telemetryEndpoint)
            uri.scheme == "https" && !uri.host.isNullOrBlank() && uri.path == "/v1/events" &&
                uri.userInfo == null && uri.query == null && uri.fragment == null
        }.getOrDefault(false)) { "murmurTelemetryEndpoint must be an HTTPS /v1/events URL without credentials or query" }
        val telemetryEnabled = providers.gradleProperty("murmurTelemetryEnabled").orNull == "true"
        buildConfigField("boolean", "TELEMETRY_ENABLED", telemetryEnabled.toString())
        buildConfigField("String", "TELEMETRY_ENDPOINT", "\"$telemetryEndpoint\"")
        // the dsn stays out of git: set murmurSentryDsn in ~/.gradle/gradle.properties. builds without it send nothing
        val sentryDsn = providers.gradleProperty("murmurSentryDsn").orNull ?: ""
        require(sentryDsn.isEmpty() || runCatching { URI(sentryDsn).let { it.scheme == "https" && !it.host.isNullOrBlank() } }.getOrDefault(false)) {
            "murmurSentryDsn must be an https Sentry DSN"
        }
        buildConfigField("String", "SENTRY_DSN", "\"$sentryDsn\"")
        // share of sessions that send traces. 1.0 on your own builds, low for anyone else's
        val sentryTraceRate = providers.gradleProperty("murmurSentryTraceRate").orNull?.let { it.toDoubleOrNull() ?: -1.0 } ?: 0.02
        require(sentryTraceRate in 0.0..1.0) { "murmurSentryTraceRate must be a number between 0 and 1" }
        buildConfigField("double", "SENTRY_TRACE_RATE", sentryTraceRate.toString())
    }

    // the engine benchmark replays whisper.cpp's public-domain jfk sample instead of a personal recording
    sourceSets.getByName("androidTest").assets.directories.add("../native/whisper.cpp/samples")

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

dependencies {
    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    implementation("io.sentry:sentry-android:8.62.0")
    implementation("androidx.core:core:1.19.1")
    implementation(platform("androidx.compose:compose-bom:2026.09.00"))
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-core")
    implementation("androidx.compose.ui:ui")
    // alpha api, needs kotlin 2.4 metadata
    implementation("com.google.mlkit:genai-speech-recognition:1.0.0-alpha2")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20260814")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
}
