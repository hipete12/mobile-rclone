plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jetbrains.kotlin.plugin.serialization")
}

// The Android framework jar for Robolectric is resolved by Gradle like any other dependency (cached,
// same repositories) rather than being downloaded by the test process. Must match robolectric.properties.
val robolectricSdk: Configuration by configurations.creating { isTransitive = false }
val robolectricSdkDir = tasks.register<Sync>("robolectricSdkDir") {
    from(robolectricSdk)
    into(layout.buildDirectory.dir("robolectric-sdk"))
}

android {
    namespace = "com.mobilerclone"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.mobilerclone"
        minSdk = 26
        targetSdk = 35
        versionCode = 32
        versionName = "0.4.8"

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    val keystoreFilePath = System.getenv("ANDROID_KEYSTORE_FILE")
        ?: findProperty("android.signing.keystoreFile")?.toString()
    val keystorePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
        ?: findProperty("android.signing.keystorePassword")?.toString()
    val releaseKeyAlias = System.getenv("ANDROID_KEY_ALIAS")
        ?: findProperty("android.signing.keyAlias")?.toString()
    val releaseKeyPassword = System.getenv("ANDROID_KEY_PASSWORD")
        ?: findProperty("android.signing.keyPassword")?.toString()
    val hasReleaseSigning = !keystoreFilePath.isNullOrBlank() &&
        !keystorePassword.isNullOrBlank() &&
        !releaseKeyAlias.isNullOrBlank() &&
        !releaseKeyPassword.isNullOrBlank() &&
        file(keystoreFilePath).exists()

    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = file(keystoreFilePath!!)
                storePassword = keystorePassword
                keyAlias = releaseKeyAlias
                keyPassword = releaseKeyPassword
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            if (hasReleaseSigning) {
                signingConfig = signingConfigs.getByName("release")
            }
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

    kotlinOptions {
        jvmTarget = "17"
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    packaging {
        jniLibs {
            useLegacyPackaging = false
        }
        resources {
            excludes += "/META-INF/{AL2.0,LGPL2.1}"
        }
    }

    testOptions {
        unitTests {
            isIncludeAndroidResources = true
            isReturnDefaultValues = true
            all { test ->
                test.maxHeapSize = "2g"
                test.testLogging.exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL
                test.dependsOn(robolectricSdkDir)
                test.systemProperty("robolectric.offline", "true")
                test.systemProperty("robolectric.dependency.dir", robolectricSdkDir.get().destinationDir.path)
                // `-PuiShots=<out dir>` renders the full screenshot gallery; see UiGalleryTest.
                val shots = findProperty("uiShots")?.toString()
                if (shots != null) {
                    test.outputs.upToDateWhen { false }
                    test.systemProperty("ui.shots.dir", shots.ifBlank { file("build/ui-shots").path })
                    test.systemProperty("ui.shots.device", findProperty("uiShotsDevice")?.toString().orEmpty())
                    test.systemProperty("ui.shots.name", findProperty("uiShotsName")?.toString().orEmpty())
                }
            }
        }
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2024.10.01")
    implementation(composeBom)
    androidTestImplementation(composeBom)

    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.7")
    implementation("androidx.activity:activity-compose:1.9.3")

    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")

    implementation("androidx.browser:browser:1.8.0")
    implementation("androidx.media3:media3-transformer:1.4.1")
    implementation("androidx.media3:media3-effect:1.4.1")
    implementation("androidx.media3:media3-common:1.4.1")
    implementation("androidx.media3:media3-exoplayer:1.4.1")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.7.3")

    debugImplementation("androidx.compose.ui:ui-tooling")

    testImplementation(composeBom)
    testImplementation("androidx.compose.ui:ui-test-junit4")
    testImplementation("androidx.test.espresso:espresso-core:3.5.0")
    testImplementation("junit:junit:4.13.2")
    testImplementation("androidx.media3:media3-test-utils-robolectric:1.4.1")
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.9.0")
    testImplementation("org.robolectric:robolectric:4.13")
    robolectricSdk("org.robolectric:android-all-instrumented:14-robolectric-10818077-i6")
}
