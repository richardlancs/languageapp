import { t } from '../i18n/i18n';

type ScenarioField = 'title' | 'description' | 'partner_role' | 'learner_role' | 'goal';

/**
 * A conversation scenario's text in the UI language: `scenario.<id with _>.<field>` (id
 * `patient-intake-01` -> `scenario.patient_intake_01.title`). A scenario without a key yet shows the
 * API's English text instead of a raw key.
 */
export function scenarioText(s: { id: string } & Record<ScenarioField, string>, field: ScenarioField): string {
  const key = `scenario.${s.id.replace(/-/g, '_')}.${field}`;
  const text = t(key);
  return text === key ? s[field] : text;
}
