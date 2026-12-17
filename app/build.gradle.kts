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
}

gpui {
	cargoPackage = "iris"
}

dependencies {
	implementation("io.github.namecallfilter.gpui:host:0.4.0")
	implementation("io.github.namecallfilter.gpui:video:0.4.0")
	implementation("io.github.namecallfilter.gpui:webview:0.4.0")
	androidTestImplementation("androidx.test:core:1.7.0")
	androidTestImplementation("androidx.test:runner:1.7.0")
	androidTestImplementation("androidx.test.ext:junit:1.3.0")
	androidTestImplementation("androidx.test.uiautomator:uiautomator:2.3.0")
	androidTestImplementation("com.google.android.apps.common.testing.accessibility.framework:accessibility-test-framework:4.1.1")
}
