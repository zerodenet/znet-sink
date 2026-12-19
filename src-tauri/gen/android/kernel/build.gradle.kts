plugins { id("com.android.application") }

val kernelAbi = providers.gradleProperty("kernelAbi").orElse("arm64-v8a")
android {
    namespace = "org.zerodenet.znetsink.kernel"
    compileSdk = 36
    ndkVersion = "27.3.13750724"
    defaultConfig {
        applicationId = "org.zerodenet.znetsink.kernel"
        minSdk = 24
        targetSdk = 36
        versionCode = providers.gradleProperty("kernelCode").orElse("1").get().toInt()
        versionName = providers.gradleProperty("kernelVersion").orElse("development").get()
        manifestPlaceholders["kernelAbi"] = kernelAbi.get()
        manifestPlaceholders["kernelBuiltAt"] = providers.gradleProperty("kernelBuiltAt").orElse("local").get()
        manifestPlaceholders["kernelBuild"] = providers.gradleProperty("kernelBuild").orElse("local").get()
        ndk { abiFilters.add(kernelAbi.get()) }
    }
    providers.environmentVariable("ANDROID_USER_HOME").orNull?.takeIf { it.isNotBlank() }?.let {
        signingConfigs.getByName("debug").storeFile = file(it).resolve("debug.keystore")
    }
    buildTypes.getByName("debug") { applicationIdSuffix = ".debug" }
    packaging.jniLibs {
        useLegacyPackaging = true
        keepDebugSymbols.add("**/libznet_mobile_runtime.so")
    }
}
