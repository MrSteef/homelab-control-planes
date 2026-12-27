/** The JSON that the server sends, as defined in docs/SCHEMAS.md. */

import type { configureEcho } from '@laravel/echo-react';

export type SharedProps = {
    user: { id: string; display_name: string; is_admin: boolean };
    /** `null` until the first deploy. Missing for users without access. */
    deploy?: Deploy | null;
};

declare module '@inertiajs/core' {
    export interface InertiaConfig {
        sharedPageProps: SharedProps;
    }
}

export type ConfigureEcho = Parameters<typeof configureEcho<'reverb'>>[0];

/** The rollout of the latest change to the devices. */
export type Deploy = {
    commit_sha: string;
    percent: number;
    message: string;
    status: 'running' | 'succeeded' | 'failed';
};

export type Subject = { id: string; display_name: string };

export type UserOption = Subject & { enabled: boolean };

export const CATEGORIES = {
    internet: 'Internet',
    office: 'Office',
    media: 'Music and video',
    graphics: 'Photos and drawing',
    communication: 'Communication',
    games: 'Games',
    education: 'Education',
    development: 'Development',
    utilities: 'Utilities',
} as const;

export type Category = keyof typeof CATEGORIES;

export type CatalogPackage = {
    /** Nixpkgs attribute name. */
    attr: string;
    name: string;
    description: string;
    category: Category;
    /** Freedesktop icon name. */
    icon: string;
    curated: boolean;
};

/** What a user has: the packages of the profile, and their own choices. */
export type UserApps = { base_packages: string[]; add: string[]; remove: string[] };

/** Something with an ID and the version that it had when the page loaded. */
export type Versioned<T> = T & { id: string; etag: string };
