import { test } from '@e2e-dev/mobile';

test('renders Iris title visually', async ({ agent, app, device }) => {
  await device.installApp();
  await app.open();
  await agent.assert('the screen displays the text "Iris"');
});
