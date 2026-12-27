import type { UserApps } from '@/lib/types';

/** From docs/SCHEMAS.md, section 5.2. */
export const PACKAGE_PATTERN = '[a-zA-Z0-9_+\\-]+(\\.[a-zA-Z0-9_+\\-]+)*';

const PACKAGE = new RegExp(`^${PACKAGE_PATTERN}$`);

export const isPackageName = (value: string): boolean => PACKAGE.test(value);

export type PackageState = 'installed' | 'in_profile' | 'removed' | 'available';

export function stateOf(attr: string, { base_packages, add, remove }: UserApps): PackageState {
    if (add.includes(attr)) {
        return 'installed';
    }
    if (remove.includes(attr)) {
        return 'removed';
    }
    return base_packages.includes(attr) ? 'in_profile' : 'available';
}
