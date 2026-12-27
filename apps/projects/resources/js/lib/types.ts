/** The JSON that the server sends, as defined in docs/SCHEMAS.md. */

export type SharedProps = {
    user: { id: string; display_name: string; is_admin: boolean };
    /** Only for admins. */
    cloudflare?: SyncStatus;
};

declare module '@inertiajs/core' {
    export interface InertiaConfig {
        sharedPageProps: SharedProps;
    }
}

export type SyncStatus = {
    /** Syncs are only simulated. */
    is_dry_run: boolean;
    is_running: boolean;
    last: {
        finished_at: number;
        changes: number;
        blocked: number;
        error: string | null;
    } | null;
};

export type Subject = { id: string; display_name: string };

export type UserOption = Subject & { enabled: boolean };

export type DomainSet = { canonical: string; additional: string[] };

export type Audience = { allowed_groups: string[]; allowed_users: string[] };

export type Exposure =
    | ({ type: 'internal_only' | 'cloudflare_protected' } & Audience)
    | { type: 'cloudflare_public' };

export type WpEnvironment =
    | { state: 'initial' }
    | { state: 'disabled' | 'enabled'; domains: DomainSet; exposure: Exposure };

export type GitEnvironment =
    | { state: 'initial' }
    | { state: 'disabled' | 'enabled'; branch: string; domains: DomainSet; exposure: Exposure };

export type EnvironmentName = 'staging' | 'production';

export type GithubMirror = {
    owner: string;
    repo: string;
    visibility: 'public' | 'private';
    branches: string[];
};

export type RepoConfig =
    | { mode: 'forgejo_primary'; repo: string; github_push_mirror: GithubMirror | null }
    | { mode: 'github_primary'; repo: string; github: GithubMirror };

export type InternalBindings = {
    mail_service: string | null;
    llm_access: boolean;
    persistent_data: boolean;
};

type Common = { display_name: string; description: string; owner: string };

export type GitApp = Common & {
    kind: 'git_app';
    repo: RepoConfig;
    staging: GitEnvironment;
    production: GitEnvironment;
    ecosystem_roles: string[];
    internal_bindings: InternalBindings;
};

export type WordPress = Common & {
    kind: 'wordpress';
    php_version: string;
    staging: WpEnvironment;
    production: WpEnvironment;
    protect_wp_admin: boolean;
};

export type Project = GitApp | WordPress;

/** Something with an ID and the version that it had when the page loaded. */
export type Versioned<T> = T & { id: string; etag: string };

/** What the forms offer to choose from. */
export type Choices = {
    groups: Subject[];
    users: UserOption[];
    /** Only for admins. */
    admin?: { owners: string[]; mail_users: string[]; zones: string[] };
};

export type JobKind =
    | 'provision'
    | 'sync_mirror'
    | 'copy_production_to_staging'
    | 'promote_staging_to_production'
    | 'rollback_production';

export type Job = {
    /** Counts up. */
    number: number;
    kind: JobKind;
    percent: number;
    message: string;
    status: 'running' | 'succeeded' | 'failed';
};

export type Jobs = { running: Job | null; ended: Job | null };

export type ProjectStatus = {
    mirror_synced_at: number | null;
    deployments: Partial<Record<EnvironmentName, { commit_sha: string | null; deployed_at: number }>>;
};

export type ProjectPage<T extends Project> = {
    project: Versioned<T>;
    choices: Choices;
    /** `null` if the server that runs projects cannot be reached. */
    status: ProjectStatus | null;
    jobs: Jobs;
};
