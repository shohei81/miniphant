# JNA looks its own classes and the bindings' Structure fields and callback
# methods up by name from native code.
-dontwarn java.awt.**
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-keep class uniffi.mphant_ffi.** { *; }
