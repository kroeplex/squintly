import javax.inject.Inject

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

/** The Rust workspace this app is built from: the repo's root. */
val rustWorkspace: File = rootDir.parentFile

/** The Android ABIs the Rust library is built for: phones, and the emulator on Intel. */
val rustAbis = listOf("arm64-v8a", "x86_64")

/** Builds the Rust library for each ABI, with cargo-ndk, into `outputDir`. */
abstract class CargoNdk @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sources: ConfigurableFileCollection

    @get:Input
    abstract val abis: ListProperty<String>

    @get:Internal
    abstract val workspace: DirectoryProperty

    @get:Internal
    abstract val ndkDirectory: DirectoryProperty

    @get:OutputDirectory
    abstract val outputDir: DirectoryProperty

    @TaskAction
    fun build() {
        exec.exec {
            workingDir = workspace.get().asFile
            environment("ANDROID_NDK_HOME", ndkDirectory.get().asFile.absolutePath)
            commandLine(
                listOf("cargo", "ndk") +
                    abis.get().flatMap { listOf("-t", it) } +
                    listOf("-o", outputDir.get().asFile.absolutePath, "build", "--release", "-p", "squintly-ffi"),
            )
        }
    }
}

/** Generates the Kotlin bindings to the Rust library, with UniFFI, into `outputDir`. */
abstract class UniffiBindings @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val library: RegularFileProperty

    @get:Internal
    abstract val workspace: DirectoryProperty

    @get:OutputDirectory
    abstract val outputDir: DirectoryProperty

    @TaskAction
    fun generate() {
        exec.exec {
            workingDir = workspace.get().asFile
            commandLine(
                "cargo", "run", "--quiet", "-p", "uniffi-bindgen", "--",
                "generate", "--library", library.get().asFile.absolutePath,
                "--language", "kotlin", "--no-format",
                "--out-dir", outputDir.get().asFile.absolutePath,
            )
        }
    }
}

android {
    namespace = "io.github.kroeplex.squintly"
    compileSdk = 37
    compileSdkMinor = 2
    ndkVersion = "29.0.14206865"

    defaultConfig {
        applicationId = "io.github.kroeplex.squintly"
        minSdk = 30
        targetSdk = 37
        versionCode = 1
        versionName = "0.1.0"
        ndk { abiFilters += rustAbis }
    }

    buildFeatures {
        compose = true
    }

    // The app's own key, wherever the environment points at it: in CI from
    // the repo's secrets, and on any machine that holds it. Builds signed
    // with it can update each other; without it, a build gets the machine's
    // debug key.
    val keystore = System.getenv("SQUINTLY_KEYSTORE_FILE")
    if (keystore != null) {
        val squintly = signingConfigs.create("squintly") {
            storeFile = file(keystore)
            storePassword = System.getenv("SQUINTLY_KEYSTORE_PASSWORD")
            keyAlias = "squintly"
            keyPassword = System.getenv("SQUINTLY_KEYSTORE_PASSWORD")
        }
        buildTypes.getByName("debug").signingConfig = squintly
    }
}

val cargoNdk = tasks.register<CargoNdk>("cargoNdk") {
    sources.from(
        fileTree(rustWorkspace.resolve("crates")) { exclude("**/target/**") },
        rustWorkspace.resolve("Cargo.toml"),
        rustWorkspace.resolve("Cargo.lock"),
    )
    abis.set(rustAbis)
    workspace.set(rustWorkspace)
    ndkDirectory.set(androidComponents.sdkComponents.ndkDirectory)
    outputDir.set(layout.buildDirectory.dir("rust/jniLibs"))
}

val uniffiBindings = tasks.register<UniffiBindings>("uniffiBindings") {
    library.set(cargoNdk.flatMap { it.outputDir.file("arm64-v8a/libsquintly_ffi.so") })
    workspace.set(rustWorkspace)
    outputDir.set(layout.buildDirectory.dir("generated/uniffi"))
}

androidComponents {
    onVariants { variant ->
        variant.sources.jniLibs?.addGeneratedSourceDirectory(cargoNdk, CargoNdk::outputDir)
        variant.sources.kotlin?.addGeneratedSourceDirectory(uniffiBindings, UniffiBindings::outputDir)
    }
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.activity.compose)
    implementation(libs.camera.camera2)
    implementation(libs.camera.lifecycle)
    implementation(libs.camera.view)
    implementation(libs.compose.material3)
    implementation(libs.compose.ui)
    implementation(libs.lifecycle.runtime.compose)
    implementation("${libs.jna.get()}@aar")
}
