package io.github.namecallfilter.iris

import android.content.Intent
import android.net.Uri
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.Until
import io.github.namecallfilter.gpui.GpuiActivity
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

// The tests share the app's process, which keeps its tabs when an activity finishes, so each ends with the app as it starts.
@RunWith(AndroidJUnit4::class)
class AppTest {
	private val instrumentation = InstrumentationRegistry.getInstrumentation()
	private val device = UiDevice.getInstance(instrumentation)

	@Test
	fun launchesIrisRootScreen() {
		ActivityScenario.launch(GpuiActivity::class.java).use {
			awaitTitle("iris-title", "Iris")
		}
	}

	@Test
	fun eachTabKeepsItsScreensAndBackGoesThroughThemToTheFirstTab() {
		ActivityScenario.launch(GpuiActivity::class.java).use {
			open("https://www.twitch.tv/Shroud")
			awaitTitle("channel-title", "shroud")

			selectTab("Browse")
			awaitTitle("browse-title", "Browse")
			awaitGone("channel-title")
			selectTab("Settings")
			awaitTitle("settings-title", "Settings")
			selectTab("Following")
			awaitTitle("channel-title", "shroud")

			selectTab("Settings")
			awaitTitle("settings-title", "Settings")
			device.pressBack()
			awaitTitle("channel-title", "shroud")
			device.pressBack()
			awaitTitle("iris-title", "Iris")
			awaitGone("channel-title")
		}
	}

	@Test
	fun backAtTheFirstTabLeavesTheApp() {
		ActivityScenario.launch(GpuiActivity::class.java).use {
			awaitTitle("iris-title", "Iris")
			device.pressBack()
			awaitGone("iris-title")
		}
	}

	@Test
	fun aLinkThatStartsTheAppOpensItsVideoOverTheWholeWindow() {
		ActivityScenario.launch<GpuiActivity>(link("https://m.twitch.tv/videos/2345678901?t=1h")).use {
			awaitTitle("vod-title", "Video 2345678901")
			awaitGone(tab("Browse"))
			device.pressBack()
			awaitTitle("iris-title", "Iris")
			assertTrue("the navigation bar is back", device.wait(Until.hasObject(tab("Browse")), TIMEOUT))
		}
	}

	@Test
	fun aMalformedLinkLeavesTheAppWhereItIs() {
		ActivityScenario.launch(GpuiActivity::class.java).use { scenario ->
			selectTab("Browse")
			awaitTitle("browse-title", "Browse")
			for (url in listOf("https://twitch.tv", "https://twitch.tv/%FF", "https://twitch.tv/videos/abc", "https://twitch.tv/a/b/c")) {
				open(url)
			}
			instrumentation.waitForIdleSync()
			assertEquals(Lifecycle.State.RESUMED, scenario.state)

			// A screen that a link had opened would be over the Following tab.
			selectTab("Settings")
			awaitTitle("settings-title", "Settings")
			device.pressBack()
			awaitTitle("iris-title", "Iris")
		}
	}

	private fun link(url: String) = Intent(Intent.ACTION_VIEW, Uri.parse(url))
		.addCategory(Intent.CATEGORY_BROWSABLE)
		.setPackage(instrumentation.targetContext.packageName)

	private fun open(url: String) = instrumentation.targetContext.startActivity(link(url).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))

	// The host makes the selected tab unclickable, as Compose does.
	private fun tab(name: String): BySelector = By.clickable(true).hasDescendant(By.text(name))

	private fun selectTab(name: String) {
		val item = device.wait(Until.findObject(tab(name)), TIMEOUT)
		checkNotNull(item) { "the navigation bar has a $name tab to select" }.click()
	}

	private fun awaitTitle(tag: String, title: String) {
		val shown = By.res(tag).hasDescendant(By.text(title))
		assertTrue("$title is shown", device.wait(Until.hasObject(shown), TIMEOUT))
	}

	private fun awaitGone(tag: String) = awaitGone(By.res(tag))

	private fun awaitGone(selector: BySelector) = assertTrue("$selector is gone", device.wait(Until.gone(selector), TIMEOUT))

	private companion object {
		const val TIMEOUT = 10_000L
	}
}
