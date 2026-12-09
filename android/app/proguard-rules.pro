# Safe speed-up: R8 may widen access modifiers and inline across classes. JNI lookups by name are not
# affected, because the nativebridge members stay kept below (their names and signatures are unchanged).
-allowaccessmodification

# JNI: native code looks these up by name/signature (03 §1).
-keep class com.audioid.app.nativebridge.** { *; }
-keepclassmembers class * implements com.audioid.app.nativebridge.HostCallbacks { *; }
