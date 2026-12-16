package io.github.namecallfilter.iris

import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.Until
import io.github.namecallfilter.gpui.GpuiActivity
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class AppTest {
	@Test
	fun launchesIrisRootScreen() {
		ActivityScenario.launch(GpuiActivity::class.java).use {
			val device = UiDevice.getInstance(InstrumentationRegistry.getInstrumentation())
			val title = By.res("iris-title").hasDescendant(By.text("Iris"))
			assertTrue("Iris title is shown on launch", device.wait(Until.hasObject(title), 10_000))
		}
	}
}
