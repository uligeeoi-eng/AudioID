import com.android.build.api.artifact.SingleArtifact
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
}

// Base version. CI can replace it for one build with AUDIOID_VERSION (workflow input `version`).
// tools/resolve-version.sh reads this line, so keep the format `val appVersionName = "x.y.z"`.
val appVersionName = "0.1.0"

android {
    namespace = "com.audioid.app"
    compileSdk = 36
    ndkVersion = "28.2.13676358"            // r28c: 16 KB page alignment by default (D-24)

    defaultConfig {
        applicationId = "com.audioid.app"      // project name changes in one line (00 header)
        minSdk = 28                             // Android 9+ (D-11)
        targetSdk = 36
        // Android installs an update only over an APK with a lower versionCode. CI passes the workflow run
        // number (always increasing); local builds keep 1.
        versionCode = providers.environmentVariable("GITHUB_RUN_NUMBER").orNull?.toIntOrNull() ?: 1
        versionName = providers.environmentVariable("AUDIOID_VERSION").orNull?.takeIf { it.isNotBlank() } ?: appVersionName
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        ndk { abiFilters += "arm64-v8a" }     // single-ABI APK (I-19)
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    // Release signing comes from the environment only. Without it the release APK stays unsigned;
    // the debug key is never used as a substitute.
    val releaseKeystore = providers.environmentVariable("AUDIOID_KEYSTORE_FILE").orNull?.takeIf { it.isNotBlank() }
    signingConfigs {
        if (releaseKeystore != null) {
            create("release") {
                storeFile = file(releaseKeystore)
                storePassword = providers.environmentVariable("AUDIOID_KEYSTORE_PASSWORD").orNull
                keyAlias = providers.environmentVariable("AUDIOID_KEY_ALIAS").orNull
                keyPassword = providers.environmentVariable("AUDIOID_KEY_PASSWORD").orNull
            }
        }
    }

    buildTypes {
        release {
            signingConfig = signingConfigs.findByName("release")
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        jniLibs { useLegacyPackaging = false }
    }

    testOptions {
        unitTests { isReturnDefaultValues = true }
    }

    sourceSets {
        // Shared contract fixtures (00 §14, L2). Missing directory is ignored by Gradle.
        getByName("test") { resources.srcDir("../../docs/contract-fixtures") }
    }
}

kotlin {
    compilerOptions { jvmTarget.set(JvmTarget.JVM_17) }
}

dependencies {
    // shell
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.ktx)
    implementation(libs.androidx.lifecycle.runtime.ktx)
    implementation(libs.kotlinx.coroutines.android)

    // UI (file 01 §1) — hosted by MainActivity
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.compose.material.icons.core)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    debugImplementation(libs.compose.ui.tooling)
    debugImplementation(libs.compose.ui.test.manifest)

    // tests
    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
    testImplementation(libs.org.json)           // real org.json: android.jar stubs are not usable in JVM tests
    androidTestImplementation(libs.androidx.test.core)
    androidTestImplementation(libs.androidx.test.ext.junit)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.rules)
    androidTestImplementation(platform(libs.compose.bom))
    androidTestImplementation(libs.compose.ui.test.junit4)
}

// ───────────────────────── Rust build (00 §13, 03 §1) ─────────────────────────
val buildRust by tasks.registering(Exec::class) {
    description = "cargo ndk build of libaudioid_jni.so (arm64-v8a)"
    workingDir = rootProject.projectDir.resolve("../rust")
    commandLine(
        "cargo", "ndk", "--platform", "28",
        "-t", "arm64-v8a",
        "-o", file("src/main/jniLibs").absolutePath,
        "build", "--release", "-p", "audioid-jni",
    )
    // The release profile strips (rust/Cargo.toml). Here the symbols are kept, so that
    // rust/target/aarch64-linux-android/release/libaudioid_jni.so is the very binary that ships (for ndk-stack);
    // AGP strips the copy that goes into the APK, and tools/verify_apk.py checks that it did (I-22).
    environment("CARGO_PROFILE_RELEASE_STRIP", "none")
    environment("CARGO_PROFILE_RELEASE_DEBUG", "line-tables-only")
    // cargo-ndk must use the same NDK as AGP (`ndkVersion`), not whatever the machine defaults to.
    val ndkDirectory = androidComponents.sdkComponents.ndkDirectory
    doFirst { environment("ANDROID_NDK_HOME", ndkDirectory.get().asFile.absolutePath) }
    // `-PskipRust` lets JVM-only CI jobs / UI developers build without NDK.
    onlyIf { !project.hasProperty("skipRust") }
}
tasks.named("preBuild") { dependsOn(buildRust) }

val checkElfAlignment by tasks.registering(Exec::class) {
    description = "All .so must be aligned for 16 KB pages (D-24)"
    workingDir = rootProject.projectDir.resolve("..")
    commandLine("bash", "tools/check-elf-alignment.sh", file("src/main/jniLibs").absolutePath)
    dependsOn(buildRust)   // the libraries must exist before they are inspected
    onlyIf { !project.hasProperty("skipRust") }
}

// ───────────────────── Manifest permission whitelist (D-33, 03 §3) ─────────────────────
abstract class CheckManifestPermissionsTask : DefaultTask() {
    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val mergedManifest: RegularFileProperty

    @get:Input
    abstract val required: SetProperty<String>

    /** Permissions that libraries add automatically; allowed but not required. */
    @get:Input
    abstract val tolerated: SetProperty<String>

    @TaskAction
    fun check() {
        val factory = javax.xml.parsers.DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
        val doc = factory.newDocumentBuilder().parse(mergedManifest.get().asFile)
        val ns = "http://schemas.android.com/apk/res/android"
        val found = linkedSetOf<String>()
        for (tag in listOf("uses-permission", "uses-permission-sdk-23", "uses-permission-sdk-m")) {
            val nodes = doc.getElementsByTagName(tag)
            for (i in 0 until nodes.length) {
                val name = (nodes.item(i) as org.w3c.dom.Element).getAttributeNS(ns, "name")
                if (name.isNotEmpty()) found += name
            }
        }
        val extra = found - required.get() - tolerated.get()
        val missing = required.get() - found
        if (extra.isNotEmpty() || missing.isNotEmpty()) {
            throw GradleException(
                "Merged manifest permissions differ from the whitelist (03 §3).\n" +
                    "  unexpected: $extra\n  missing: $missing"
            )
        }
    }
}

androidComponents {
    onVariants { variant ->
        val cap = variant.name.replaceFirstChar { it.uppercase() }
        tasks.register<CheckManifestPermissionsTask>("check${cap}ManifestPermissions") {
            mergedManifest.set(variant.artifacts.get(SingleArtifact.MERGED_MANIFEST))
            required.set(
                listOf(
                    "android.permission.RECORD_AUDIO",
                    "android.permission.FOREGROUND_SERVICE",
                    "android.permission.FOREGROUND_SERVICE_MICROPHONE",
                    "android.permission.FOREGROUND_SERVICE_DATA_SYNC",
                    "android.permission.POST_NOTIFICATIONS",
                    "android.permission.WAKE_LOCK",
                )
            )
            // androidx.core >= 1.9 injects this (own, signature-level) permission into every app.
            tolerated.set(listOf("com.audioid.app.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION"))
        }
    }
}

tasks.register("checkManifestPermissions") {
    group = "verification"
    dependsOn(tasks.withType<CheckManifestPermissionsTask>())
}
tasks.named("check") { dependsOn("checkManifestPermissions", checkElfAlignment) }
