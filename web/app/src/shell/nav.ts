import type { IconName } from '../components/Icon';

/** The four destinations. `match` lists the path prefixes that count as "here" for the item. */
export interface NavItem {
  to: string;
  label: string;
  icon: IconName;
  match: string[];
  /** Second key of the "G then key" shortcut. */
  key: string;
}

export const NAV: NavItem[] = [
  { to: '/today', label: 'nav.today', icon: 'home', match: ['/today'], key: 't' },
  { to: '/courses', label: 'nav.learn', icon: 'learn', match: ['/courses', '/practice'], key: 'l' },
  { to: '/speak', label: 'nav.speak', icon: 'coach', match: ['/speak'], key: 's' },
  { to: '/progress', label: 'nav.progress', icon: 'trend-up', match: ['/progress', '/reports'], key: 'p' },
];

export function isActive(item: Pick<NavItem, 'match'>, pathname: string): boolean {
  return item.match.some((m) => pathname === m || pathname.startsWith(`${m}/`));
}
