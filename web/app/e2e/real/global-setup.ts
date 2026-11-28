import { prepareTake } from './fixture';

export default function globalSetup() {
  if (process.env.E2E_REAL === '1') prepareTake();
}
