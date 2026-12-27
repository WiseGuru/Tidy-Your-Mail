import java.util.Properties
import javax.inject.Inject
import org.gradle.process.ExecOperations
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.detekt)
}

detekt {
    buildUponDefaultConfig = true
    config.setFrom(rootProject.file("config/detekt/detekt.yml"))
    source.setFrom("src/main/kotlin", "src/test/kotlin")
    parallel = true
}
tasks.withType<io.gitlab.arturbosch.detekt.Detekt>().configureEach {
    jvmTarget = "17"
}

val rust: Directory = rootProject.layout.projectDirectory.dir("../mobile")
val ndk = "29.0.14206865"

// Trusts the test mail server of docs/TESTING.md, so it is only for the emulator. The Rust side
// refuses to build it without debug checks, which is what keeps it out of an app for a phone.
val withStandIn = providers.gradleProperty("standIn").map(String::toBoolean).getOrElse(false)
val processors = providers.gradleProperty("abis").getOrElse("arm64-v8a,x86_64").split(",")

// Machine-local settings, ignored by git: the SDK's place, and optionally apkSyncDir.
val localProperties = Properties().apply {
    val file = rootProject.file("local.properties")
    if (file.isFile) file.inputStream().use(::load)
}

/** Builds the Rust library for Android. Cargo finds out by itself what has to be built again. */
abstract class BuildRust @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sources: ConfigurableFileCollection

    @get:Internal
    abstract val crate: DirectoryProperty

    @get:Input
    abstract val abis: ListProperty<String>

    @get:Input
    abstract val standIn: Property<Boolean>

    @get:Internal
    abstract val ndkFolder: DirectoryProperty

    @get:OutputDirectory
    abstract val libraries: DirectoryProperty

    @TaskAction
    fun build() {
        // Left over from other kinds of processor, it would end up in the app.
        libraries.get().asFile.deleteRecursively()
        val cargo = listOf(File(System.getProperty("user.home"), ".cargo/bin/cargo").path, "ndk")
        val targets = abis.get().flatMap { listOf("-t", it) }
        val kind = if (standIn.get()) listOf("--features", "stand-in") else listOf("--release")
        exec.exec {
            workingDir(crate)
            environment("ANDROID_NDK_HOME", ndkFolder.get().asFile.path)
            environment("PATH", File(System.getProperty("user.home"), ".cargo/bin").path + ":" + System.getenv("PATH"))
            commandLine(cargo + targets + listOf("-P", "26", "-o", libraries.get().asFile.path, "build", "--lib", "--locked") + kind)
        }
    }
}

/** Writes the Kotlin that calls the library, from what the library says about itself. */
abstract class WriteBindings @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val libraries: DirectoryProperty

    @get:Internal
    abstract val crate: DirectoryProperty

    @get:OutputDirectory
    abstract val kotlin: DirectoryProperty

    @TaskAction
    fun write() {
        val library = libraries.get().asFile.walk().first { it.name == "libmail_tidy_mobile.so" }
        exec.exec {
            workingDir(crate)
            commandLine(
                File(System.getProperty("user.home"), ".cargo/bin/cargo").path, "run", "--quiet", "--locked",
                "--features", "bindgen", "--bin", "uniffi-bindgen", "--",
                "generate", "--library", library.path, "--language", "kotlin", "--no-format",
                "--out-dir", kotlin.get().asFile.path,
            )
        }
    }
}

android {
    namespace = "app.mailtidy.android"
    compileSdk = 37
    ndkVersion = ndk

    defaultConfig {
        applicationId = "app.mailtidy.android"
        minSdk = 26
        targetSdk = 37
        // The libraries of others come for more processors. On those, the app would install and not start.
        ndk { abiFilters += processors }
        versionCode = 1
        // The version is the crate's, so that it is written in one place.
        versionName = Regex("(?m)^version = \"(.+)\"").find(rust.file("Cargo.toml").asFile.readText())!!.groupValues[1]
    }

    buildTypes {
        debug {
            // A debug build installs beside a release one instead of fighting its signature.
            applicationIdSuffix = ".debug"
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }

    dependenciesInfo {
        includeInApk = false
        includeInBundle = false
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    lint {
        abortOnError = true
        checkDependencies = false
        // Facts about Maven, not about this code.
        disable += setOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion")
        // These weaken what docs/SECURITY.md promises, so they fail even where lint only warns.
        error += setOf(
            "ExportedContentProvider", "ExportedReceiver", "ExportedService", "ExportedPreferenceActivity",
            "UnsafeIntentLaunch", "UnsafeImplicitIntentLaunch", "UnsafeDynamicallyLoadedCode",
            "SetJavaScriptEnabled", "JavascriptInterface", "AddJavascriptInterface",
            "SetWorldReadable", "SetWorldWritable", "WorldReadableFiles", "WorldWriteableFiles",
            "AllowBackup", "HardcodedDebugMode", "UnprotectedSMSBroadcastReceiver",
            "TrustAllX509TrustManager", "BadHostnameVerifier",
            "LogConditional", "GrantAllUris", "UnspecifiedImmutableFlag", "MutableImplicitPendingIntent",
        )
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

androidComponents {
    val sdk = sdkComponents.sdkDirectory
    val buildRust = tasks.register<BuildRust>("buildRust") {
        crate.set(rust)
        sources.from(rust.dir("src"), rust.file("Cargo.toml"), rust.file("Cargo.lock"), rust.file("uniffi.toml"))
        sources.from(rust.dir("../core/src"), rust.file("../core/Cargo.toml"))
        abis.set(processors)
        standIn.set(withStandIn)
        ndkFolder.set(sdk.map { it.dir("ndk/$ndk") })
        libraries.set(layout.buildDirectory.dir("rust/libraries"))
    }
    val writeBindings = tasks.register<WriteBindings>("writeBindings") {
        crate.set(rust)
        libraries.set(buildRust.flatMap { it.libraries })
        kotlin.set(layout.buildDirectory.dir("rust/kotlin"))
    }
    beforeVariants(selector().withBuildType("release")) { it.enable = !withStandIn }
    onVariants { variant ->
        if (withStandIn) variant.sources.manifests.addStaticManifestFile("src/standIn/AndroidManifest.xml")
        variant.sources.jniLibs?.addGeneratedSourceDirectory(buildRust, BuildRust::libraries)
        variant.sources.kotlin?.addGeneratedSourceDirectory(writeBindings, WriteBindings::kotlin)
    }
}

// Copies each debug app into a folder that reaches the owner's phone, if local.properties names one.
localProperties.getProperty("apkSyncDir")?.takeUnless { withStandIn }?.let { syncDir ->
    val syncDebugApk = tasks.register<Copy>("syncDebugApk") {
        from(layout.buildDirectory.dir("outputs/apk/debug")) {
            include("*.apk")
        }
        into(syncDir)
    }
    tasks.matching { it.name == "assembleDebug" }.configureEach {
        finalizedBy(syncDebugApk)
    }
}

dependencies {
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.androidx.core.ktx)
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.jna) { artifact { type = "aar" } }

    testImplementation(libs.junit)
}
