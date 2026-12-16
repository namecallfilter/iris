import { test } from '@e2e-dev/mobile';
import { expect } from 'e2e';

test('back goes from another tab to the first one, then leaves the app', async ({ app, device }) => {
  await device.installApp();
  await app.open();

  // DroidSim gives the engine no text or test tags of the app's views: https://github.com/namecallfilter/gpui-native/issues/633
  const followingTitle = device.locator('role=textnodeview').first();
  const settingsIcon = device.locator('role=svgnodeview').last();
  await expect(followingTitle).toBeVisible();
  await settingsIcon.tap();
  await expect(followingTitle).toBeHidden();

  await device.back();
  await expect(followingTitle).toBeVisible();
  await device.back();
  const hasLeft = () => device.foregroundApp().then(() => false, () => true);
  await expect.poll(hasLeft).toBe(true);
});

test('Browse and the login open from the Following tab, and back returns to it', async ({ app, device, screen }) => {
  await device.installApp();
  await app.open();

  const followingTitle = device.locator('role=textnodeview').first();
  const icons = device.locator('role=svgnodeview');
  const settingsIcon = icons.last();
  await expect(followingTitle).toBeVisible();
  // Browse is hidden with as many icons as it has loaded, so its tab is counted from the last icon.
  await expect(screen.getByLabel('Loading')).toHaveCount(0);
  await icons.nth((await icons.count()) - 2).tap();
  await expect(followingTitle).toBeHidden();
  await expect(settingsIcon).toBeVisible();
  await device.back();
  await expect(followingTitle).toBeVisible();

  const loginIcon = icons.first();
  await loginIcon.tap();
  await expect(followingTitle).toBeHidden();
  await expect(settingsIcon).toBeHidden();
  await device.back();
  await expect(followingTitle).toBeVisible();
  await expect(settingsIcon).toBeVisible();
});
