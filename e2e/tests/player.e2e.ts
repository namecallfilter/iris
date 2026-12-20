import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { test, type Device } from '@e2e-dev/mobile';
import { expect } from 'e2e';

const app = 'io.github.namecallfilter.iris';

// agent-device refuses links on APKSim, whose activity manager still starts them.
async function openLink(device: Device, link: string) {
  const instance = device.unstable_raw.deviceId.match(/^apksim:(.+)$/)?.[1];
  if (!instance) return device.openLink(link, { app });
  const view = ['start', '-W', '-a', 'android.intent.action.VIEW', '-d', link, '-p', app];
  await promisify(execFile)('android', ['--no-metrics', 'apksim', '--', 'am', '--instance', instance, ...view], {
    env: { ...process.env, ANDROID_CLI_APKSIM: '1' },
  });
}

test('a video link opens the player over the tabs, and back leaves it in a bar until it is closed', async ({ app, device, screen }) => {
  await device.installApp();
  await app.open();
  const welcome = screen.getByText('Welcome to Iris');
  await expect(welcome).toBeVisible();

  // No video has this ID, so the player shows it as it is.
  await openLink(device, 'https://www.twitch.tv/videos/1');
  const title = screen.getByText('Video 1', { visible: true });
  const settingsTab = screen.getByText('Settings', { visible: true });
  await expect(title).toBeVisible();
  await expect(settingsTab).toBeHidden();

  await screen.getByLabel('Video quality').tap();
  await expect(screen.getByText('Auto', { visible: true })).toBeVisible();
  await screen.getByText('Audio only', { visible: true }).tap();
  // The sheet's rows slide out of view before the sheet is gone, and until then it takes Back.
  await expect(screen.getByLabel('Drag handle')).toHaveCount(0);
  await expect(screen.getByText('Audio only', { visible: true })).toBeVisible();

  await device.back();
  await expect(welcome).toBeVisible();
  await expect(settingsTab).toBeVisible();
  await title.tap();
  await expect(settingsTab).toBeHidden();
  await device.back();

  const close = screen.getByLabel('Close player');
  await close.tap();
  await expect(close).toBeHidden();
  await expect(title).toBeHidden();
  await expect(welcome).toBeVisible();
});
