import type { Audience, Choices, EnvironmentName, Exposure, Project, Versioned } from '@/lib/types';

export const KINDS: Record<Project['kind'], string> = { git_app: 'Git app', wordpress: 'WordPress' };

export const ENVIRONMENTS: Record<EnvironmentName, string> = { staging: 'Staging', production: 'Production' };

export const EXPOSURES: Record<Exposure['type'], string> = {
    internal_only: 'Home network and Tailscale only',
    cloudflare_protected: 'Internet, after signing in',
    cloudflare_public: 'Internet, for everyone',
};

/** Who can open an environment, in words. */
export function audienceOf(exposure: Exposure, { groups, users }: Choices): string {
    if (exposure.type === 'cloudflare_public') {
        return 'Everyone';
    }
    const nameIn = (options: { id: string; display_name: string }[]) => (id: string) =>
        options.find((option) => option.id === id)?.display_name ?? id;
    const names = [
        ...exposure.allowed_groups.map(nameIn(groups)),
        ...exposure.allowed_users.map(nameIn(users)),
    ];
    return names.join(', ') || 'Nobody yet';
}

/** Who could open it before, or nobody. */
export function audienceIn(exposure: Exposure): Audience {
    return exposure.type === 'cloudflare_public'
        ? { allowed_groups: [], allowed_users: [] }
        : { allowed_groups: exposure.allowed_groups, allowed_users: exposure.allowed_users };
}

/** Without the ID and the version, which are not part of the project. */
export function toForm({ id: _id, etag: _etag, ...project }: Versioned<Project>): Project {
    return project;
}

/** `list` with or without `item`. */
export const toggled = (list: string[], item: string, isIn: boolean): string[] =>
    isIn ? [...list, item].sort() : list.filter((other) => other !== item);
