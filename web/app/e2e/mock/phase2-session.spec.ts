import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';
import { noHScroll, setScenario, signUpAndOnboard, speak } from './helpers';

/**
 * P2-FE-1 / P2-FE-2 against the stateful Phase 2 mock (mock/phase2-mock.ts):
 * placement -> 10-minute guided session (mock clock jumped forward) -> summary -> dashboard.
 * Runs in the desktop and 360 px projects.
 */

async function advanceClock(page: Page, seconds: number) {
  const res = await page.request.post('/__mock/clock', { data: { advance_s: seconds } });
  expect(res.status()).toBe(204);
}

/** Record the current session item and wait until its results are on screen. */
/** Prosody (pitch, stress) lives under the collapsed "Details" at the end of the results. */
async function openDetails(page: Page) {
  await page.getByText('Details: more tips, stress and pitch').click();
}

async function takeAndScore(page: Page) {
  await speak(page);
  await expect(page.getByRole('img', { name: /^Overall score \d+ out of 100$/ })).toBeVisible({ timeout: 15_000 });
}

test('placement -> 10-minute session -> summary -> dashboard', async ({ page }) => {
  test.setTimeout(180_000);
  await setScenario(page, 'scored');
  await signUpAndOnboard(page);

  // Today, first run: placement is offered first.
  await expect(page.getByRole('heading', { name: 'The 3-minute check' })).toBeVisible();
  await page.getByRole('link', { name: 'Start the 3-minute check' }).click();
  await expect(page).toHaveURL(/\/placement$/);
  await expect(page.getByText('About 3 minutes.')).toBeVisible();
  await page.getByRole('button', { name: 'Start', exact: true }).click();

  // Placement items: every attempt carries session_id = placement_id and is submitted as an answer.
  for (let i = 1; i <= 4; i++) {
    await expect(page.getByTestId('placement-progress')).toContainText(`${i} of up to 20`);
    await expect(page.getByText('This helps us find your focus sounds.')).toBeVisible();
    await expect(page.getByRole('heading', { level: 1 })).toBeFocused();
    await noHScroll(page);
    // The mock answers 409 unless the attempt was created with session_id = placement_id (Chrome
    // does not expose multipart blob bodies to Playwright, so this is checked server side).
    const answer = page.waitForResponse((r) => /\/v1\/placement\/[^/]+\/answers$/.test(r.url()));
    await speak(page);
    const res = await answer;
    expect(res.status()).toBe(200);
    expect(res.request().postDataJSON()).toHaveProperty('attempt_id');
  }
  await expect(page.getByRole('heading', { name: 'Your top 3 focus sounds' })).toBeVisible({ timeout: 15_000 });
  const focus = page.getByRole('list', { name: 'Focus sounds, most important first' }).getByRole('listitem');
  await expect(focus).toHaveText(['1L and R (light / right)', '2TH (as in think)', '3Word stress']);
  await noHScroll(page);

  // Guided session
  const start = page.waitForRequest((r) => r.url().endsWith('/v1/sessions') && r.method() === 'POST');
  await page.getByRole('button', { name: "Start today's session" }).click();
  const startReq = await start;
  expect(startReq.postDataJSON()).toMatchObject({ kind: 'practice', time_budget_s: 600 });
  expect(startReq.headers()['idempotency-key']).toBeTruthy();
  await expect(page).toHaveURL(/\/session\/[0-9a-f-]+$/);

  // 1: light / right. "Why this", progress, results, coach after the scores, pitch contour.
  await expect(page.getByTestId('session-progress')).toHaveText('1 of 20 · about 10 minutes left');
  await expect(page.getByRole('progressbar', { name: 'Session progress' })).toHaveAttribute('aria-valuetext', '1 of 20 · about 10 minutes left');
  await expect(page.locator('.why-chip')).toHaveText(/^\s*Focus sound:?\s*L and R \(light \/ right\) is one of your top sounds to improve\.\s*$/);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('light / right');
  await noHScroll(page);
  await takeAndScore(page);
  const coach = page.locator('section.coach');
  // Scores first: the coach is still writing (or streaming) when the score appears.
  await expect(coach).not.toHaveAttribute('data-state', 'done');
  await expect(coach).toHaveAttribute('data-state', 'done', { timeout: 10_000 });
  await expect(page.getByTestId('coach-text')).toContainText('Nice, clear');
  await expect(page.getByRole('status').filter({ hasText: /^Coach: / })).toBeAttached();
  await openDetails(page);
  const contour = page.getByRole('figure', { name: 'Pitch: yours vs. the example' });
  await expect(contour).toBeVisible();
  await expect(contour.getByRole('img')).toHaveAttribute('aria-label', /pitch/i);
  await expect(contour.getByRole('list', { name: 'Lines' })).toContainText('Example (dashed)');
  await contour.getByText('Pitch by word (table)').click();
  await expect(contour.getByRole('table')).toContainText('light');
  await noHScroll(page);
  await page.getByRole('button', { name: 'Next' }).click();

  // 2: photograph. Lexical stress dots, expected vs detected.
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('photograph');
  await expect(page.getByTestId('session-progress')).toContainText('2 of 20');
  await takeAndScore(page);
  await openDetails(page);
  const stress = page.getByRole('list', { name: 'Word stress per word' });
  await expect(stress).toContainText('the stress belongs on the first of 3 syllables');
  await expect(stress.locator('.badge')).toHaveText(/Stress in the right place|Stress on a different syllable/);
  await noHScroll(page);
  await page.getByRole('button', { name: 'Next' }).click();

  // 3: a sentence with nuclear (sentence) stress.
  await expect(page.getByRole('heading', { level: 1 })).toHaveText("I'd like a coffee, please.");
  await takeAndScore(page);
  await openDetails(page);
  await expect(page.getByRole('heading', { name: 'Sentence stress' })).toBeVisible();
  await expect(page.getByText(/main stress (belongs on|on) “coffee”/)).toBeVisible();
  await noHScroll(page);
  await page.getByRole('button', { name: 'Next' }).click();

  // 4: skip, then the clock runs out (accelerated: jump the mock clock past 10 minutes).
  await expect(page.getByTestId('session-progress')).toContainText('4 of 20');
  const skip = page.waitForRequest((r) => /\/v1\/sessions\/[^/]+\/skip$/.test(r.url()));
  await page.getByRole('button', { name: 'Skip this one' }).click();
  await skip;
  await expect(page.getByTestId('session-progress')).toContainText('5 of 20');
  await advanceClock(page, 600);
  const end = page.waitForRequest((r) => /\/v1\/sessions\/[^/]+\/end$/.test(r.url()));
  await page.getByRole('button', { name: 'Skip this one' }).click();
  await end;

  // Summary
  await expect(page).toHaveURL(/\/session\/[0-9a-f-]+\/summary$/);
  await expect(page.getByRole('heading', { name: 'Session complete. Nice work!' })).toBeFocused();
  await expect(page.locator('.stat-tiles')).toContainText('Recordings3');
  await expect(page.locator('.stat-tiles')).toContainText('Time10 min');
  await expect(page.getByRole('list', { name: 'Mastery changes' }).getByRole('listitem')).toHaveCount(3);
  await expect(page.locator('.stat-tiles')).toContainText(/Streak.*1 day/);
  await noHScroll(page);
  await page.getByRole('link', { name: 'See your progress' }).click();

  // Dashboard: streak, focus skills with mastery and uncertainty, trend.
  await expect(page).toHaveURL(/\/progress$/);
  await expect(page.getByRole('heading', { name: 'Your progress' })).toBeVisible();
  await expect(page.getByText('day in a row')).toBeVisible();
  // A new learner (all history inside this week) gets a 7-day calendar, not a mostly empty 28-day one.
  const cal = page.getByRole('list', { name: 'Practice in the last 7 days' }).getByRole('listitem');
  await expect(cal).toHaveCount(7);
  await expect(cal.last()).toContainText('(today):');
  await expect(cal.last()).toContainText('recordings');
  const focusRows = page.getByRole('list', { name: 'Focus sounds' }).getByRole('listitem');
  await expect(focusRows).toHaveCount(3);
  await expect(focusRows.first()).toContainText('L and R (light / right)');
  await expect(focusRows.first()).toContainText(/About \d+% \(likely \d+–\d+%\)/);
  await page.getByRole('button', { name: 'Show trend for L and R (light / right)' }).click();
  await expect(page.getByRole('button', { name: 'Hide trend for L and R (light / right)' })).toHaveAttribute('aria-expanded', 'true');
  await expect(focusRows.first().getByRole('img', { name: /^Mastery over time/ })).toBeVisible();
  await noHScroll(page);

  // Keyboard: the nav reaches Today, which now offers the session (placement done).
  await page.getByRole('navigation', { name: 'Main' }).getByRole('link', { name: 'Today' }).click();
  await expect(page.getByRole('button', { name: "Start today's session (10 min)" })).toBeVisible();
  await expect(page.getByText(/1-day streak\. You've practiced today\./)).toBeVisible();
});
