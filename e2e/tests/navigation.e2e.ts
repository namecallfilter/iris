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
