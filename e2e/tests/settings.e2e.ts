import { test } from '@e2e-dev/mobile';
import { expect } from 'e2e';

test('a setting outlasts the app process', async ({ app, device, screen }) => {
  await device.installApp();
  await app.open();

  // The first match is the slider's title.
  const slider = screen.getByLabel('Landscape chat width').last();
  const openSlider = async () => {
    await screen.getByText('Settings', { visible: true }).tap();
    await screen.scrollTo('bottom');
    await expect(slider).toBeVisible();
  };

  await openSlider();
  await expect(screen.getByText('Default')).toBeVisible();
  const { width, height } = (await slider.boundingBox())!;
  await slider.tap({ position: { x: width * 0.9, y: height / 2 } });
  await expect(screen.getByText('55%')).toBeVisible();

  await app.restart();
  await openSlider();
  await expect(screen.getByText('55%')).toBeVisible();
});
