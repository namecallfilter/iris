import { test } from '@e2e-dev/mobile';
import { expect } from 'e2e';

test('back goes from another tab to the first one, then leaves the app', async ({ app, device, screen }) => {
  await device.installApp();
  await app.open();

  const welcome = screen.getByText('Welcome to Iris');
  await expect(welcome).toBeVisible();
  // The title of a tab's hidden screen says the same as the tab.
  await screen.getByText('Settings', { visible: true }).tap();
  await expect(screen.getByText('Appearance')).toBeVisible();
  await expect(welcome).toBeHidden();

  await device.back();
  await expect(welcome).toBeVisible();
  await device.back();
  const hasLeft = () => device.foregroundApp().then(() => false, () => true);
  await expect.poll(hasLeft).toBe(true);
});

test('Browse and the login open from the Following tab, and back returns to it', async ({ app, device, screen }) => {
  await device.installApp();
  await app.open();

  const welcome = screen.getByText('Welcome to Iris');
  const browseTab = screen.getByText('Browse', { visible: true });
  const settingsTab = screen.getByText('Settings', { visible: true });
  await expect(welcome).toBeVisible();
  await browseTab.tap();
  await expect(screen.getByText('Search Twitch')).toBeVisible();
  await expect(welcome).toBeHidden();
  await expect(settingsTab).toBeVisible();
  await device.back();
  await expect(welcome).toBeVisible();

  await screen.getByText('Log in with Twitch').tap();
  await expect(screen.getByText('Sign in')).toBeVisible();
  await expect(welcome).toBeHidden();
  await expect(settingsTab).toBeHidden();
  await device.back();
  await expect(welcome).toBeVisible();
  await expect(settingsTab).toBeVisible();

  await settingsTab.tap();
  await screen.getByText('Sign in to Twitch').tap();
  await expect(browseTab).toBeHidden();
  await screen.getByLabel('Back').tap();
  await expect(screen.getByText('Appearance')).toBeVisible();
  await expect(browseTab).toBeVisible();
});
