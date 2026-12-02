// The drafts live in docs/legal so counsel can read and edit them without the app.
// The same files are what the app shows: nothing is copied by hand.
import privacy from '../../../../docs/legal/privacy-policy.md?raw';
import terms from '../../../../docs/legal/terms-of-service.md?raw';

export const LEGAL_DOCS = { privacy, terms } as const;
export type LegalDocName = keyof typeof LEGAL_DOCS;
