import { test } from '@e2e-dev/mobile';
import { expect } from 'e2e';

test('a setting outlasts the app process', async ({ app, device, screen }) => {
  await device.installApp();
  await app.open();

  // DroidSim gives the engine no text or test tags of the app's views: https://github.com/namecallfilter/gpui-native/issues/633
  const settingsIcon = device.locator('role=svgnodeview').last();
  const slider = screen.getByLabel('Landscape chat width');
  const value = device.locator('role=textnodeview').nth(10);
  const valueWidth = async () => (await value.boundingBox())!.width;
  const openSlider = async () => {
    await settingsIcon.tap();
    await screen.scrollTo('bottom');
    await expect(slider).toBeVisible();
  };

  await openSlider();
  const widthOfDefault = await valueWidth();
  const { width, height } = (await slider.boundingBox())!;
  await slider.tap({ position: { x: width * 0.9, y: height / 2 } });
  await expect.poll(valueWidth).toBeLessThan(widthOfDefault);
  const widthOfPercentage = await valueWidth();

  await app.restart();
  await openSlider();
  await expect.poll(valueWidth).toBe(widthOfPercentage);
});
