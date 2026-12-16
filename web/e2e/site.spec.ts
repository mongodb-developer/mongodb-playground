import { expect, test } from '@playwright/test';

test('the left nav reaches every page and the head follows', async ({ page }) => {
  await page.goto('/');
  const nav = page.getByRole('navigation', { name: 'Site' });
  const pages: [string, string, RegExp][] = [
    ['Quickstart', '/docs/quickstart', /Quickstart/],
    ['REST API', '/docs/api', /REST API/],
    ['MCP server', '/docs/mcp', /MCP Server/],
    ['Run it yourself', '/docs/run-it-yourself', /Run MongoDB Playground/],
    ['About', '/about', /About MongoDB Playground/],
  ];
  for (const [label, path, title] of pages) {
    await nav.getByRole('link', { name: label }).click();
    await expect(page).toHaveURL(new RegExp(`${path}$`));
    await expect(page).toHaveTitle(title);
    await expect(page.locator('h1')).toBeVisible();
  }
  await nav.getByRole('link', { name: 'Playground' }).click();
  await expect(page).toHaveTitle(/Online MongoDB Playground/);
});

test('About says which Atlas cluster tier it runs on', async ({ page }) => {
  await page.goto('/about');
  await expect(page.getByRole('heading', { name: /runs on a MongoDB Atlas M\d+ cluster/i })).toBeVisible();
});

test('every "free Atlas cluster" link carries UTM parameters', async ({ page }) => {
  await page.goto('/');
  const links = page.locator('a[href*="atlas/register"]');
  await expect(links.first()).toBeVisible();
  const hrefs = await links.evaluateAll((els) => els.map((e) => (e as HTMLAnchorElement).href));
  expect(hrefs.length).toBeGreaterThanOrEqual(3); // header, sidebar, footer
  for (const href of hrefs) {
    const u = new URL(href);
    expect(u.search).toContain(
      'utm_campaign=devrel&utm_source=third-party-content&utm_medium=cta&utm_content=mongodb-playground&utm_term=diana.esteves',
    );
  }
});

test('every link back to mongodb.com carries the UTM parameters, on every page', async ({ page }) => {
  for (const path of ['/', '/about', '/docs/quickstart', '/docs/api', '/docs/mcp', '/docs/run-it-yourself']) {
    await page.goto(path);
    const hrefs = await page.locator('a[href]').evaluateAll((els) => els.map((e) => (e as HTMLAnchorElement).href));
    for (const href of hrefs) {
      const host = new URL(href).hostname;
      if (host === 'mongodb.com' || host.endsWith('.mongodb.com')) {
        expect(href, `${path} -> ${href}`).toContain('utm_campaign=devrel&utm_source=third-party-content');
      }
    }
  }
});

test('the API and MCP pages show how to connect', async ({ page }) => {
  await page.goto('/docs/mcp');
  await expect(page.getByText('claude mcp add --transport http mongodb-playground')).toBeVisible();
  await expect(page.getByText('export_playground')).toBeVisible(); // tool list comes from the live server
  await page.goto('/docs/api');
  await expect(page.getByText('/api/v1/run').first()).toBeVisible();
  await expect(page.locator('table')).toContainText('/api/v1/export');
});

test('the run-it-yourself page lists local, free and ephemeral Atlas options', async ({ page }) => {
  await page.goto('/docs/run-it-yourself');
  for (const t of [/Which one should I use/, /Run locally with the Atlas CLI/, /Free-forever Atlas cluster/, /Ephemeral Atlas cluster/, /Docker Compose/]) {
    await expect(page.getByRole('heading', { name: t })).toBeVisible();
  }
});

test('search engines get what they need', async ({ page, request }) => {
  await page.goto('/');
  await expect(page.locator('meta[name="description"]')).toHaveAttribute('content', /online MongoDB playground/i);
  await expect(page.locator('meta[name="keywords"]')).toHaveAttribute('content', /online mongodb playground.*mongodb playground/i);
  await expect(page.locator('link[rel="canonical"]')).toHaveAttribute('href', 'https://mongoplayground.com/');
  // The home page carries a WebApplication and a FAQPage block.
  const blocks = await page.locator('script[type="application/ld+json"]').allTextContents();
  expect(blocks.map((b) => JSON.parse(b)['@type']).sort()).toEqual(['FAQPage', 'WebApplication']);
  // Crawlers that do not run JavaScript get each page's own text, title and structured data in the HTML.
  const about = await (await request.get('/about')).text();
  expect(about).toContain('<h1>About MongoDB Playground</h1>');
  expect(about).toContain('"@type":"AboutPage"');
  await expect(page.locator('meta[property="og:image"]')).toHaveAttribute('content', 'https://mongoplayground.com/og.png');
  const png = await request.get('/og.png');
  expect(png.headers()['content-type']).toContain('image/png');
  const robots = await request.get('/robots.txt');
  expect(await robots.text()).toContain('Sitemap: https://mongoplayground.com/sitemap.xml');
  const sitemap = await request.get('/sitemap.xml');
  expect(await sitemap.text()).toContain('/docs/mcp');
});

test('unknown pages say so', async ({ page }) => {
  const res = await page.goto('/no/such/page');
  // A real 404, not a 200: made-up URLs must not look like pages of the site to a search engine.
  expect(res?.status()).toBe(404);
  await expect(page.getByRole('heading', { name: 'Page not found' })).toBeVisible();
});

test('About links to the GitHub repository', async ({ page }) => {
  await page.goto('/about');
  const link = page.getByRole('link', { name: /github\.com\/mongodb-developer\/mongodb-playground/ });
  await expect(link).toHaveAttribute('href', 'https://github.com/mongodb-developer/mongodb-playground/tree/main');
});

test('"Which one should I use?" links jump to their option, and links read as words, not URLs', async ({ page }) => {
  await page.goto('/docs/run-it-yourself');
  await page.getByRole('heading', { name: 'Which one should I use?' }).waitFor();

  // Each entry scrolls its option into view and puts the fragment in the address.
  await page.locator('.choose a', { hasText: 'Free-forever Atlas cluster' }).click();
  await expect(page).toHaveURL(/#atlas-free$/);
  await expect(page.locator('#atlas-free')).toBeInViewport();

  // A direct link with a fragment lands there too.
  await page.goto('/docs/run-it-yourself#docker');
  await expect(page.locator('#docker')).toBeInViewport();

  // No link is shown as a bare URL; the Atlas sign-up step reads as its label.
  const texts = await page.locator('.page a').allTextContents();
  expect(texts.filter((t) => /^\s*(https?:\/\/|www\.)/.test(t))).toEqual([]);
  await expect(page.locator('#atlas-free a', { hasText: 'Register for Atlas' })).toBeVisible();
});

test('MongoDB Compass Online page follows the FEATURE_COMPASS flag and says it is a limited version', async ({ page, request }) => {
  const limits = await (await request.get('/api/v1/limits')).json();
  const on = limits.features?.compass === true;
  const nav = page.getByRole('navigation', { name: 'Site' });
  await page.goto('/');
  if (!on) {
    await expect(nav.getByRole('link', { name: /Compass/ })).toHaveCount(0);
    const res = await page.goto('/compass');
    expect(res?.status()).toBe(404); // not a page of the site while the flag is off
    await expect(page.getByRole('heading', { name: 'Page not found' })).toBeVisible();
    // the proxy endpoint does not exist either
    expect((await request.get('/api/v1/compass/ws')).status()).toBe(404);
    return;
  }
  // a real page while the flag is on (the server's list of known pages includes it), also on a direct load or a refresh
  expect((await request.get('/compass')).status()).toBe(200);
  await nav.getByRole('link', { name: /Compass/ }).click();
  await expect(page).toHaveURL(/\/compass$/);
  await expect(page).toHaveTitle(/MongoDB Compass Online/);
  await expect(page.getByRole('heading', { name: 'MongoDB Compass Online' })).toBeVisible();
  await expect(page.getByTestId('compass-limited')).toContainText('Limited version');
  await expect(page.getByText('licensed under the SSPL v1')).toBeVisible();
  // the free desktop app, with the UTM parameters
  const download = await page.getByTestId('compass-download').getAttribute('href');
  expect(download).toContain('mongodb.com/try/download/compass');
  expect(new URL(download!).searchParams.get('utm_campaign')).toBe('devrel');
  expect(new URL(download!).searchParams.get('utm_content')).toBe('mongodb-playground');
  // the page really talks to the proxy: handshake, ping, a collection listing, and a refused command
  const proxy = page.getByTestId('compass-proxy');
  await expect(proxy).toContainText('Proxy check: connected', { timeout: 15000 });
  await expect(proxy).toContainText('sandbox database has 0 collections');
  await expect(proxy).toContainText('dropDatabase');
  // without an upgrade request the endpoint is there but is not a plain page
  expect([400, 426]).toContain((await request.get('/api/v1/compass/ws')).status());
  await expect(page.locator('meta[name="robots"]')).toHaveAttribute('content', /noindex/);
});

test('the connection string never appears in the limits response', async ({ request }) => {
  const body = await (await request.get('/api/v1/limits')).text();
  expect(body).not.toMatch(/mongodb(\+srv)?:\/\//);
});

test('the Compass interface loads and connects through the proxy (when the bundle is built in)', async ({ page, request }) => {
  const limits = await (await request.get('/api/v1/limits')).json();
  test.skip(limits.features?.compass !== true, 'FEATURE_COMPASS is off');
  const head = await request.head('/compass-web/compass-web.mjs');
  test.skip(!(head.headers()['content-type'] ?? '').includes('javascript'), 'the Compass bundle is not built into this server');
  await page.goto('/compass');
  const ui = page.getByTestId('compass-ui');
  await expect(ui.getByText('Playground sandbox').first()).toBeVisible({ timeout: 30000 });
  // the sandbox clock is shown: 30 minutes, 5 without a command
  await expect(page.getByTestId('compass-timer')).toContainText(/Ends in (29|30):/, { timeout: 30000 });
  // only the one saved connection exists, and none can be added
  await expect(ui.getByText('Add new connection')).toHaveCount(0);
  // Compass connects by itself (there is only one saved connection): the proxy lists its one database
  await ui.getByTestId('playground-sandbox.playground').click({ timeout: 30000 });
  // create a collection, and only the tabs the proxy can serve are there
  await ui.getByRole('button', { name: 'Create collection' }).last().click();
  await page.getByRole('dialog').getByRole('textbox').first().fill('people');
  await page.getByRole('dialog').getByRole('button', { name: 'Create Collection' }).click();
  await expect(ui.getByText('This collection has no data')).toBeVisible({ timeout: 30000 });
  for (const tab of ['Documents', 'Aggregations', 'Indexes']) await expect(ui.getByRole('tab', { name: new RegExp(tab) })).toBeVisible();
  for (const tab of ['Schema', 'Validation', 'Global Writes']) await expect(ui.getByRole('tab', { name: new RegExp(tab) })).toHaveCount(0);
  // a page refresh keeps the sandbox: Compass reconnects by itself and reopens the collection you were in
  await page.reload();
  await expect(ui.getByText('people', { exact: true }).first()).toBeVisible({ timeout: 30000 });
  await expect(ui.getByText('This collection has no data')).toBeVisible({ timeout: 30000 });
  // Reset sandbox: the page reloads and starts again on a fresh, empty database
  page.once('dialog', (d) => d.accept());
  await Promise.all([page.waitForEvent('load'), page.getByTestId('compass-reset').click()]);
  await expect(page.getByTestId('compass-ui').getByText('Playground sandbox').first()).toBeVisible({ timeout: 30000 });
});

test('the first paint is in the HTML: styles and the theme script are inline, and the policy allows exactly that script', async ({ page, request }) => {
  const res = await request.get('/', { headers: { accept: 'text/html' } });
  const html = await res.text();
  expect(html).toContain('<style>');
  expect(html).not.toMatch(/<link rel="stylesheet"/);
  expect(html).not.toContain('/theme-init.js');
  expect(res.headers()['content-security-policy']).toMatch(/script-src 'self' 'sha256-[A-Za-z0-9+/=]+'/);

  // The browser accepts it: no policy violations, the app starts, and the saved theme is applied before the app loads.
  const violations: string[] = [];
  page.on('console', (m) => {
    if (/Content Security Policy/i.test(m.text())) violations.push(m.text());
  });
  await page.addInitScript(() => localStorage.setItem('theme', 'dark'));
  await page.goto('/');
  await expect(page.locator('.cm-content').first()).toBeVisible();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  expect(violations).toEqual([]);
});
