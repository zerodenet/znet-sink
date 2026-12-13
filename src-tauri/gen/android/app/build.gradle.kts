import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

// Sideload APKs trade install-time extraction and disk usage for smaller downloads.
// For the Play AAB channel pass -PznetUncompressedJni=true (mmap-ready libraries).
val uncompressedJni = providers.gradleProperty("znetUncompressedJni")
    .map { it.toBooleanStrict() }
    .orElse(false)

android {
    compileSdk = 36
    // AGP ignores ANDROID_NDK_HOME when locating llvm-strip. Its default
    // revision is not installed on the Android build host.
    ndkVersion = "27.3.13750724"
    namespace = "org.zerodenet.znetsink"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "org.zerodenet.znetsink"
        minSdk = 24
        targetSdk = 36
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    // The build helper supplies a fresh private directory. Pin the SDK Debug
    // signer to that directory instead of falling back to the runner's HOME.
    // Ordinary manual Gradle builds without this variable keep the SDK default.
    providers.environmentVariable("ANDROID_USER_HOME").orNull
        ?.takeIf { it.isNotBlank() }
        ?.let { androidUserHome ->
            signingConfigs.getByName("debug").storeFile =
                file(androidUserHome).resolve("debug.keystore")
        }
    packaging {
        jniLibs.useLegacyPackaging = !uncompressedJni.get()
    }
    buildTypes {
        getByName("debug") {
            // Development signing is isolated from the unsigned Release variant.
            // CI uses a fresh Android user directory and never retains this key.
            signingConfig = signingConfigs.getByName("debug")
            applicationIdSuffix = ".debug"
            versionNameSuffix = "-debug"
            manifestPlaceholders["usesCleartextTraffic"] = "false"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
        }
        getByName("release") {
            // Reviewable unsigned host artifact; signing is a separate, unauthorized step.
            signingConfig = null
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                *fileTree(".") { include("**/*.pro") }
                    .plus(getDefaultProguardFile("proguard-android-optimize.txt"))
                    .toList().toTypedArray()
            )
        }
    }
    kotlinOptions {
        jvmTarget = "1.8"
    }
    buildFeatures {
        buildConfig = true
    }
}

rust {
    rootDirRel = "../../../"
}

// The Debug helper already strips its staged runtime. A packaging block
// nested inside buildTypes would actually configure every variant.
androidComponents.onVariants(androidComponents.selector().withBuildType("debug")) { variant ->
    variant.packaging.jniLibs.keepDebugSymbols.add("**/libznet_mobile_runtime.so")
}

androidComponents.onVariants(androidComponents.selector().withBuildType("release")) { variant ->
    val suffix = variant.name.replaceFirstChar { it.uppercase() }
    val flavor = variant.productFlavors.single { it.first == "abi" }.second
    val abis = android.productFlavors.getByName(flavor).ndk.abiFilters.sorted()
    val stage = tasks.register<Exec>("stage${suffix}Inputs") {
        dependsOn("rustBuild$suffix")
        val symbols = providers.environmentVariable("ZNET_RELEASE_SYMBOLS").orNull
            ?.let { file(it).resolve(variant.name) }
            ?: layout.buildDirectory.dir("outputs/native-symbols/${variant.name}").get().asFile
        // Archive Cargo outputs before packaging, never the stripped copies.
        // Tauri's GUI symlink target can change between invocations.
        outputs.upToDateWhen { false }
        commandLine("python3", "-B", file("../../../../scripts/stage-android-release.py"),
            file("src/main"), symbols, *abis.toTypedArray())
    }
    tasks.matching { it.name == "merge${suffix}JniLibFolders" || it.name == "merge${suffix}Assets" }
        .configureEach { dependsOn(stage) }
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = "tauri.build.gradle.kts")
