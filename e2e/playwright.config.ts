import { defineConfig, devices } from '@playwright/test';
import { existsSync } from 'node:fs';
import { resolve } from 'node:path';

const port = Number(process.env.YAV_E2E_PORT ?? 3037);
const baseURL = process.env.YAV_E2E_BASE_URL ?? `http://127.0.0.1:${port}`;
const binName = process.platform === 'win32' ? 'yav-dashboard-example.exe' : 'yav-dashboard-example';
const builtBin = resolve(__dirname, `../examples/dashboard/target/debug/${binName}`);
const serverCommand = existsSync(builtBin)
  ? `"${builtBin}"`
  : `cargo run --manifest-path ../examples/dashboard/Cargo.toml --offline`;

export default defineConfig({
  testDir: './tests',
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? [['list'], ['html', { open: 'never' }]] : 'list',
  use: {
    baseURL,
    trace: 'on-first-retry',
    screenshot: 'only-on-failure',
    ...(process.env.YAV_PW_EXECUTABLE_PATH
      ? { launchOptions: { executablePath: process.env.YAV_PW_EXECUTABLE_PATH } }
      : {}),
  },
  projects: [
    {
      name: 'chromium',
      use: { ...devices['Desktop Chrome'] },
    },
  ],
  webServer: process.env.YAV_E2E_BASE_URL
    ? undefined
    : {
        command: serverCommand,
        url: `${baseURL}/healthz`,
        timeout: 180_000,
        reuseExistingServer: !process.env.CI,
        env: {
          PORT: String(port),
          HOST: '127.0.0.1',
          RUST_LOG: 'warn',
        },
      },
});
