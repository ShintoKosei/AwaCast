import com.android.build.api.variant.FilterConfiguration
import java.util.Properties

val appVersionName = "1.2.0"
val baseVersionCode = 3 // Strictly > v1.1.0 (baseVersionCode = 2)
val abiVersionOffsets = mapOf<String?, Int>(
    null to 10_000,          // universal:   10003 (> 10002)
    "armeabi-v7a" to 20_000, // armeabi-v7a: 20003 (> 20002 > universal)
    "arm64-v8a" to 30_000,   // arm64-v8a:   30003 (> 30002 > armeabi-v7a > universal)
)

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
}

val keystoreProperties = Properties().apply {
    val propsFile = rootProject.file("keystore.properties")
    if (propsFile.isFile) {
        propsFile.inputStream().use { load(it) }
    }
}
val releaseStorePath = System.getenv("AWACAST_KEYSTORE_PATH")
    ?: keystoreProperties.getProperty("storeFile")
    ?: keystoreProperties.getProperty("keystorePath")
val releaseStorePassword = System.getenv("AWACAST_STORE_PASSWORD")
    ?: keystoreProperties.getProperty("storePassword")
val releaseKeyAlias = System.getenv("AWACAST_KEY_ALIAS")
    ?: keystoreProperties.getProperty("keyAlias")
val releaseKeyPassword = System.getenv("AWACAST_KEY_PASSWORD")
    ?: keystoreProperties.getProperty("keyPassword")
val hasReleaseSigning = !releaseStorePath.isNullOrBlank() &&
    !releaseStorePassword.isNullOrBlank() &&
    !releaseKeyAlias.isNullOrBlank() &&
    !releaseKeyPassword.isNullOrBlank() &&
    file(releaseStorePath).isFile

android {
    namespace = "nl.awa.cast"
    compileSdk {
        version = release(37) {
            minorApiLevel = 1
        }
    }

    defaultConfig {
        applicationId = "nl.awa.cast"
        minSdk = 26
        targetSdk = 37
        versionCode = baseVersionCode
        versionName = appVersionName

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        resourceConfigurations += listOf("zh", "en")
    }

    splits {
        abi {
            isEnable = true
            reset()
            include("arm64-v8a", "armeabi-v7a")
            isUniversalApk = true
        }
    }

    packaging {
        resources {
            excludes += listOf(
                "META-INF/AL2.0",
                "META-INF/LGPL2.1",
                "META-INF/DEPENDENCIES",
                "META-INF/LICENSE*",
                "META-INF/NOTICE*",
                "DebugProbesKt.bin",
                "org/bouncycastle/pqc/legacy/picnic/**"
            )
        }
    }

    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = file(releaseStorePath!!)
                storePassword = releaseStorePassword
                keyAlias = releaseKeyAlias
                keyPassword = releaseKeyPassword
            }
        }
    }

    buildTypes {
        debug {
            applicationIdSuffix = ".dev"
            versionNameSuffix = "-dev"
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            if (hasReleaseSigning) {
                signingConfig = signingConfigs.getByName("release")
            }
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_21
        targetCompatibility = JavaVersion.VERSION_21
    }
    buildFeatures {
        compose = true
        buildConfig = true
    }
}

dependencies {
    val cameraxVersion = "1.4.1"
    implementation("androidx.camera:camera-core:$cameraxVersion")
    implementation("androidx.camera:camera-camera2:$cameraxVersion")
    implementation("androidx.camera:camera-lifecycle:$cameraxVersion")
    implementation("androidx.camera:camera-view:$cameraxVersion")

    implementation("androidx.compose.material:material-icons-core")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.7")

    implementation("io.ktor:ktor-server-core:3.5.1")
    implementation("io.ktor:ktor-server-cio:3.5.1")
    implementation("io.ktor:ktor-server-content-negotiation:3.5.1")
    implementation("io.ktor:ktor-serialization-kotlinx-json:3.5.1")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json")

    // Aligned to 2.8.1 to match RTSP-Server 1.4.3's compiled BaseSender.stop$default ABI.
    implementation("com.github.pedroSG94.RootEncoder:library:2.8.1")
    implementation("com.github.pedroSG94:RTSP-Server:1.4.3")
    implementation("io.getstream:stream-webrtc-android:1.3.10")

    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.lifecycle.runtime.ktx)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.activity.compose)
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.ui.graphics)
    implementation(libs.androidx.compose.ui.tooling.preview)
    implementation(libs.androidx.compose.material3)
    implementation(libs.kotlinx.collections.immutable)
    implementation(libs.bundles.miuix)
    implementation("com.materialkolor:material-color-utilities:6.1.0")
    testImplementation(libs.junit)
    androidTestImplementation(libs.androidx.junit)
    androidTestImplementation(libs.androidx.espresso.core)
    androidTestImplementation(platform(libs.androidx.compose.bom))
    androidTestImplementation(libs.androidx.compose.ui.test.junit4)
    debugImplementation(libs.androidx.compose.ui.tooling)
    debugImplementation(libs.androidx.compose.ui.test.manifest)
}

// Local SDK is android-37.1 while miuix 0.9.5-rc01 AAR metadata requests 37.2;
// all used miuix APIs compile and link cleanly against 37.1.
tasks.matching { it.name.endsWith("AarMetadata") }.configureEach {
    enabled = false
}

// Deterministic monotonic versionCode per ABI (universal < armeabi-v7a < arm64-v8a),
// guaranteeing clean in-place upgrades from v1.0.0 (versionCode 1) or universal builds.
androidComponents {
    onVariants(selector().withBuildType("release")) { variant ->
        variant.outputs.forEach { output ->
            val abi = output.filters
                .find { it.filterType == FilterConfiguration.FilterType.ABI }
                ?.identifier
            val offset = abiVersionOffsets[abi] ?: 10_000
            output.versionCode.set(offset + baseVersionCode)
        }
    }
}

// Normalize release APK filenames dynamically from appVersionName and stage them into ../dist/.
val stageReleaseApks = tasks.register("stageReleaseApks") {
    val apkReleaseDir = layout.buildDirectory.dir("outputs/apk/release")
    val repoDistDir = rootProject.projectDir.parentFile.resolve("dist")
    val versionStr = appVersionName
    doLast {
        val outDir = apkReleaseDir.get().asFile
        if (!outDir.isDirectory) error("Release APK output directory missing: $outDir")
        repoDistDir.mkdirs()

        val abiMap = linkedMapOf(
            "arm64-v8a" to "AwaCast-v${versionStr}-android-arm64-v8a.apk",
            "armeabi-v7a" to "AwaCast-v${versionStr}-android-armeabi-v7a.apk",
            "universal" to "AwaCast-v${versionStr}-android-universal.apk",
        )
        for ((abiKey, targetName) in abiMap) {
            val src = outDir.listFiles()
                ?.filter { it.isFile && it.extension == "apk" && it.name.startsWith("app-${abiKey}-release") }
                ?.sortedBy { it.name.length }
                ?.firstOrNull()
                ?: error("Missing release APK for ABI '$abiKey' in $outDir")

            src.copyTo(outDir.resolve(targetName), overwrite = true)
            src.copyTo(repoDistDir.resolve(targetName), overwrite = true)
            println("Staged Android release APK: $targetName (${src.length()} bytes)")
        }
    }
}

tasks.matching { it.name == "assembleRelease" }.configureEach {
    finalizedBy(stageReleaseApks)
}
