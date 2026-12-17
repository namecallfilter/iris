import { test } from '@e2e-dev/mobile';
import { expect, type Locator } from 'e2e';

test('playback and chat settings outlast the app process', async ({ app, device, screen }) => {
  await device.installApp();
  await app.open();

  // The first match of a slider's label is its title.
  const chatWidth = screen.getByLabel('Landscape chat width').last();
  const fontSize = screen.getByLabel('Font size').last();
  const openSettings = async () => {
    await screen.getByText('Settings', { visible: true }).tap();
    await screen.scrollUntilVisible(chatWidth);
  };
  const unfoldChatText = async () => {
    const text = screen.getByText('Text');
    await screen.scrollUntilVisible(text);
    await text.tap();
    await screen.scrollUntilVisible(fontSize);
  };
  const tapNearEnd = async (slider: Locator) => {
    const { width, height } = (await slider.boundingBox())!;
    await slider.tap({ position: { x: width * 0.9, y: height / 2 } });
  };

  await openSettings();
  await expect(screen.getByText('Default')).toBeVisible();
  await tapNearEnd(chatWidth);
  await expect(screen.getByText('55%')).toBeVisible();
  await unfoldChatText();
  await tapNearEnd(fontSize);
  await expect(screen.getByText('23')).toBeVisible();

  await app.restart();
  await openSettings();
  await expect(screen.getByText('55%')).toBeVisible();
  await unfoldChatText();
  await expect(screen.getByText('23')).toBeVisible();
});
