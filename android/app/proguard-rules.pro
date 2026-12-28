# JNA ищет методы UniFFI по именам символов, а поля структур — по @Structure.FieldOrder.
-keepattributes RuntimeVisibleAnnotations
-keep class uniffi.mcrate_ffi.** { *; }
-keep class com.sun.jna.** { *; }
-keep class dev.mcrate.android.Whisper { *; }

# Настольные методы JNA ссылаются на AWT, которого нет в Android.
-dontwarn java.awt.Component
-dontwarn java.awt.GraphicsEnvironment
-dontwarn java.awt.HeadlessException
-dontwarn java.awt.Window
