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

export type SettingsValues = {
    theme: 'light' | 'dark' | 'system';
    ui_scale: number;
    browser: 'firefox' | 'chromium' | 'brave';
    language: string;
    keyboard_layout: string;
    timezone: string;
};

export type SettingKey = keyof SettingsValues;

export const FEATURES = [
    ['web_desktop', 'Web desktop'],
    ['chromebook', 'Chromebook'],
    ['nas', 'Files (NAS)'],
    ['photos', 'Photos'],
    ['vaultwarden', 'Passwords (Vaultwarden)'],
    ['email_sync', 'Email sync'],
    ['ai_chat', 'AI chat'],
    ['ai_personal_index', 'AI search in own files'],
    ['ai_shared_index', 'AI search in shared files'],
    ['code', 'Code editor'],
    ['projects', 'Projects'],
] as const;

export type Features = Record<(typeof FEATURES)[number][0], boolean>;

export type NasAccess = 'read_only' | 'read_write';

export type InboxProvider =
    | { type: 'proton_bridge' | 'gmail' | 'outlook' }
    | { type: 'imap'; host: string; port: number; username: string };

export type Inbox = {
    id: string;
    label: string;
    address: string;
    enabled: boolean;
    provider: InboxProvider;
};

export type User = {
    display_name: string;
    email: string;
    role: 'admin' | 'user';
    enabled: boolean;
    groups: string[];
    features: Features;
    shared_nas_access: Record<string, NasAccess>;
    ecosystem_roles: Record<string, string[]>;
};

export type Group = {
    display_name: string;
    shared_nas: boolean;
    shared_ai_index: boolean;
    home_sensors_mcp: boolean;
};

export type DomainSet = { canonical: string; additional: string[] };

export type Domains = { zones: DomainSet; services: Record<string, DomainSet> };

export type AuthConfig = {
    cloudflare_team_domain: string;
    cloudflare_tunnel_id: string;
    inactive_seat_reclaim_days: number;
};

export type Maintenance = {
    vault_zip_max_age_days: number;
    ai_idle_index_delay_seconds: number;
    nix_gc_older_than_days: number;
    presence_history_retention_days: number | null;
};

export type Device = {
    display_name: string;
    tailscale_hostname: string;
} & ({ role: 'server'; lan_ip: string } | { role: 'workstation'; lan_ip: string | null } | { role: 'chromebook' });

export type Recency = 'online' | 'today' | 'recent' | 'older' | 'never';

/** Something with an ID and the version that it had when the page loaded. */
export type Versioned<T> = T & { id: string; etag: string };
