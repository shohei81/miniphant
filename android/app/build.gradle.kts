plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

// A release takes its version from the tag it is built from (`v1.2.3`, or
// `1.2.3`), given as MPH_VERSION; without one the build is 0.0.1.
val releaseVersion = (System.getenv("MPH_VERSION") ?: "0.0.1").removePrefix("v")
// 1.2.3 is 10203, so every later version has a larger code. Each part has two
// digits of room; a pre-release suffix (`-rc1`) does not count.
val releaseVersionCode =
    releaseVersion.substringBefore('-').split('.').map { it.toIntOrNull() ?: 0 }
        .let { parts -> (parts + listOf(0, 0, 0)).take(3) }
        .let { (major, minor, patch) ->
            require(minor < 100 && patch < 100) { "MPH_VERSION parts above 99: $releaseVersion" }
            maxOf(1, major * 10000 + minor * 100 + patch)
        }

// The release key, when the build is given one: the keystore file and its
// passwords from the environment, never from a file in the repository.
val releaseKeystore = System.getenv("MPH_ANDROID_KEYSTORE")?.takeIf { it.isNotBlank() }

android {
    namespace = "dev.miniphant.app"
    compileSdk {
        version = release(37) {
            minorApiLevel = 2
        }
    }

    defaultConfig {
        applicationId = "dev.miniphant.app"
        minSdk = 26
        targetSdk = 37
        versionCode = releaseVersionCode
        versionName = releaseVersion
        // build-rust.sh builds the client core for these ABIs only; without
        // the filter JNA's 32-bit libraries would make the APK installable on
        // devices it cannot run on.
        ndk {
            abiFilters += listOf("arm64-v8a", "x86_64")
        }
    }

    signingConfigs {
        if (releaseKeystore != null) {
            create("release") {
                storeFile = file(releaseKeystore)
                storePassword = System.getenv("MPH_ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("MPH_ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("MPH_ANDROID_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            // Without a release key the APK is signed with the debug key,
            // which every Android SDK has: it installs and runs, but cannot
            // be updated by a properly signed one. Its version says so.
            if (releaseKeystore != null) {
                signingConfig = signingConfigs.getByName("release")
            } else {
                signingConfig = signingConfigs.getByName("debug")
                versionNameSuffix = "-debug-signed"
            }
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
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
        jniLibs {
            // build-rust.sh already strips the client core, by far the
            // largest library. Stripping the rest would save a few kilobytes
            // and make the build depend on an NDK installed where Gradle
            // looks for one.
            keepDebugSymbols += "**/*.so"
        }
    }

    sourceSets {
        getByName("main") {
            // UniFFI bindings written by build-rust.sh.
            kotlin.directories += "src/bindings/kotlin"
        }
    }
}

dependencies {
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.camera.camera2)
    implementation(libs.androidx.camera.lifecycle)
    implementation(libs.androidx.camera.view)
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.core)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.jna) {
        artifact {
            type = "aar"
        }
    }
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.zxing.core)

    testImplementation(libs.junit)
}
