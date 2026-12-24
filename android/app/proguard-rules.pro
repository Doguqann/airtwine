# JNA finds these by name from native code.
-dontwarn java.awt.**
-keep class com.sun.jna.* { *; }
-keepclassmembers class * extends com.sun.jna.* { public *; }
-keep class uniffi.airtwine_ffi.** { *; }
