import { expect, test } from './fixtures';
import { noHScroll, setScenario, signUpAndOnboard, speak } from './helpers';

/**
 * 1.4 courses (mock/courses-mock.ts): start a lesson from Courses -> lesson bar per step ->
 * lesson-complete moment with the course bar -> "Next lesson" straight into lesson 2.
 */
test('start lesson -> steps -> lesson complete -> next lesson', async ({ page }) => {
  test.setTimeout(180_000);
  await setScenario(page, 'scored');
  await signUpAndOnboard(page);

  // Courses: recommended first, the personal course is named Your words.
  await page.getByRole('navigation', { name: 'Main' }).getByRole('link', { name: 'Courses' }).click();
  await expect(page.getByRole('heading', { name: 'Courses', level: 1 })).toBeVisible();
  const featured = page.locator('article').first();
  await expect(featured).toContainText('Recommended');
  await expect(featured.getByRole('heading', { level: 2 })).toHaveText('R and L');
  await expect(page.getByRole('link', { name: /^Your words/ })).toContainText('Built from your words to practice');
  await noHScroll(page);

  // Course path: lesson 1 is current, lesson 2 up next, the rest locked.
  await featured.getByRole('link', { name: 'See the lessons' }).click();
  await expect(page).toHaveURL(/\/courses\/r-and-l$/);
  const steps = page.getByRole('list', { name: 'Lessons in R and L' }).getByRole('listitem');
  await expect(steps).toHaveCount(6);
  await expect(steps.nth(0)).toHaveAttribute('data-state', 'current');
  await expect(steps.nth(1)).toContainText('Up next');
  await expect(steps.nth(2)).toContainText('Locked');
  await noHScroll(page);

  const start = page.waitForResponse((r) => /\/v1\/lessons\/r-and-l-1\/start$/.test(r.url()));
  await page.getByTestId('start-lesson').click();
  expect((await start).status()).toBe(201);
  await expect(page).toHaveURL(/\/session\/[0-9a-f-]+$/);

  // Lesson bar: "1 of 8", grows when a take is scored.
  const bar = page.getByRole('progressbar', { name: 'Lesson progress' });
  await expect(page.getByTestId('lesson-progress')).toHaveText('1 of 8');
  await expect(bar).toHaveAttribute('aria-valuenow', '0');
  await expect(page.getByText('R and L · Lesson 1')).toBeVisible();
  await speak(page);
  await expect(page.getByRole('img', { name: /^Overall score \d+ out of 100$/ })).toBeVisible({ timeout: 15_000 });
  await expect(bar).toHaveAttribute('aria-valuenow', '13');
  await noHScroll(page);
  await page.getByRole('button', { name: 'Next' }).click();
  await expect(page.getByTestId('lesson-progress')).toHaveText('2 of 8');

  // Skip the rest; the last one ends the lesson.
  for (let i = 2; i <= 8; i++) {
    await expect(page.getByTestId('lesson-progress')).toHaveText(`${i} of 8`);
    await page.getByRole('button', { name: 'Skip this one' }).click();
  }

  // Lesson complete: a dialog with the course bar and Next lesson.
  await expect(page).toHaveURL(/\/summary$/);
  const dialog = page.getByRole('dialog', { name: 'Lesson complete' });
  await expect(dialog).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Lesson complete' })).toBeFocused();
  await expect(dialog.getByRole('progressbar')).toHaveAttribute('aria-valuetext', 'From 0% to 17%');
  await expect(dialog).toContainText('You moved R and L to 17%.');
  expect(await page.locator('.btn.primary:visible').count()).toBe(1);
  await noHScroll(page);

  const next = page.waitForResponse((r) => /\/v1\/lessons\/r-and-l-2\/start$/.test(r.url()));
  await dialog.getByRole('button', { name: /Next lesson/ }).click();
  expect((await next).status()).toBe(201);
  await expect(page).toHaveURL(/\/session\/[0-9a-f-]+$/);
  await expect(page.getByText('R and L · Lesson 2')).toBeVisible();
  await expect(page.getByTestId('lesson-progress')).toHaveText('1 of 9');

  // Back on the course: lesson 1 done, lesson 2 in progress.
  await page.goto('/courses/r-and-l');
  await expect(steps.nth(0)).toHaveAttribute('data-state', 'completed');
  await expect(steps.nth(1)).toContainText('In progress');
});

test('lesson complete under reduced motion shows the final state at once', async ({ page }) => {
  test.setTimeout(120_000);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await setScenario(page, 'scored');
  await signUpAndOnboard(page);
  await page.goto('/courses/r-and-l');
  await page.getByTestId('start-lesson').click();
  await expect(page.getByTestId('lesson-progress')).toHaveText('1 of 8');
  await speak(page);
  await expect(page.getByRole('img', { name: /^Overall score/ })).toBeVisible({ timeout: 15_000 });
  await page.getByRole('button', { name: 'Next' }).click();
  for (let i = 2; i <= 8; i++) {
    await expect(page.getByTestId('lesson-progress')).toHaveText(`${i} of 8`);
    await page.getByRole('button', { name: 'Skip this one' }).click();
  }
  const dialog = page.getByRole('dialog', { name: 'Lesson complete' });
  await expect(dialog).toBeVisible();
  await expect(dialog.locator('[aria-hidden="true"]').filter({ hasText: '%' }).first()).toHaveText('17%');
  const running = await page.evaluate(() => document.getAnimations().filter((a) => a.playState === 'running').length);
  expect(running).toBe(0);
  // The streak went up today: said in words, without movement.
  await expect(dialog.getByRole('status')).toHaveText(/Your streak is now \d+ days?\./);
});

test('returning learner: continue the course worked on last; Your words is recommended next', async ({ page }) => {
  await page.goto('/login');
  await page.getByLabel('Email').fill('ann@example.com');
  await page.getByLabel('Password').fill('correct-horse-battery-staple');
  await page.locator('form button[type=submit]').click();
  await expect(page).toHaveURL(/\/today$/);
  const hero = page.locator('.hero-card');
  await expect(hero).toContainText('Continue your course');
  await expect(hero.getByRole('heading', { level: 2 })).toHaveText('R and L');
  await expect(page.locator('.btn.primary:visible')).toHaveText(['Continue with lesson 3']);
  await expect(page.getByTestId('recommended-next')).toContainText('Your words');
  await noHScroll(page);

  // Courses agrees with Today: R and L first, Your words as Recommended next, TH sounds (nothing
  // finished yet) under More courses, not In progress.
  await page.getByRole('navigation', { name: 'Main' }).getByRole('link', { name: 'Courses' }).click();
  const featured = page.locator('article').first();
  await expect(featured.getByRole('heading', { level: 2 })).toHaveText('R and L');
  await expect(featured.getByRole('button', { name: 'Continue with lesson 3' })).toHaveClass(/primary/);
  await expect(page.getByTestId('courses-recommended-next')).toContainText('Your words');
  await expect(page.getByTestId('courses-recommended-next').locator('.btn.primary')).toHaveCount(0);
  const more = page.locator('ul', { has: page.getByText('TH sounds') });
  await expect(page.getByRole('heading', { name: 'More courses' })).toBeVisible();
  await expect(more).toContainText('0 of 6 lessons');
  await noHScroll(page);
});

test('new learner Today: one primary (the check) and a text link to lesson 1', async ({ page }) => {
  await setScenario(page, 'scored');
  await signUpAndOnboard(page);
  await expect(page.locator('.btn.primary:visible')).toHaveText(['Start the 3-minute check']);
  await expect(page.getByRole('button', { name: 'Skip, start a session' })).toHaveCount(0);
  await page.getByRole('button', { name: 'Or start R and L, lesson 1' }).click();
  await expect(page).toHaveURL(/\/session\/[0-9a-f-]+$/);
  // The why line names this lesson's sound, or says it is a practice word; never a focus skill.
  await expect(page.locator('.why-chip')).toHaveText(/^\s*(This lesson: .+|Practice word: One of your words to practice, mixed into this lesson\.)$/);
  await expect(page.locator('.why-chip')).not.toContainText('focus');
  // No language switch inside a lesson.
  await expect(page.getByRole('combobox')).toHaveCount(0);
});
