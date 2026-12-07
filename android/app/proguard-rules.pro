# JNI: native code looks these up by name/signature (03 §1).
-keep class com.audioid.app.nativebridge.** { *; }
-keepclassmembers class * implements com.audioid.app.nativebridge.HostCallbacks { *; }
