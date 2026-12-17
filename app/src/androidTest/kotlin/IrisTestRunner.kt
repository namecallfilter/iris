package io.github.namecallfilter.iris

import android.os.Bundle
import android.system.Os
import androidx.test.runner.AndroidJUnitRunner

/** Runs the tests against [FakeTwitch], which debug builds of the app take in Twitch's place from their environment. */
class IrisTestRunner : AndroidJUnitRunner() {
	override fun onCreate(arguments: Bundle?) {
		// Before any test opens the app, which reads its environment once.
		Os.setenv("IRIS_TWITCH_ENDPOINT", FakeTwitch.start(), true)
		super.onCreate(arguments)
	}
}
