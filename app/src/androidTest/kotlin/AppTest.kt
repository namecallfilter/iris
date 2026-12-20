package io.github.namecallfilter.iris

import android.content.Intent
import android.graphics.Rect
import android.net.Uri
import android.os.SystemClock
import android.view.accessibility.AccessibilityNodeInfo
import androidx.core.view.WindowCompat
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.Direction
import androidx.test.uiautomator.StaleObjectException
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import androidx.test.uiautomator.Until
import com.google.android.apps.common.testing.accessibility.framework.AccessibilityCheckPreset
import com.google.android.apps.common.testing.accessibility.framework.AccessibilityCheckResult.AccessibilityCheckResultType
import com.google.android.apps.common.testing.accessibility.framework.Parameters
import com.google.android.apps.common.testing.accessibility.framework.uielement.AccessibilityHierarchyAndroid
import com.google.android.apps.common.testing.accessibility.framework.uielement.ViewHierarchyElement
import com.google.android.apps.common.testing.accessibility.framework.utils.contrast.BitmapImage
import io.github.namecallfilter.gpui.GpuiActivity
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.util.Locale
import java.util.regex.Pattern

// The tests share the app's process, which keeps its tabs when an activity finishes, so each ends with the app as it starts.
@RunWith(AndroidJUnit4::class)
class AppTest {
	private val instrumentation = InstrumentationRegistry.getInstrumentation()
	private val device = UiDevice.getInstance(instrumentation)

	@Test
	fun launchesIrisRootScreen() {
		ActivityScenario.launch(GpuiActivity::class.java).use {
			awaitTitle("welcome-title", "Welcome to Iris")
		}
	}

	@Test
	fun eachTabKeepsItsScreensAndBackGoesThroughThemToTheFirstTab() {
		ActivityScenario.launch(GpuiActivity::class.java).use {
			open("https://www.twitch.tv/Shroud")
			awaitTitle("channel-title", "Channel")

			selectTab("Browse")
			awaitTitle("browse-title", "Browse")
			awaitGone("channel-title")
			selectTab("Settings")
			awaitTitle("settings-title", "Settings")
			selectTab("Live")
			awaitTitle("channel-title", "Channel")

			selectTab("Settings")
			awaitTitle("settings-title", "Settings")
			device.pressBack()
			awaitTitle("channel-title", "Channel")
			device.pressBack()
			awaitTitle("welcome-title", "Welcome to Iris")
			awaitGone("channel-title")
		}
	}

	@Test
	fun theFollowingTabOffersToLogIn() {
		ActivityScenario.launch(GpuiActivity::class.java).use {
			for (leave in listOf({ device.pressBack() }, { click(backButton()) })) {
				click(By.clickable(true).hasDescendant(By.text("Log in with Twitch")))
				awaitTitle("login-title", "Sign in")
				awaitGone(tab("Browse"))
				leave()
				awaitTitle("welcome-title", "Welcome to Iris")
				awaitGone("login-title")
			}
			click(By.desc("Account"))
			awaitTitle("login-offer-title", "Welcome to Iris")
			awaitGone(tab("Browse"))
			click(By.text("Continue without an account"))
			awaitGone("login-offer-title")
			awaitTitle("welcome-title", "Welcome to Iris")
		}
	}

	@Test
	fun searchOpensOverBrowseAndRemembersWhatWasSearchedFor() {
		ActivityScenario.launch(GpuiActivity::class.java).use {
			selectTab("Browse")
			click(By.text("Search Twitch"))
			await(By.clazz("android.widget.EditText")).text = "chess"
			device.pressEnter()
			await(By.text(FakeTwitch.LIVE))
			await(By.text(FakeTwitch.FOUND_CATEGORY))
			click(backButton())
			awaitTitle("browse-title", "Browse")

			click(By.text("Search Twitch"))
			await(By.text("Recent searches"))
			await(By.text("chess"))
			click(By.text("Clear"))
			awaitGone(By.text("chess"))
			click(backButton())
			awaitTitle("browse-title", "Browse")
			selectTab("Live")
			awaitTitle("welcome-title", "Welcome to Iris")
		}
	}

	@Test
	fun browseListsTheCategoriesAndLiveChannelsAndACategoryItsLiveChannels() {
		ActivityScenario.launch(GpuiActivity::class.java).use {
			try {
				selectTab("Browse")
				awaitTitle("browse-title", "Browse")
				// The first tab lists a stream of the category too, until it is out of sight.
				awaitGone("welcome-title")
				click(By.text(FakeTwitch.CATEGORY))
				awaitTitle("category-title", FakeTwitch.CATEGORY)
				await(By.text(FakeTwitch.STREAM_TITLE))
				device.pressBack()
				awaitTitle("browse-title", "Browse")

				click(By.text("Live Channels"))
				await(By.text(FakeTwitch.STREAM_TITLE))
			} finally {
				if (device.hasObject(By.res("category-title"))) device.pressBack()
				if (device.hasObject(tab("Browse"))) selectTab("Browse")
				click(By.text("Categories"))
				await(By.text(FakeTwitch.CATEGORY))
				selectTab("Live")
			}
		}
	}

	@Test
	fun aChannelSaysWhetherItIsLiveAndListsItsPastBroadcasts() {
		ActivityScenario.launch(GpuiActivity::class.java).use {
			open("https://www.twitch.tv/${FakeTwitch.LIVE}")
			awaitTitle("channel-title", "Channel")
			await(By.text("Live now"))
			await(By.text(FakeTwitch.STREAM_TITLE))
			await(By.text(FakeTwitch.VIDEO_TITLE))
			device.pressBack()
			awaitTitle("welcome-title", "Welcome to Iris")

			open("https://www.twitch.tv/${FakeTwitch.OFFLINE}")
			awaitTitle("channel-title", "Channel")
			await(By.text("Offline"))
			await(By.text("No past broadcasts."))
			device.pressBack()
			awaitTitle("welcome-title", "Welcome to Iris")
		}
	}

	@Test
	fun aPastBroadcastOpensInThePlayerWithItsRecordedChat() {
		ActivityScenario.launch(GpuiActivity::class.java).use {
			open("https://www.twitch.tv/${FakeTwitch.LIVE}")
			click(By.text(FakeTwitch.VIDEO_TITLE))
			awaitTitle("vod-title", FakeTwitch.VIDEO_TITLE)
			awaitGone(tab("Browse"))
			await(By.res("chat").hasDescendant(By.textContains(FakeTwitch.COMMENT)))
			device.pressBack()
			closeMiniPlayer()
			awaitTitle("channel-title", "Channel")
			device.pressBack()
			awaitTitle("welcome-title", "Welcome to Iris")
		}
	}

	@Test
	fun backAtTheFirstTabLeavesTheApp() {
		ActivityScenario.launch(GpuiActivity::class.java).use {
			awaitTitle("welcome-title", "Welcome to Iris")
			device.pressBack()
			awaitGone("welcome-title")
		}
	}

	@Test
	fun aLinkThatStartsTheAppOpensItsVideoOverTheWholeWindow() {
		ActivityScenario.launch<GpuiActivity>(link("https://m.twitch.tv/videos/1?t=1h")).use {
			awaitTitle("vod-title", "Video 1")
			awaitGone(tab("Browse"))
			device.pressBack()
			awaitTitle("welcome-title", "Welcome to Iris")
			assertTrue("the navigation bar is back", device.wait(Until.hasObject(tab("Browse")), TIMEOUT))
			closeMiniPlayer()
		}
	}

	@Test
	fun thePlayersControlsToggleItsQualitySheetOffersAudioAloneAndItKeepsTheVideoOnItsSide() {
		ActivityScenario.launch<GpuiActivity>(link("https://m.twitch.tv/videos/1")).use {
			awaitTitle("vod-title", "Video 1")
			// The middle of the video has what keeps it from playing, so the tap is at its edge.
			val surface = await(By.res("player-surface")).visibleBounds
			device.click(surface.left + 8, surface.centerY())
			awaitGone("controls")
			device.click(surface.left + 8, surface.centerY())
			await(By.res("controls"))

			click(By.desc("Video quality"))
			await(By.res("quality-sheet"))
			click(By.text("Audio only"))
			awaitGone("quality-sheet")
			await(By.text("Audio only"))
			// The quality stays for the other tests' programs otherwise.
			click(By.desc("Video quality"))
			click(By.text("Auto"))
			awaitGone("quality-sheet")

			device.setOrientationLandscape()
			try {
				awaitTitle("vod-title", "Video 1")
				awaitGone(tab("Browse"))
			} finally {
				device.setOrientationNatural()
				device.unfreezeRotation()
			}
			awaitTitle("vod-title", "Video 1")
			click(By.desc("Minimize player"))
			closeMiniPlayer()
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
			awaitTitle("welcome-title", "Welcome to Iris")
		}
	}

	@Test
	fun theChosenThemeAppliesAtOnceOverTheSystemOne() {
		ActivityScenario.launch(GpuiActivity::class.java).use { scenario ->
			selectTab("Settings")
			for ((theme, hasDarkIcons) in listOf("Light" to true, "Dark" to false)) {
				click(By.text(theme))
				await(By.checked(true).hasDescendant(By.text(theme)))
				instrumentation.waitForIdleSync()
				scenario.onActivity {
					val bars = WindowCompat.getInsetsController(it.window, it.window.decorView)
					assertEquals("$theme has dark status bar icons", hasDarkIcons, bars.isAppearanceLightStatusBars)
				}
			}
			click(By.text("System"))
			await(By.checked(true).hasDescendant(By.text("System")))
			selectTab("Live")
		}
	}

	@Test
	fun theAdProxiesAreValidatedReorderedAndRemoved() {
		ActivityScenario.launch(GpuiActivity::class.java).use {
			selectTab("Settings")
			awaitTitle("settings-title", "Settings")
			scroll(Direction.DOWN)

			click(By.desc("Add proxy"))
			enterProxy("http://one.example:8080/path")
			await(By.text("Enter an HTTP proxy URL without a path."))
			enterProxy("http://one.example:8080")
			awaitGone(By.text("Save"))
			click(By.desc("Add proxy"))
			enterProxy("http://two.example:8080")
			awaitGone(By.text("Save"))
			scroll(Direction.DOWN)
			awaitProxies("one.example:8080", "two.example:8080")

			// The handle lifts its row as the finger goes down on it, so a swipe from it, with no long press as
			// `UiDevice.drag` makes, moves the row rather than scrolling the list.
			val delete = await(By.desc("Delete Fallback 1 proxy")).visibleBounds
			val handle = delete.right + (24 * instrumentation.targetContext.resources.displayMetrics.density).toInt()
			device.swipe(handle, delete.centerY(), handle, await(By.text("Main")).visibleBounds.top, 50)
			awaitProxies("two.example:8080", "one.example:8080")

			moveWithAccessibility("two.example:8080", "Move down")
			awaitProxies("one.example:8080", "two.example:8080")

			click(By.desc("Delete Main proxy"))
			awaitProxies("two.example:8080")
			click(By.desc("Delete Main proxy"))
			await(By.text("Add at least one HTTP proxy."))
			scroll(Direction.UP)
			selectTab("Live")
		}
	}

	@Test
	fun theHeaderIsBackAsSoonAsTheListScrollsUp() {
		ActivityScenario.launch(GpuiActivity::class.java).use {
			selectTab("Settings")
			val shown = awaitTitle("settings-title", "Settings").visibleBounds
			scroll(Direction.DOWN)
			awaitHeader("settings-title", shown, inSight = false)
			await(By.scrollable(true)).scroll(Direction.UP, 0.5f)
			awaitHeader("settings-title", shown, inSight = true)
			awaitGone(By.text("Account"))
			scroll(Direction.UP)
			selectTab("Live")
		}
	}

	@Test
	fun theHeaderIsBackWhenTheAppTakesTheListToItsTop() {
		ActivityScenario.launch(GpuiActivity::class.java).use {
			// So that the list is longer than the screen even if nothing loads.
			device.setOrientationLandscape()
			try {
				selectTab("Browse")
				val shown = awaitTitle("browse-title", "Browse").visibleBounds
				for ((order, next) in listOf("Recommended For You" to "Viewers: High to Low", "Viewers: High to Low" to "Recommended For You")) {
					await(By.scrollable(true)).scroll(Direction.DOWN, 0.4f)
					awaitHeader("browse-title", shown, inSight = false)
					click(By.text(order))
					click(By.text(next))
					awaitHeader("browse-title", shown, inSight = true)
				}
				selectTab("Live")
			} finally {
				device.setOrientationNatural()
				device.unfreezeRotation()
			}
		}
	}

	@Test
	@EmulatorOnly
	fun everyScreenPassesTheAccessibilityChecksInTheLightTheme() = assertScreensAccessible("Light", 1f)

	@Test
	@EmulatorOnly
	fun everyScreenPassesTheAccessibilityChecksInTheDarkThemeWithTextTwiceItsSize() = assertScreensAccessible("Dark", 2f)

	private fun assertScreensAccessible(theme: String, fontScale: Float) {
		val problems = mutableListOf<String>()
		fun check(screen: String) {
			problems += accessibilityProblems().map { "$screen: $it" }
		}
		setFontScale(fontScale)
		try {
			ActivityScenario.launch(GpuiActivity::class.java).use {
				selectTab("Settings")
				click(By.text(theme))
				await(By.checked(true).hasDescendant(By.text(theme)))
				check("Settings")
				scroll(Direction.DOWN)
				check("Settings, at its end")
				scroll(Direction.UP)

				selectTab("Live")
				awaitTitle("welcome-title", "Welcome to Iris")
				check("Live")
				click(By.desc("Account"))
				awaitTitle("login-offer-title", "Welcome to Iris")
				check("Login offer")
				click(By.text("Continue without an account"))
				awaitGone("login-offer-title")
				click(By.clickable(true).hasDescendant(By.text("Log in with Twitch")))
				awaitTitle("login-title", "Sign in")
				check("Sign in")
				click(backButton())

				selectTab("Browse")
				awaitTitle("browse-title", "Browse")
				check("Browse")
				click(By.text("Search Twitch"))
				await(By.clazz("android.widget.EditText"))
				check("Search")
				click(backButton())
				awaitTitle("browse-title", "Browse")
				selectTab("Live")
			}
			ActivityScenario.launch<GpuiActivity>(link("https://m.twitch.tv/videos/1")).use {
				awaitTitle("vod-title", "Video 1")
				await(By.res("controls"))
				check("Player")
				click(By.desc("Video quality"))
				await(By.res("quality-sheet"))
				check("Quality sheet")
				click(By.text("Auto"))
				awaitGone("quality-sheet")
				click(By.desc("Minimize player"))
				await(By.res("mini-player"))
				check("Mini-player")
				closeMiniPlayer()
			}
		} finally {
			setFontScale(1f)
			ActivityScenario.launch(GpuiActivity::class.java).use {
				selectTab("Settings")
				click(By.text("System"))
				await(By.checked(true).hasDescendant(By.text("System")))
				selectTab("Live")
			}
		}
		assertEquals("accessibility problems", "", problems.joinToString("\n"))
	}

	/** What Android's Accessibility Test Framework finds wrong with the app's window as accessibility services see it. */
	private fun accessibilityProblems(): List<String> {
		device.waitForIdle()
		val automation = instrumentation.uiAutomation
		val root = checkNotNull(automation.rootInActiveWindow) { "a window is active" }
		val hierarchy = AccessibilityHierarchyAndroid.newBuilder(root, instrumentation.targetContext).build()
		val parameters = Parameters().apply { putScreenCapture(BitmapImage(automation.takeScreenshot())) }
		val checks = AccessibilityCheckPreset.getAccessibilityHierarchyChecksForPreset(AccessibilityCheckPreset.LATEST)
		return checks.flatMap { it.runCheckOnHierarchy(hierarchy, null, parameters) }
			.filter { it.type == AccessibilityCheckResultType.ERROR }
			.map { "${it.sourceCheckClass.simpleName} on ${describe(it.element)}: ${it.getMessage(Locale.ENGLISH)}" }
	}

	private fun describe(element: ViewHierarchyElement?) = element?.let {
		"${it.className} \"${it.text ?: it.contentDescription ?: ""}\" at ${it.boundsInScreen}"
	} ?: "the window"

	private fun setFontScale(scale: Float) {
		instrumentation.uiAutomation.executeShellCommand("settings put system font_scale $scale").close()
		device.waitForIdle()
	}

	private fun closeMiniPlayer() {
		click(By.desc("Close player"))
		awaitGone("mini-player")
	}

	// `scrollUntil` would stop as soon as a part of the last section shows, since UiAutomator takes that for the end.
	private fun scroll(direction: Direction) = repeat(3) { await(By.scrollable(true)).scroll(direction, 1f) }

	private fun enterProxy(url: String) {
		await(By.clazz("android.widget.EditText")).text = url
		click(By.text("Save"))
	}

	/** The addresses in the list of proxies, from the top. */
	private fun proxies() = device.findObjects(By.text(Pattern.compile("\\w+\\.example:8080")))
		.map { it.visibleBounds.top to it.text }
		.sortedBy { it.first }
		.map { it.second }

	private fun awaitProxies(vararg addresses: String) =
		awaitThat("the proxies are ${addresses.toList()}") { proxies() == addresses.toList() }

	/** Moves the proxy at `address` with the action labelled `move` of the view around it that accessibility services are offered it on. */
	private fun moveWithAccessibility(address: String, move: String) {
		device.waitForIdle()
		val root = checkNotNull(instrumentation.uiAutomation.rootInActiveWindow) { "a window is active" }
		val shown = checkNotNull(saying(root, address)) { "$address is shown" }
		val (view, action) = checkNotNull(
			generateSequence(shown, AccessibilityNodeInfo::getParent)
				.firstNotNullOfOrNull { view -> view.actionList.firstOrNull { it.label == move }?.let { view to it } },
		) { "accessibility services are offered to $move $address" }
		assertTrue("$move $address", view.performAction(action.id))
	}

	// `findAccessibilityNodeInfosByText` finds only views that match `View.findViewsWithText`, which the host's do not.
	private fun saying(node: AccessibilityNodeInfo, text: String): AccessibilityNodeInfo? =
		if (node.text?.toString() == text) node else (0 until node.childCount).firstNotNullOfOrNull { node.getChild(it)?.let { saying(it, text) } }

	private fun link(url: String) = Intent(Intent.ACTION_VIEW, Uri.parse(url))
		.addCategory(Intent.CATEGORY_BROWSABLE)
		.setPackage(instrumentation.targetContext.packageName)

	private fun open(url: String) = instrumentation.targetContext.startActivity(link(url).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))

	// The system's navigation bar has a button labelled "Back" too, under three-button navigation.
	private fun backButton(): BySelector = By.pkg(instrumentation.targetContext.packageName).desc("Back")

	// The host makes the selected tab unclickable, as Compose does.
	private fun tab(name: String): BySelector = By.clickable(true).hasDescendant(By.text(name))

	private fun selectTab(name: String) = click(tab(name))

	// The host can replace a view between its being found and clicked while the screen settles.
	private fun click(selector: BySelector) {
		val deadline = SystemClock.uptimeMillis() + TIMEOUT
		while (true) {
			try {
				return await(selector).click()
			} catch (stale: StaleObjectException) {
				if (SystemClock.uptimeMillis() > deadline) throw stale
			}
		}
	}

	private fun await(selector: BySelector): UiObject2 =
		checkNotNull(device.wait(Until.findObject(selector), TIMEOUT)) { "$selector is shown" }

	private fun awaitTitle(tag: String, title: String) = await(By.res(tag).hasDescendant(By.text(title)))

	// The last move of a swipe can be a few pixels back, and the header goes with it, so it need not be just where it was `shown`.
	private fun awaitHeader(tag: String, shown: Rect, inSight: Boolean) = awaitThat("$tag is ${if (inSight) "in" else "out of"} sight") {
		(device.findObject(By.res(tag))?.visibleBounds?.bottom ?: 0) > shown.centerY() == inSight
	}

	// The host can replace a view between its being found and read while the screen settles, which would otherwise end `UiDevice.wait`.
	private fun awaitThat(message: String, condition: () -> Boolean) = assertTrue(
		message,
		device.wait({ try { condition() } catch (stale: StaleObjectException) { false } }, TIMEOUT),
	)

	private fun awaitGone(tag: String) = awaitGone(By.res(tag))

	private fun awaitGone(selector: BySelector) = assertTrue("$selector is gone", device.wait(Until.gone(selector), TIMEOUT))

	private companion object {
		const val TIMEOUT = 10_000L
	}
}
