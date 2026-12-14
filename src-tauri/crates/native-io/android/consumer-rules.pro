# Tauri discovers these entry points and annotations through reflection.
-keepattributes *Annotation*
-keep class org.zerodenet.znetsink.nativeio.NativeIoPlugin { *; }
-keep class org.zerodenet.znetsink.nativeio.NativeIoArgs { *; }
-keepclassmembers class * {
    @app.tauri.annotation.Command <methods>;
    @app.tauri.annotation.ActivityCallback <methods>;
    @app.tauri.annotation.PermissionCallback <methods>;
}

# Name-bound external fun methods and every class in their JNI descriptors.
# Generated Wry and app.tauri bridges have their own upstream keep rules.
-keep,includedescriptorclasses class org.zerodenet.znetsink.nativeio.** {
    native <methods>;
}

# VPN lifecycle entry points and name-bound protector methods.
-keep class org.zerodenet.znetsink.nativeio.DefaultNetworkProtector { *; }
-keep class org.zerodenet.znetsink.nativeio.ZNetVpnService { *; }
