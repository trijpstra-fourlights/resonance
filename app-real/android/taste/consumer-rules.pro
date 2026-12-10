# R8/ProGuard rules bundled in the AAR (as proguard.txt) and applied to every app
# that takes the engine, so a minified host needs no rules of its own.

# JNA finds structures, callbacks and its native dispatch by reflection and by
# name; renaming or stripping any of it breaks the first call into the engine.
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { public *; }
-dontwarn java.awt.**

# The UniFFI bindings: JNA binds the `UniffiLib` interface's methods to the
# library's C symbols by name, and the callback/structure classes are reached by
# reflection, so the generated package is kept whole.
-keep class com.resonance.music.taste.ffi.** { *; }
