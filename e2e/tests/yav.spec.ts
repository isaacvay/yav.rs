import { expect, test } from '@playwright/test';

test.describe('Yav.rs Dashboard E2E', () => {
  test('serves SSR home page with security headers and zero console errors', async ({ page }) => {
    const errors: string[] = [];
    page.on('console', (msg) => {
      if (msg.type() === 'error') {
        errors.push(msg.text());
      }
    });
    page.on('pageerror', (err) => errors.push(err.message));

    const resp = await page.goto('/');
    expect(resp).not.toBeNull();
    expect(resp!.status()).toBe(200);

    const headers = resp!.headers();
    expect(headers['content-type']).toContain('text/html');
    expect(headers['x-content-type-options']).toBe('nosniff');
    expect(headers['content-security-policy']).toBeTruthy();

    await expect(page.locator('body')).not.toBeEmpty();
    expect(errors).toEqual([]);
  });

  test('healthz and readyz endpoints respond OK', async ({ request }) => {
    const health = await request.get('/healthz');
    expect(health.status()).toBe(200);
    const ready = await request.get('/readyz');
    expect(ready.status()).toBe(200);
  });

  test('returns 404 HTML page for unknown route', async ({ page }) => {
    const resp = await page.goto('/does-not-exist-e2e');
    expect(resp).not.toBeNull();
    expect(resp!.status()).toBe(404);
    await expect(page.locator('body')).not.toBeEmpty();
  });

  test('blocks XSS script injection via query string', async ({ page }) => {
    let dialogTriggered = false;
    page.on('dialog', () => {
      dialogTriggered = true;
    });
    await page.goto('/?q=%3Cscript%3Ealert(1)%3C/script%3E');
    await page.waitForTimeout(150);
    expect(dialogTriggered).toBe(false);
  });

  test('rejects unauthenticated state-changing POST without CSRF token', async ({ request }) => {
    const resp = await request.post('/settings', {
      form: { site_name: 'Hijack' },
    });
    expect([403, 404, 405]).toContain(resp.status());
  });

  test('navigates dashboard routes cleanly without external CDN errors', async ({ page }) => {
    const cspErrors: string[] = [];
    page.on('console', (msg) => {
      if (msg.type() === 'error' && msg.text().toLowerCase().includes('content security policy')) {
        cspErrors.push(msg.text());
      }
    });
    for (const route of ['/components', '/icons', '/projects', '/settings']) {
      const resp = await page.goto(route);
      expect(resp).not.toBeNull();
      expect(resp!.status()).toBe(200);
      await expect(page.locator('body')).not.toBeEmpty();
    }
    expect(cspErrors).toEqual([]);
  });
});
