import { execFile } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { createRequire } from 'node:module';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';
import type { E2EConfig } from 'e2e';
import { acp } from '@e2e-dev/acp';
import { mobile, type DeviceProvider } from '@e2e-dev/mobile';
import { ensureDaemon } from 'agent-device';

const execFileAsync = promisify(execFile);
const require = createRequire(import.meta.url);

// Mirrors @e2e-dev/acp's codex() isolation while pinning model_reasoning_effort = "high".
const CODEX_FEATURES_OFF = [
  'apps',
  'browser_use',
  'browser_use_external',
  'computer_use',
  'goals',
  'image_generation',
  'multi_agent',
  'multi_agent_v2',
  'plugins',
  'shell_snapshot',
  'shell_snapshot_v2',
  'shell_tool',
  'skill_search',
  'tool_suggest',
  'unified_exec',
  'view_image',
];

function codexAstraHigh() {
  const pkgPath = require.resolve('@agentclientprotocol/codex-acp/package.json');
  const pkg = require(pkgPath) as { bin?: string | Record<string, string> };
  const relBin = typeof pkg.bin === 'string' ? pkg.bin : pkg.bin?.['codex-acp'];
  if (!relBin) throw new Error('Could not resolve @agentclientprotocol/codex-acp binary');
  const bin = join(pkgPath, '..', relBin);
  const codexConfig = JSON.stringify({
    model_reasoning_effort: 'high',
    web_search: 'disabled',
    features: Object.fromEntries(CODEX_FEATURES_OFF.map((f) => [f, false])),
  });
  return acp({
    name: 'codex-astra-high',
    command: process.execPath,
    args: [bin],
    model: 'gpt-6.3-astra',
    mode: 'read-only',
    env: {
      CODEX_CONFIG: codexConfig,
    },
  });
}

function apksimProvider(prefix = 'iris'): DeviceProvider {
  const stateDir = join(homedir(), '.agent-device');
  return {
    name: 'apksim',
    async acquire(request) {
      await ensureDaemon({ stateDir });
      const runTag = request.runId.replace(/[^a-zA-Z0-9]/g, '').slice(-8) || 'run';
      const instance = `${prefix}-${runTag}-${request.slot}`;
      return {
        id: instance,
        deviceId: `apksim:${instance}`,
        client: { stateDir },
      };
    },
    async release(lease) {
      await execFileAsync('android', ['--no-metrics', 'apksim', '--', 'reset', lease.id], {
        env: { ...process.env, ANDROID_CLI_APKSIM: '1' },
      }).catch(() => undefined);
    },
  };
}

// Each worker loads this file again, so the run's first load names the session for all of them.
const session = (process.env.IRIS_E2E_SESSION ??= `iris-${randomUUID()}`);

const android = mobile({
  platform: 'android',
  device: process.env.E2E_DEVICE || apksimProvider(),
  session,
});

export default {
  targets: [
    {
      name: 'android',
      engine: android,
      app: {
        bundleId: 'io.github.namecallfilter.iris',
        appPath: '../app/build/outputs/apk/debug/app-debug.apk',
      },
    },
  ],
  workers: 1,
  agents: {
    default: {
      executor: codexAstraHigh(),
    },
  },
} satisfies E2EConfig;
