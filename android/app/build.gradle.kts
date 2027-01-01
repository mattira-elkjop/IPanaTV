plugins { id("com.android.application") }

// The key that signs every version is never in the repository. Without it the build has a throwaway
// key, and can't be installed over a real version.
val key: String? = System.getenv("IPANATV_KEY")

android {
    // Updates install only over an app with the same name and key: never change either.
    namespace = "io.github.mattira_elkjop.ipanatv"
    compileSdk = 36
    ndkVersion = "29.0.14206865"
    defaultConfig {
        applicationId = "io.github.mattira_elkjop.ipanatv"
        minSdk = 26
        targetSdk = 36
        versionCode = 29
        // The same as on Windows.
        versionName = Regex("version = \"(.+)\"").find(rootDir.resolve("../Cargo.toml").readText())!!.groupValues[1]
        // Tells the newest version: `Updates.kt`. Another address can be given for trying it.
        manifestPlaceholders["updates"] = System.getenv("IPANATV_UPDATES") ?: "https://raw.githubusercontent.com/mattira-elkjop/IPanaTV/main/android/latest.json"
    }
    signingConfigs {
        if (key != null) create("own") {
            storeFile = file(key)
            storePassword = System.getenv("IPANATV_KEY_PASSWORD")
            keyAlias = "ipanatv"
            keyPassword = System.getenv("IPANATV_KEY_PASSWORD")
        }
    }
    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "keep.pro")
            signingConfig = signingConfigs.getByName(if (key != null) "own" else "debug")
        }
    }
    // The tests on an emulator ask the app what is on its screen: `Told.kt`. Never in a version for users.
    if (System.getenv("IPANATV_TOLD") != null) {
        check(key == null) { "a version with the real key can't have the part for the tests" }
        sourceSets.getByName("release") {
            kotlin.srcDir("src/told/kotlin")
            manifest.srcFile("src/told/AndroidManifest.xml")
        }
    }
    // One for each kind of processor, and one with both kinds that TVs and phones have.
    splits.abi {
        isEnable = true
        reset()
        include(*(System.getenv("IPANATV_ABIS") ?: "armeabi-v7a,arm64-v8a").split(",").toTypedArray())
        isUniversalApk = true
    }
    packaging.jniLibs.useLegacyPackaging = true
    // The engines bring all kinds along, which would go into the one with both.
    if (System.getenv("IPANATV_ABIS") == null) packaging.jniLibs.excludes += listOf("lib/x86/**", "lib/x86_64/**")
}

dependencies {
    implementation("org.videolan.android:libvlc-all:3.7.8")
    // Plays first. VLC takes over what it can't.
    implementation("androidx.media3:media3-exoplayer:1.11.2")
    implementation("androidx.media3:media3-exoplayer-hls:1.11.2")
    // Only for the tests of the Samsung TV installer, which run without a device: `gradle testDebugUnitTest`.
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20250517")
}
