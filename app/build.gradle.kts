plugins {
	id("com.android.application")
	id("io.github.namecallfilter.gpui")
}

android {
	namespace = "io.github.namecallfilter.iris"
	compileSdk = 37
	ndkVersion = providers.gradleProperty("ndkVersion").get()

	defaultConfig {
		applicationId = "io.github.namecallfilter.iris"
		minSdk = 29
		targetSdk = 37
		versionCode = 1
		versionName = "0.1.0"
		testInstrumentationRunner = "io.github.namecallfilter.iris.IrisTestRunner"
	}

	val signing = listOf("IRIS_KEYSTORE_PATH", "IRIS_KEYSTORE_PASSWORD", "IRIS_KEY_ALIAS", "IRIS_KEY_PASSWORD")
		.associateWith { providers.environmentVariable(it).orNull.orEmpty() }
	if (signing.values.any(String::isNotEmpty)) {
		val missing = signing.filterValues(String::isEmpty).keys
		check(missing.isEmpty()) { "Release signing is half set up: $missing are not set" }
		buildTypes.getByName("release").signingConfig = signingConfigs.create("release") {
			storeFile = file(signing.getValue("IRIS_KEYSTORE_PATH"))
			storePassword = signing.getValue("IRIS_KEYSTORE_PASSWORD")
			keyAlias = signing.getValue("IRIS_KEY_ALIAS")
			keyPassword = signing.getValue("IRIS_KEY_PASSWORD")
		}
	}
}

gpui {
	cargoPackage = "iris"
}

dependencies {
	implementation("io.github.namecallfilter.gpui:host:0.9.1")
	implementation("io.github.namecallfilter.gpui:video:0.9.1")
	implementation("io.github.namecallfilter.gpui:webview:0.9.1")
	androidTestImplementation("androidx.test:core:1.7.0")
	androidTestImplementation("androidx.test:runner:1.7.0")
	androidTestImplementation("androidx.test.ext:junit:1.3.0")
	androidTestImplementation("androidx.test.uiautomator:uiautomator:2.3.0")
	androidTestImplementation("com.google.android.apps.common.testing.accessibility.framework:accessibility-test-framework:4.1.1")
}
