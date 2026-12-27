# JNA and the generated bindings find each other by name.
-dontwarn java.awt.*
-keep class com.sun.jna.** { *; }
-keep class app.mailtidy.android.engine.** { *; }
