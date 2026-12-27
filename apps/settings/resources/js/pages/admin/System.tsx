import { CircleAlert, CircleCheck, KeyRound, Pencil, Plus, Trash2 } from 'lucide-react';
import { type ReactNode, useState } from 'react';

import {
    CheckField,
    FailureNote,
    FormDialog,
    ListField,
    SecretDialog,
    SelectField,
    TextField,
} from '@/components/form';
import { Page } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { useAction } from '@/hooks/use-action';
import { ago, dateTime, gigabytes, slug } from '@/lib/format';
import type { AuthConfig, Device, Domains, DomainSet, Maintenance, Versioned } from '@/lib/types';

type Health = {
    zfs_pools: {
        name: string;
        state: 'online' | 'degraded' | 'faulted';
        used_bytes: number;
        total_bytes: number;
        last_scrub_at: number | null;
    }[];
    disks: {
        device: string;
        model: string;
        smart_passed: boolean;
        temperature_celsius: number | null;
    }[];
    vault_backup: { latest_zip_at: number | null; is_overdue: boolean };
    nix_store: { size_bytes: number; last_gc_at: number | null };
};

type Props = {
    domains: Domains;
    auth: AuthConfig;
    maintenance: Maintenance;
    etags: { domains: string; auth: string; maintenance: string };
    devices: Versioned<Device>[];
    /** Whether a value is stored, by key. */
    secrets: Record<string, boolean>;
    health: Health | null;
    health_error: string | null;
};

function HealthRow({ isGood, title, children }: { isGood: boolean; title: string; children: ReactNode }) {
    const Icon = isGood ? CircleCheck : CircleAlert;
    return (
        <li className="flex items-start gap-3 py-2.5">
            <Icon
                className={
                    isGood
                        ? 'mt-0.5 size-4 shrink-0 text-muted-foreground'
                        : 'mt-0.5 size-4 shrink-0 text-destructive-foreground'
                }
            />
            <div className="grid gap-0.5 text-sm">
                <span className="font-medium">
                    {title}
                    <span className="sr-only">{isGood ? ' (good)' : ' (needs attention)'}</span>
                </span>
                <span className="text-xs text-muted-foreground">{children}</span>
            </div>
        </li>
    );
}

const POOL_STATES = { online: 'Healthy', degraded: 'Degraded', faulted: 'Faulted' };

function HealthCard({ health, error, maintenance }: { health: Health | null; error: string | null; maintenance: Maintenance }) {
    const gc = useAction();
    const [isCleaning, setIsCleaning] = useState(false);
    const close = () => setIsCleaning(false);
    if (!health) {
        return (
            <Card>
                <CardHeader>
                    <CardTitle>Health</CardTitle>
                    <CardDescription>The health of the server is not available: {error}</CardDescription>
                </CardHeader>
            </Card>
        );
    }
    const { zfs_pools, disks, vault_backup, nix_store } = health;
    const maxAge = maintenance.vault_zip_max_age_days;
    return (
        <Card>
            <CardHeader>
                <CardTitle>Health</CardTitle>
            </CardHeader>
            <CardContent>
                <ul className="grid gap-x-8 md:grid-cols-2">
                    {zfs_pools.map((pool) => (
                        <HealthRow key={pool.name} isGood={pool.state === 'online'} title={`Storage pool ${pool.name}`}>
                            {POOL_STATES[pool.state]}. {gigabytes(pool.used_bytes)} of {gigabytes(pool.total_bytes)} used
                            {pool.last_scrub_at ? `, checked ${ago(pool.last_scrub_at)}` : ', never checked'}.
                        </HealthRow>
                    ))}
                    {disks.map((disk) => (
                        <HealthRow key={disk.device} isGood={disk.smart_passed} title={`Disk ${disk.device}`}>
                            {disk.model}. SMART test {disk.smart_passed ? 'passed' : 'failed'}
                            {disk.temperature_celsius !== null && `, ${disk.temperature_celsius} °C`}.
                        </HealthRow>
                    ))}
                    <HealthRow isGood={!vault_backup.is_overdue} title="Password vault backup">
                        {vault_backup.latest_zip_at ? (
                            <span title={dateTime(vault_backup.latest_zip_at)}>
                                The newest .zip file was made {ago(vault_backup.latest_zip_at)}.
                            </span>
                        ) : (
                            'There is no .zip file yet.'
                        )}
                        {vault_backup.is_overdue && ` Make a new one: it should be at most ${maxAge} days old.`}
                    </HealthRow>
                    <HealthRow isGood title="Nix store">
                        {gigabytes(nix_store.size_bytes)}
                        {nix_store.last_gc_at ? `, cleaned ${ago(nix_store.last_gc_at)}` : ', never cleaned'}.{' '}
                        <button
                            type="button"
                            className="rounded-xs underline underline-offset-2 hover:text-foreground"
                            onClick={() => setIsCleaning(true)}
                        >
                            Clean now
                        </button>
                    </HealthRow>
                </ul>
            </CardContent>
            {isCleaning && (
                <FormDialog
                    title="Clean the Nix store?"
                    description={`Deletes everything that has not been used for ${maintenance.nix_gc_older_than_days} days. Going back to a system version older than that is not possible afterwards.`}
                    submit="Clean"
                    action={gc}
                    onSubmit={() => gc.run('post', '/admin/gc', {}, close)}
                    onClose={close}
                />
            )}
        </Card>
    );
}

const ROLES: Record<Device['role'], string> = {
    server: 'Server',
    workstation: 'Workstation',
    chromebook: 'Chromebook',
};

function toDevice(name: string, hostname: string, role: Device['role'], ip: string): Device {
    const common = { display_name: name, tailscale_hostname: hostname };
    switch (role) {
        case 'server':
            return { ...common, role, lan_ip: ip };
        case 'workstation':
            return { ...common, role, lan_ip: ip || null };
        case 'chromebook':
            return { ...common, role };
    }
}

function DeviceDialog({
    device,
    server,
    onClose,
}: {
    /** `null` to add one. */
    device: Versioned<Device> | null;
    server: Versioned<Device> | undefined;
    onClose: () => void;
}) {
    const [name, setName] = useState(device?.display_name ?? '');
    const [customId, setId] = useState<string | null>(null);
    const [customHostname, setHostname] = useState(device?.tailscale_hostname ?? null);
    const [role, setRole] = useState<Device['role']>(device?.role ?? 'workstation');
    const [ip, setIp] = useState((device && 'lan_ip' in device && device.lan_ip) || '');
    const action = useAction();
    const id = customId ?? slug(name);
    const hostname = customHostname ?? id;
    const replacesServer = role === 'server' && server && server.id !== device?.id;

    const save = () => {
        const next = toDevice(name, hostname, role, ip.trim());
        if (device) {
            action.run('put', `/admin/devices/${device.id}`, { etag: device.etag, device: next }, onClose);
        } else {
            action.run('post', '/admin/devices', { id, device: next }, onClose);
        }
    };

    return (
        <FormDialog
            title={device ? `Edit ${device.display_name}` : 'Add a device'}
            submit={device ? 'Save' : 'Add'}
            action={action}
            onSubmit={save}
            onClose={onClose}
        >
            <div className="grid gap-4">
                <TextField label="Name" required value={name} onChange={setName} />
                {!device && (
                    <TextField label="ID" required hint="It cannot be changed later." value={id} onChange={setId} />
                )}
                <SelectField
                    label="Kind"
                    value={role}
                    options={Object.entries(ROLES).map(([value, label]) => ({
                        value: value as Device['role'],
                        label,
                    }))}
                    hint={
                        replacesServer &&
                        `There is one server, so ${server.display_name} becomes a workstation.`
                    }
                    onChange={setRole}
                />
                <TextField label="Tailscale hostname" required value={hostname} onChange={setHostname} />
                {role !== 'chromebook' && (
                    <TextField
                        label={role === 'server' ? 'LAN IP address' : 'LAN IP address (optional)'}
                        required={role === 'server'}
                        placeholder="192.168.1.50"
                        value={ip}
                        onChange={setIp}
                    />
                )}
            </div>
        </FormDialog>
    );
}

function DeleteDevice({ device, onClose }: { device: Versioned<Device>; onClose: () => void }) {
    const action = useAction();
    return (
        <FormDialog
            title={`Delete ${device.display_name}?`}
            description="The device is no longer managed. Nothing on the device itself is erased."
            submit="Delete"
            isDangerous
            action={action}
            onSubmit={() => action.run('delete', `/admin/devices/${device.id}`, { etag: device.etag }, onClose)}
            onClose={onClose}
        />
    );
}

function DevicesCard({ devices }: { devices: Versioned<Device>[] }) {
    const [open, setOpen] = useState<{ kind: 'edit' | 'delete'; id: string } | { kind: 'add' } | null>(null);
    const close = () => setOpen(null);
    const selected = open && 'id' in open ? devices.find((device) => device.id === open.id) : undefined;
    return (
        <Card>
            <CardHeader className="flex-row items-start justify-between gap-4">
                <CardTitle>Devices</CardTitle>
                <Button size="sm" variant="outline" onClick={() => setOpen({ kind: 'add' })}>
                    <Plus /> Add device
                </Button>
            </CardHeader>
            <CardContent>
                <ul className="divide-y">
                    {devices.map((device) => (
                        <li key={device.id} className="flex items-center gap-4 py-2">
                            <div className="grid min-w-0 flex-1 gap-0.5">
                                <span className="flex flex-wrap items-center gap-2 text-sm font-medium">
                                    {device.display_name}
                                    <Badge variant={device.role === 'server' ? 'default' : 'secondary'}>
                                        {ROLES[device.role]}
                                    </Badge>
                                </span>
                                <span className="text-xs text-muted-foreground">
                                    {device.tailscale_hostname}
                                    {'lan_ip' in device && device.lan_ip && ` · ${device.lan_ip}`}
                                </span>
                            </div>
                            <div className="flex">
                                <Button
                                    size="icon"
                                    variant="ghost"
                                    aria-label={`Edit ${device.display_name}`}
                                    onClick={() => setOpen({ kind: 'edit', id: device.id })}
                                >
                                    <Pencil />
                                </Button>
                                <Button
                                    size="icon"
                                    variant="ghost"
                                    aria-label={`Delete ${device.display_name}`}
                                    onClick={() => setOpen({ kind: 'delete', id: device.id })}
                                >
                                    <Trash2 />
                                </Button>
                            </div>
                        </li>
                    ))}
                </ul>
            </CardContent>
            {(open?.kind === 'add' || (open?.kind === 'edit' && selected)) && (
                <DeviceDialog
                    key={selected?.etag}
                    device={selected ?? null}
                    server={devices.find((device) => device.role === 'server')}
                    onClose={close}
                />
            )}
            {open?.kind === 'delete' && selected && (
                <DeleteDevice key={selected.etag} device={selected} onClose={close} />
            )}
        </Card>
    );
}

/** A card with a part of `system.json` that is saved by itself. */
function SectionCard<T extends object>({
    title,
    description,
    section,
    initial,
    etag,
    children,
}: {
    title: string;
    description: string;
    section: 'domains' | 'auth' | 'maintenance';
    initial: T;
    etag: string;
    children: (draft: T, change: (changes: Partial<T>) => void) => ReactNode;
}) {
    const [draft, setDraft] = useState(initial);
    const action = useAction();
    return (
        <Card>
            <CardHeader>
                <CardTitle>{title}</CardTitle>
                <CardDescription>{description}</CardDescription>
            </CardHeader>
            <CardContent>
                <form
                    className="grid gap-4"
                    onSubmit={(event) => {
                        event.preventDefault();
                        action.run('put', `/admin/system/${section}`, { etag, value: draft });
                    }}
                >
                    {children(draft, (changes) => setDraft({ ...draft, ...changes }))}
                    <FailureNote failure={action.failure} />
                    <div>
                        <Button type="submit" disabled={action.isBusy}>
                            Save
                        </Button>
                    </div>
                </form>
            </CardContent>
        </Card>
    );
}

const SERVICES: Record<string, string> = {
    settings: 'Settings',
    app_store: 'App store',
    ai: 'AI chat',
    nas: 'Files (NAS)',
    photos: 'Photos',
    desktop: 'Web desktop',
    code: 'Code editor',
    identity: 'Sign-in (Pocket ID)',
    git: 'Git',
    projects: 'Projects',
    vault: 'Password vault',
    ntfy: 'Notifications',
};

function DomainFields({ name, value, onChange }: { name: string; value: DomainSet; onChange: (value: DomainSet) => void }) {
    return (
        <fieldset className="grid gap-x-4 gap-y-2 sm:grid-cols-[10rem_1fr_1fr] sm:items-center">
            <legend className="sr-only">{name}</legend>
            <span aria-hidden className="text-sm font-medium">
                {name}
            </span>
            <TextField
                label="Main domain"
                required
                value={value.canonical}
                onChange={(canonical) => onChange({ ...value, canonical })}
            />
            <ListField
                label="Other domains"
                value={value.additional}
                onChange={(additional) => onChange({ ...value, additional })}
            />
        </fieldset>
    );
}

function MaintenanceFields({ draft, change }: { draft: Maintenance; change: (changes: Partial<Maintenance>) => void }) {
    const retention = draft.presence_history_retention_days;
    return (
        <>
            <div className="grid gap-4 sm:grid-cols-3">
                <TextField
                    label="Vault backup, days"
                    type="number"
                    min={1}
                    required
                    hint="Warns when the newest .zip file is older."
                    value={String(draft.vault_zip_max_age_days)}
                    onChange={(days) => change({ vault_zip_max_age_days: Number(days) })}
                />
                <TextField
                    label="Nix store, days"
                    type="number"
                    min={1}
                    required
                    hint="Cleaning keeps everything newer than this."
                    value={String(draft.nix_gc_older_than_days)}
                    onChange={(days) => change({ nix_gc_older_than_days: Number(days) })}
                />
                <TextField
                    label="AI indexing, seconds"
                    type="number"
                    min={0}
                    required
                    hint="Indexing starts after this time without AI chat."
                    value={String(draft.ai_idle_index_delay_seconds)}
                    onChange={(seconds) => change({ ai_idle_index_delay_seconds: Number(seconds) })}
                />
            </div>
            <CheckField
                label="Keep the presence history forever"
                checked={retention === null}
                onChange={(isForever) => change({ presence_history_retention_days: isForever ? null : 365 })}
            />
            {retention !== null && (
                <TextField
                    label="Presence history, days"
                    type="number"
                    min={1}
                    required
                    className="sm:max-w-60"
                    hint="Older history is deleted for good."
                    value={String(retention)}
                    onChange={(days) => change({ presence_history_retention_days: Number(days) })}
                />
            )}
        </>
    );
}

function SecretsCard({ secrets }: { secrets: Record<string, boolean> }) {
    const [key, setKey] = useState<string | null>(null);
    const action = useAction();
    const close = () => setKey(null);
    return (
        <Card>
            <CardHeader>
                <CardTitle>System secrets</CardTitle>
                <CardDescription>A stored value cannot be read here, only replaced.</CardDescription>
            </CardHeader>
            <CardContent>
                <ul className="divide-y">
                    {Object.entries(secrets).map(([name, isStored]) => (
                        <li key={name} className="flex items-center justify-between gap-4 py-2">
                            <span className="grid gap-0.5">
                                <span className="font-mono text-sm break-all">{name}</span>
                                <span className="text-xs text-muted-foreground">
                                    {isStored ? 'Stored' : 'Not stored yet'}
                                </span>
                            </span>
                            <Button size="sm" variant="outline" onClick={() => setKey(name)}>
                                <KeyRound /> {isStored ? 'Replace' : 'Set'}
                            </Button>
                        </li>
                    ))}
                </ul>
            </CardContent>
            {key && (
                <SecretDialog
                    title={`Set ${key}`}
                    description="Services use the new value after their next deployment."
                    label="Value"
                    url={`/admin/secrets/${key}`}
                    action={action}
                    onClose={close}
                />
            )}
        </Card>
    );
}

export default function System(props: Props) {
    const { domains, auth, maintenance, etags, devices, secrets, health, health_error } = props;
    return (
        <Page title="System" description="The server, its devices and how it is reached.">
            <HealthCard health={health} error={health_error} maintenance={maintenance} />
            <DevicesCard devices={devices} />
            <SectionCard
                key={`maintenance ${etags.maintenance}`}
                title="Maintenance"
                description="When the server warns and cleans up."
                section="maintenance"
                initial={maintenance}
                etag={etags.maintenance}
            >
                {(draft, change) => <MaintenanceFields draft={draft} change={change} />}
            </SectionCard>
            <SectionCard
                key={`auth ${etags.auth}`}
                title="Cloudflare"
                description="After a new team domain, restart the web apps."
                section="auth"
                initial={auth}
                etag={etags.auth}
            >
                {(draft, change) => (
                    <div className="grid gap-4 sm:grid-cols-2">
                        <TextField
                            label="Team domain"
                            required
                            placeholder="your-team.cloudflareaccess.com"
                            value={draft.cloudflare_team_domain}
                            onChange={(domain) => change({ cloudflare_team_domain: domain })}
                        />
                        <TextField
                            label="Tunnel ID"
                            required
                            value={draft.cloudflare_tunnel_id}
                            onChange={(id) => change({ cloudflare_tunnel_id: id })}
                        />
                        <TextField
                            label="Reclaim seats after, days"
                            type="number"
                            min={1}
                            required
                            hint="A seat counts as inactive after this time without a sign-in."
                            value={String(draft.inactive_seat_reclaim_days)}
                            onChange={(days) => change({ inactive_seat_reclaim_days: Number(days) })}
                        />
                    </div>
                )}
            </SectionCard>
            <SectionCard
                key={`domains ${etags.domains}`}
                title="Domains"
                description="Separate several domains with commas. Every domain can be used once."
                section="domains"
                initial={domains}
                etag={etags.domains}
            >
                {(draft, change) => (
                    <>
                        <DomainFields name="Zones" value={draft.zones} onChange={(zones) => change({ zones })} />
                        {Object.entries(draft.services).map(([service, value]) => (
                            <DomainFields
                                key={service}
                                name={SERVICES[service] ?? service}
                                value={value}
                                onChange={(next) => change({ services: { ...draft.services, [service]: next } })}
                            />
                        ))}
                    </>
                )}
            </SectionCard>
            <SecretsCard secrets={secrets} />
        </Page>
    );
}
