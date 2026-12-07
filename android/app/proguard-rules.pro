# Keep Kotlin metadata, annotations, and generics (prevents R8 Kotlin metadata issues)
-dontobfuscate
-keepattributes *Annotation*, Signature, InnerClasses, EnclosingMethod, SourceFile, LineNumberTable
-keep class kotlin.Metadata { *; }

# Keep Android components, ViewModels, streaming engines, and HTTP control/DTO models
-keep class nl.awa.cast.MainActivity { *; }
-keep class nl.awa.cast.HelpActivity { *; }
-keep class nl.awa.cast.service.** { *; }
-keep class nl.awa.cast.debug.** { *; }
-keep class nl.awa.cast.stream.** { *; }
-keep class nl.awa.cast.ui.navigation.** { *; }
-keep class nl.awa.cast.server.** { *; }

# Keep kotlinx.serialization serializers & companions
-dontnote kotlinx.serialization.AnnotationsKt
-keepclassmembers class kotlinx.serialization.json.** {
    *** Companion;
}
-keepclasseswithmembers class kotlinx.serialization.json.** {
    kotlinx.serialization.KSerializer serializer(...);
}
-keep,includedescriptorclasses class nl.awa.cast.**$$serializer { *; }
-keepclassmembers class nl.awa.cast.** {
    *** Companion;
}
-keepclasseswithmembers class nl.awa.cast.** {
    kotlinx.serialization.KSerializer serializer(...);
}

# Keep WebRTC JNI classes called directly by libjingle_peerconnection_so.so
-keep class org.webrtc.** { *; }
-dontwarn org.webrtc.**

# Keep Miuix (blur/glass/nav/icons), CameraX, RootEncoder, and Ktor reflective classes
-keep class top.yukonga.miuix.** { *; }
-keep class com.pedro.** { *; }
-keep class io.ktor.** { *; }
-keep class androidx.camera.** { *; }

# Suppress benign warnings from desktop/JVM-only references inside Ktor & third-party libs
-dontwarn java.lang.management.**
-dontwarn top.yukonga.miuix.**
-dontwarn io.ktor.**
-dontwarn com.pedro.**
-dontwarn org.bouncycastle.**
