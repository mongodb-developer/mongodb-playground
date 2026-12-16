import { randomUUID } from 'node:crypto';
import { expect, test, type Page } from '@playwright/test';

// Session expiry, exercised in seconds instead of minutes. The server needs short clocks, and this file the same numbers:
//
//   COMPASS_EXPIRY_TEST=1 FEATURE_COMPASS=1 COMPASS_IDLE_SECS=15 COMPASS_GRACE_SECS=10 \
//     scripts/e2e.sh compass-expiry.spec.ts --project=desktop
//
// Skipped otherwise (the normal suite uses the real 5 minute and 2 minute clocks).
const on = process.env.COMPASS_EXPIRY_TEST === '1';
const idle = Number(process.env.COMPASS_IDLE_SECS ?? 0);
const grace = Number(process.env.COMPASS_GRACE_SECS ?? 0);

test.describe('MongoDB Compass Online session expiry', () => {
  test.skip(!on || idle < 5 || grace < 8, 'set COMPASS_EXPIRY_TEST=1 COMPASS_IDLE_SECS=15 COMPASS_GRACE_SECS=10 (the server needs the same values)');

  /** A page that starts with a given sandbox token and Compass already on the database's collections. */
  async function openSandbox(ctxPage: Page, token: string) {
    await ctxPage.addInitScript((t) => {
      sessionStorage.setItem('compass-sandbox-session', t);
      sessionStorage.setItem('compass-sandbox-route', '/explorer/playground-sandbox/playground');
    }, token);
    await ctxPage.goto('/compass');
    return ctxPage.getByTestId('compass-ui');
  }

  async function createCollection(page: Page, name: string) {
    const ui = page.getByTestId('compass-ui');
    await ui.getByRole('button', { name: 'Create collection' }).last().click({ timeout: 30000 });
    await page.getByRole('dialog').getByRole('textbox').first().fill(name);
    await page.getByRole('dialog').getByRole('button', { name: 'Create Collection' }).click();
    await expect(ui.getByText('This collection has no data')).toBeVisible({ timeout: 30000 });
  }

  test('an idle session ends, the timer says so, and the sandbox is gone', async ({ page }) => {
    const token = randomUUID();
    const ui = await openSandbox(page, token);
    await createCollection(page, 'people');
    // do nothing: Compass's own heartbeats do not count, so after the idle limit the proxy ends the session
    await expect(page.getByTestId('compass-timer')).toContainText('Session ended', { timeout: (idle + 20) * 1000 });
    await expect(page.getByTestId('compass-timer')).toContainText('idle');
    // the same token now finds no session: a fresh, empty sandbox
    await page.reload();
    await expect(ui.getByText('Collection name')).toBeVisible({ timeout: 30000 });
    await expect(ui.getByText('people', { exact: true })).toHaveCount(0);
    await expect(page.getByTestId('compass-timer')).toContainText(/Ends in (29|30):/);
  });

  test('a closed tab keeps its sandbox only for the grace period', async ({ browser }) => {
    const context = await browser.newContext();
    const token = randomUUID();
    // first tab: make something, then close it
    const first = await context.newPage();
    await openSandbox(first, token);
    await createCollection(first, 'people');
    await first.close();
    // coming back within the grace period finds it
    const second = await context.newPage();
    const ui2 = await openSandbox(second, token);
    await expect(ui2.getByText('people', { exact: true }).first()).toBeVisible({ timeout: 30000 });
    await second.close();
    // after the grace period the sandbox has been dropped
    await new Promise((resolve) => setTimeout(resolve, (grace + 3) * 1000));
    const third = await context.newPage();
    const ui3 = await openSandbox(third, token);
    await expect(ui3.getByText('Collection name')).toBeVisible({ timeout: 30000 });
    await expect(ui3.getByText('people', { exact: true })).toHaveCount(0);
    await context.close();
  });
});
