import { test } from '@e2e-dev/mobile';
import { expect, type Locator } from 'e2e';

test('playback and chat settings outlast the app process', async ({ app, device, screen }) => {
  await device.installApp();
  await app.open();

  // A slider's title has the slider's label. APKSim gives a node its view's class as its role, which
  // for a slider is gpui's ContainerView, where accessibility services see a SeekBar.
  const chatWidth = device.locator('role=containerview label="Landscape chat width"');
  const fontSize = device.locator('role=containerview label="Font size"');
  // Android takes a tap on a list that is still coasting from a fling, or recoiling from its end,
  // as a grab of the list rather than a click, and the tree shows neither. A scroll of the screen
  // flings this short list into its end, so slow drags, which barely fling, bring a row up until
  // it is clear of the navigation bar below the list.
  const settings = screen.getByRole('list', { visible: true });
  const bringIntoView = async (target: Locator) => {
    const list = (await settings.boundingBox())!;
    const inList = async () => {
      const row = (await target.isVisible()) ? await target.boundingBox() : null;
      return row !== null && row.y + row.height <= list.y + list.height;
    };
    for (let drags = 0; drags < 5 && !(await inList()); drags += 1) {
      await screen.swipe({ from: { x: '50%', y: '70%' }, to: { x: '50%', y: '45%' }, duration: 2000 });
    }
    expect(await inList()).toBe(true);
  };
  const openSettings = async () => {
    await screen.getByText('Settings', { visible: true }).tap();
    await bringIntoView(chatWidth);
  };
  const unfoldChatText = async () => {
    const text = screen.getByText('Text');
    await bringIntoView(text);
    await text.tap();
    await bringIntoView(fontSize);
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
