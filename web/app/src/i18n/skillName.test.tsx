import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { afterEach, describe, expect, it } from 'vitest';
import type { SkillProgress } from '../api/types';
import { friendlySkills } from '../courses/courseText';
import { drillFocusLabel } from '../practice/kinds';
import { SkillRow } from '../progress/Progress';
import { goalText } from '../reports/ReportsPage';
import { PlacementResultView } from '../session/Placement';
import { WhyChip } from '../session/parts';
import { SummaryView } from '../session/SessionSummaryPage';
import { setLocale } from './i18n';
import { ipaOf, phoneIpa, phonesIpa } from './phones';
import { skillName } from './skillName';

/** Vowel codes (and HH, JH, ZH) are never a learner's name for a sound; consonant letters (D, TH) are. */
const ARPABET = /\b(AA|AE|AH|AO|AW|AY|EH|ER|EY|HH|IH|IY|JH|OW|OY|UH|UW|ZH)[0-2]?\b/;
const IDS = [
  'phone:G@coda', 'phone:D@coda', 'phone:P@coda', 'phone:S@cluster', 'phone:T@cluster', 'phone:AH', 'phone:AH@unstressed', 'phone:L@onset',
  'phone:IY', 'phone:TH', 'contrast:IY-IH', 'contrast:L-R', 'contrast:TH-S', 'stress:lexical', 'stress:sentence', 'rhythm:sentence',
];
const LOCALES = ['ja', 'vi', 'zh-Hans'] as const;

const SKILL = (skill_id: string): SkillProgress => ({
  skill_id, display_name: 'ignored', p_mastery: null, uncertainty: null, trend: null, attempts: 0, last_practiced_at: null, stability_days: null, due_at: null,
});

afterEach(async () => {
  await setLocale('en', { persist: false });
});

describe('skillName', () => {
  it('gives one short English name with an example word', () => {
    expect(skillName('phone:D@coda')).toBe('Final D (as in bed)');
    expect(skillName('contrast:L-R')).toBe('L and R (light / right)');
    expect(skillName('contrast:IY-IH')).toBe('Sounds in sheep / ship');
    expect(skillName('phone:IY')).toBe('The sound in sheep');
    expect(skillName('phone:AH@unstressed')).toBe('Unstressed vowel (as in about)');
    expect(skillName('rhythm:sentence')).toBe('Sentence rhythm');
    expect(skillName(null)).toBe('');
  });

  it('matches display_name in content/skills.yaml for every skill (the engine uses the same names)', () => {
    const yaml = readFileSync(resolve(process.cwd(), '../../content/skills.yaml'), 'utf8');
    const rows = [...yaml.matchAll(/- id: "([^"]+)"\s+display_name: "([^"]+)"/g)];
    expect(rows.length).toBeGreaterThan(80);
    for (const [, id, name] of rows) expect(skillName(id), id).toBe(name);
  });

  it('never leaks a skill id, ARPAbet code, coda, cluster or @ in any locale', async () => {
    const yaml = readFileSync(resolve(process.cwd(), '../../content/skills.yaml'), 'utf8');
    const all = [...yaml.matchAll(/- id: "([^"]+)"/g)].map((m) => m[1]);
    for (const loc of ['en', ...LOCALES, 'zh-Hant', 'ko', 'hi'] as const) {
      await setLocale(loc, { persist: false });
      for (const id of all) {
        const n = skillName(id);
        expect(n, `${loc} ${id}`).not.toMatch(/\b(coda|cluster|onset)\b|@|phone:|contrast:/i);
        expect(n, `${loc} ${id}`).not.toMatch(ARPABET);
        expect(n.length, `${loc} ${id}`).toBeGreaterThan(2);
      }
    }
  });
});

describe('phones', () => {
  it('shows IPA, not ARPAbet', () => {
    expect(ipaOf('IH1')).toBe('ɪ');
    expect(phoneIpa('TH')).toBe('/θ/');
    expect(phoneIpa('R')).toBe('/r/');
    expect(phonesIpa('T R AE F IH K')).toBe('t r æ f ɪ k');
  });
});

describe.each(LOCALES)('screens in %s', (loc) => {
  const text = (el: HTMLElement) => el.textContent ?? '';

  it('name skills without ARPAbet, coda, cluster, onset or @', async () => {
    await setLocale(loc, { persist: false });
    const out: string[] = [];
    // Today chips and the course screens' skill line.
    out.push(friendlySkills(IDS.slice(0, 2)));
    // Why-chip, drill header, goal text, placement result, progress row, session summary.
    for (const id of IDS) {
      const chip = render(<WhyChip choice={{ reason: 'focus', skill_id: id }} />);
      out.push(text(chip.container));
      chip.unmount();
      out.push(drillFocusLabel({ type: 'word', primary_skill: id }) ?? '');
      out.push(goalText({ kind: 'skill_mastery', target: 80, skill_id: id }));
      const row = render(<ul><SkillRow skill={SKILL(id)} now={Date.now()} /></ul>);
      out.push(text(row.container));
      row.unmount();
    }
    const placement = render(
      <MemoryRouter>
        <PlacementResultView result={{ focus_skills: ['phone:P@coda', 'phone:S@cluster', 'phone:T@cluster'], level_estimate: 'B1', items_answered: 14, converged: true }} onStart={() => undefined} starting={false} />
      </MemoryRouter>,
    );
    out.push(text(placement.container));
    placement.unmount();
    const summary = render(
      <MemoryRouter>
        <SummaryView
          summary={{
            session_id: 's', kind: 'practice', items_completed: 5, duration_s: 300, average_overall_0_100: 70, skills_practiced: ['phone:G@coda'],
            mastery_changes: [{ skill_id: 'phone:G@coda', p_before: 0.2, p_after: 0.4 }, { skill_id: 'phone:AH@unstressed', p_before: 0.2, p_after: 0.3 }],
          }}
          streak={null}
        />
      </MemoryRouter>,
    );
    out.push(text(summary.container));
    summary.unmount();
    for (const s of out) {
      expect(s).not.toMatch(/\b(coda|cluster|onset)\b|@|phone:|contrast:|stress:|rhythm:/i);
      expect(s).not.toMatch(ARPABET);
    }
    expect(screen.queryByText(/@/)).toBeNull();
  });

  it('shows one name for a skill on the placement result and the progress list', async () => {
    await setLocale(loc, { persist: false });
    const placement = render(
      <MemoryRouter>
        <PlacementResultView result={{ focus_skills: ['phone:D@coda'], level_estimate: null, items_answered: 14, converged: true }} onStart={() => undefined} starting={false} />
      </MemoryRouter>,
    );
    const fromPlacement = text(placement.container);
    placement.unmount();
    const row = render(<ul><SkillRow skill={SKILL('phone:D@coda')} now={Date.now()} /></ul>);
    expect(fromPlacement).toContain(skillName('phone:D@coda'));
    expect(text(row.container)).toContain(skillName('phone:D@coda'));
  });
});
