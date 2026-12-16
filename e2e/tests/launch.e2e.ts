import { test } from '@e2e-dev/mobile';
import { expect } from 'e2e';

test('launches Iris root screen', async ({ app, device, screen }) => {
  await device.installApp();
  await app.open();
  await expect(screen.getByTestId('android:id/content')).toBeVisible();
});
