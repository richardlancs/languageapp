import { test } from '@playwright/test';
// Quick probes for launch-plan bug hunting: <html lang>, document.title per route, locale switcher.
test('probe lang/title', async ({ page }) => {
  const rows: string[] = [];
  for (const p of ['welcome', 'login', 'pricing', 'legal/privacy', 'no-such-page']) {
    await page.goto(`http://localhost:5190/${p}`);
    rows.push(`${p}: title="${await page.title()}" lang=${await page.evaluate(() => document.documentElement.lang)}`);
  }
  await page.goto('http://localhost:5190/welcome');
  const sel = page.locator('select').first();
  const opts = await sel.locator('option').allTextContents();
  rows.push(`locale select options: ${opts.join(',')}`);
  for (const v of await sel.locator('option').evaluateAll((os) => os.map((o) => (o as HTMLOptionElement).value))) {
    await sel.selectOption(v); await page.waitForTimeout(300);
    rows.push(`switch ${v}: html lang=${await page.evaluate(() => document.documentElement.lang)} dir=${await page.evaluate(() => document.documentElement.dir)} title="${await page.title()}"`);
  }
  console.log('\n' + rows.join('\n'));
});
