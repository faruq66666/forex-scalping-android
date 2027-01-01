# Keep JNI bridge methods from being obfuscated or stripped in release APK.
-keep class com.scalping.signal.NativeBridge {
    public static native <methods>;
}
-keepclasseswithmembernames class * {
    native <methods>;
}
