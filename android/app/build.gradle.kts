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
// passwords from the environment, or else from Gradle properties in
// ~/.gradle/gradle.properties, never from a file in the repository
// (docs/releasing.md). The alias defaults to `miniphant` and the key's
// password to the keystore's, as keytool's PKCS12 keystores have it.
fun releaseSetting(name: String): String? =
    (providers.environmentVariable(name).orNull?.takeIf { it.isNotBlank() }
        ?: providers.gradleProperty(name).orNull)?.takeIf { it.isNotBlank() }

val releaseKeystore = releaseSetting("MPH_ANDROID_KEYSTORE")
    ?.replaceFirst(Regex("^~(?=/)"), System.getProperty("user.home"))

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
            // For the crash reports in the Play Console; no phone downloads them.
            debugSymbolLevel = "SYMBOL_TABLE"
        }
    }

    signingConfigs {
        if (releaseKeystore != null) {
            create("release") {
                val store = file(releaseKeystore)
                if (!store.isFile) throw GradleException("MPH_ANDROID_KEYSTORE: no keystore at $store")
                val password = releaseSetting("MPH_ANDROID_KEYSTORE_PASSWORD")
                    ?: throw GradleException("MPH_ANDROID_KEYSTORE is set but MPH_ANDROID_KEYSTORE_PASSWORD is not")
                storeFile = store
                storePassword = password
                keyAlias = releaseSetting("MPH_ANDROID_KEY_ALIAS") ?: "miniphant"
                keyPassword = releaseSetting("MPH_ANDROID_KEY_PASSWORD") ?: password
            }
        }
    }

    // One app from two places. `apk` is for the releases on GitHub and updates
    // itself; Google Play updates `play`, and forbids it to do so.
    flavorDimensions += "from"
    productFlavors {
        create("apk")
        create("play")
    }

    bundle {
        // The app can speak another language than the phone, which Google Play
        // would leave out.
        language {
            enableSplit = false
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

    sourceSets {
        getByName("main") {
            // UniFFI bindings written by build-rust.sh.
            kotlin.directories += "src/bindings/kotlin"
        }
    }
}

androidComponents {
    finalizeDsl { app ->
        // Strips the libraries: the newest NDK, which build-rust.sh takes as well.
        val installed = sdkComponents.sdkDirectory.get().dir("ndk").asFile.list().orEmpty()
        val version = compareBy<List<Int>>({ it[0] }, { it[1] }, { it[2] })
        installed.filter { it.matches(Regex("""\d+\.\d+\.\d+""")) }
            .maxWithOrNull(compareBy(version) { it.split('.').map(String::toInt) })
            ?.let { app.ndkVersion = it }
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
    implementation(libs.androidx.webkit)
    implementation(libs.jna) {
        artifact {
            type = "aar"
        }
    }
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.zxing.core)
    constraints {
        // The app has no fragments. CameraX brings 1.1.0 along, which Google Play calls outdated.
        implementation(libs.androidx.fragment)
    }

    testImplementation(libs.junit)
}

if (releaseKeystore == null) {
    tasks.matching { it.name == "assembleApkRelease" || it.name == "bundlePlayRelease" }.configureEach {
        doLast {
            logger.warn(
                "No release key (MPH_ANDROID_KEYSTORE), so the release build is signed with the debug key " +
                    "and its version ends in -debug-signed; docs/releasing.md says how to make one."
            )
        }
    }
}
