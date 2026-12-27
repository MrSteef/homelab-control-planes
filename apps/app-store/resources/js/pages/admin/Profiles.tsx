import { Check, CircleUser, History, Pencil, Plus, RefreshCw, Trash2, X } from 'lucide-react';
import { type ReactNode, useId, useState } from 'react';

import { FailureNote, FormDialog, SelectBox, TextField } from '@/components/form';
import { Page } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { useAction } from '@/hooks/use-action';
import { type Fetched, useFetch } from '@/hooks/use-fetch';
import { useSearch } from '@/hooks/use-search';
import { slug } from '@/lib/format';
import { isPackageName } from '@/lib/packages';
import type { UserOption, Versioned } from '@/lib/types';
import { cn } from '@/lib/utils';

type Status = 'in_sync' | 'outdated_default' | 'user_override';

type Member = Versioned<UserOption> & {
    status: Status;
    /** Chosen by the user. */
    add: string[];
    remove: string[];
    /** Changes to the profile that the user did not get. */
    missed_add: string[];
    missed_remove: string[];
};

type Profile = Versioned<{ display_name: string; packages: string[] }> & {
    is_default: boolean;
    users: Member[];
};

/** How the catalog calls the packages that it knows, by attribute name. */
type Names = Record<string, string>;

type Props = { profiles: Profile[]; names: Names; default_etag: string };

type CascadeMode = 'profile_only' | 'sync_base' | 'force_sync';

/** Display names of the users that a change would reach. */
type Preview = Record<CascadeMode, { changed: string[]; overruled: string[] }>;

const STATUSES: Record<Status, { name: string; hint: string; icon: typeof Check; className: string }> = {
    in_sync: {
        name: 'In sync',
        hint: 'Same as the profile',
        icon: Check,
        className: 'text-muted-foreground',
    },
    outdated_default: {
        name: 'Outdated default',
        hint: 'The profile changed, but this user still has the old default',
        icon: History,
        className: 'bg-amber-500/15',
    },
    user_override: {
        name: 'User override',
        hint: 'The user added or removed apps',
        icon: CircleUser,
        className: 'bg-blue-500/15',
    },
};

const MODES: { value: CascadeMode; name: string; hint: string }[] = [
    {
        value: 'sync_base',
        name: 'Update users, keep their own choices',
        hint: 'Everyone on this profile gets the change, except where they chose something themselves.',
    },
    {
        value: 'profile_only',
        name: 'Only change the profile',
        hint: 'Current users keep what they have. They show up as "Outdated default" below.',
    },
    {
        value: 'force_sync',
        name: 'Update users and overwrite their choices',
        hint: 'Everyone on this profile gets the change. Their own choices about these apps are removed.',
    },
];

function describe({ changed, overruled }: Preview[CascadeMode]): string {
    const count = changed.length === 1 ? '1 user' : `${changed.length} users`;
    const who = changed.length > 0 ? `Changes the apps of ${count}: ${changed.join(', ')}.` : 'Changes nobody’s apps.';
    return overruled.length > 0 ? `${who} Overrules the choice of ${overruled.join(', ')}.` : who;
}

function ModeChoice({
    mode,
    preview,
    onChange,
}: {
    mode: CascadeMode;
    preview: Fetched<Preview>;
    onChange: (mode: CascadeMode) => void;
}) {
    const name = useId();
    return (
        <fieldset className="grid gap-2">
            <legend className="sr-only">What to do with the users of this profile</legend>
            {MODES.map((option) => (
                <label
                    key={option.value}
                    className="flex cursor-pointer items-start gap-3 rounded-md border p-3 has-checked:border-primary has-checked:bg-accent/50 has-focus-visible:ring-[3px] has-focus-visible:ring-ring/50"
                >
                    <input
                        type="radio"
                        name={name}
                        value={option.value}
                        checked={mode === option.value}
                        onChange={() => onChange(option.value)}
                        className="mt-1 accent-primary outline-none"
                    />
                    <span className="grid gap-1">
                        <span className="text-sm font-medium">{option.name}</span>
                        <span className="text-xs text-muted-foreground">{option.hint}</span>
                        <span className="text-xs">
                            {preview.data ? describe(preview.data[option.value]) : 'Counting users…'}
                        </span>
                    </span>
                </label>
            ))}
            <FailureNote failure={preview.failure} />
        </fieldset>
    );
}

function Pill({ sign, children, title }: { sign: '+' | '-'; children: ReactNode; title: string }) {
    return (
        <Badge
            variant="outline"
            title={title}
            className={sign === '+' ? 'border-emerald-600/40 bg-emerald-500/10' : 'border-red-600/40 bg-red-500/10'}
        >
            {/* A minus is as wide as a plus. */}
            {sign === '+' ? '+' : '\u2212'}
            {children}
        </Badge>
    );
}

function PackageEditor({
    packages,
    names,
    onName,
    onChange,
}: {
    packages: string[];
    names: Names;
    onName: (attr: string, name: string) => void;
    onChange: (packages: string[]) => void;
}) {
    const id = useId();
    const [query, setQuery] = useState('');
    const found = useSearch(query);
    const text = query.trim();
    const suggestions = text ? (found.data ?? []).filter((app) => !packages.includes(app.attr)).slice(0, 5) : [];
    const canAddText =
        isPackageName(text) && !packages.includes(text) && !suggestions.some((app) => app.attr === text);

    const add = (attr: string, name?: string) => {
        onChange([...packages, attr].sort());
        if (name) {
            onName(attr, name);
        }
        setQuery('');
    };

    return (
        <div className="grid gap-3">
            <Label htmlFor={id}>Apps</Label>
            {packages.length === 0 && <p className="text-sm text-muted-foreground">This profile has no apps yet.</p>}
            <ul className="flex flex-wrap gap-1.5">
                {packages.map((attr) => (
                    <li key={attr} className="flex items-center gap-1 rounded-md border py-0.5 pr-0.5 pl-2 text-sm">
                        <span title={attr}>{names[attr] ?? attr}</span>
                        <button
                            type="button"
                            aria-label={`Remove ${names[attr] ?? attr}`}
                            onClick={() => onChange(packages.filter((other) => other !== attr))}
                            className="rounded-sm p-1 text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50"
                        >
                            <X className="size-3.5" />
                        </button>
                    </li>
                ))}
            </ul>
            <Input
                id={id}
                type="search"
                placeholder="Search apps, or type a Nixpkgs name"
                autoCapitalize="off"
                autoComplete="off"
                spellCheck={false}
                value={query}
                onChange={(event) => setQuery(event.currentTarget.value)}
                onKeyDown={(event) => {
                    // It would save the form.
                    if (event.key === 'Enter') {
                        event.preventDefault();
                    }
                }}
            />
            {(suggestions.length > 0 || canAddText) && (
                <ul className="grid gap-1">
                    {suggestions.map((app) => (
                        <li key={app.attr}>
                            <Suggestion name={app.name} hint={app.description} onAdd={() => add(app.attr, app.name)} />
                        </li>
                    ))}
                    {canAddText && (
                        <li>
                            <Suggestion name={text} hint="Exactly this name from Nixpkgs" onAdd={() => add(text)} />
                        </li>
                    )}
                </ul>
            )}
        </div>
    );
}

function Suggestion({ name, hint, onAdd }: { name: string; hint: string; onAdd: () => void }) {
    return (
        <Button type="button" variant="ghost" size="sm" className="w-full min-w-0 justify-start" onClick={onAdd}>
            <Plus />
            {name}
            <span className="truncate font-normal text-muted-foreground">{hint}</span>
        </Button>
    );
}

/** Mounted when it is needed, so that the numbers belong to the final list. */
function ConfirmDialog({
    profile,
    name,
    packages,
    names,
    onClose,
}: {
    profile: Profile;
    name: string;
    packages: string[];
    names: Names;
    onClose: () => void;
}) {
    const [mode, setMode] = useState<CascadeMode>('sync_base');
    const action = useAction();
    const preview = useFetch<Preview>(
        `/admin/profiles/${profile.id}/preview?packages=${encodeURIComponent(packages.join(','))}`,
    );
    const added = packages.filter((attr) => !profile.packages.includes(attr));
    const removed = profile.packages.filter((attr) => !packages.includes(attr));
    return (
        <FormDialog
            title="What about the current users?"
            submit="Save"
            action={action}
            onSubmit={() => {
                const body = { etag: profile.etag, display_name: name, packages, mode };
                action.run('put', `/admin/profiles/${profile.id}`, body, onClose);
            }}
            onClose={onClose}
        >
            <div className="flex flex-wrap items-center gap-1.5 text-sm">
                You change {profile.display_name}:
                {added.map((attr) => (
                    <Pill key={attr} sign="+" title={attr}>
                        {names[attr] ?? attr}
                    </Pill>
                ))}
                {removed.map((attr) => (
                    <Pill key={attr} sign="-" title={attr}>
                        {names[attr] ?? attr}
                    </Pill>
                ))}
            </div>
            <ModeChoice mode={mode} preview={preview} onChange={setMode} />
        </FormDialog>
    );
}

function ProfileDialog({
    profile,
    names,
    onClose,
}: {
    /** `null` to add one. */
    profile: Profile | null;
    names: Names;
    onClose: () => void;
}) {
    const [name, setName] = useState(profile?.display_name ?? '');
    const [id, setId] = useState<string | null>(null);
    const [packages, setPackages] = useState(profile?.packages ?? []);
    /** With those of the apps that were found by searching. */
    const [known, setKnown] = useState(names);
    const [isConfirming, setIsConfirming] = useState(false);
    const action = useAction();
    const newId = id ?? slug(name);
    const isChanged = profile !== null && packages.join() !== profile.packages.join();

    const save = () => {
        if (!profile) {
            action.run('post', '/admin/profiles', { id: newId, display_name: name, packages }, onClose);
        } else if (isChanged) {
            setIsConfirming(true);
        } else {
            // Without changed packages there is nothing to cascade.
            const body = { etag: profile.etag, display_name: name, packages, mode: 'profile_only' };
            action.run('put', `/admin/profiles/${profile.id}`, body, onClose);
        }
    };

    if (profile && isConfirming) {
        return <ConfirmDialog profile={profile} name={name} packages={packages} names={known} onClose={onClose} />;
    }

    return (
        <FormDialog
            title={profile ? `Edit ${profile.display_name}` : 'Add a profile'}
            submit={!profile ? 'Add' : isChanged ? 'Next' : 'Save'}
            action={action}
            onSubmit={save}
            onClose={onClose}
        >
            <div className="grid gap-4">
                <TextField label="Name" required value={name} onChange={setName} />
                {!profile && (
                    <TextField label="ID" required hint="It cannot be changed later." value={newId} onChange={setId} />
                )}
                <PackageEditor
                    packages={packages}
                    names={known}
                    onName={(attr, appName) => setKnown({ ...known, [attr]: appName })}
                    onChange={setPackages}
                />
            </div>
        </FormDialog>
    );
}

function DeleteDialog({ profile, onClose }: { profile: Profile; onClose: () => void }) {
    const action = useAction();
    return (
        <FormDialog
            title={`Delete ${profile.display_name}?`}
            description="This is only possible when no user has the profile and it is not the default."
            submit="Delete"
            isDangerous
            action={action}
            onSubmit={() => action.run('delete', `/admin/profiles/${profile.id}`, { etag: profile.etag }, onClose)}
            onClose={onClose}
        />
    );
}

function StatusCell({ member, names }: { member: Member; names: Names }) {
    const isOutdated = member.missed_add.length + member.missed_remove.length > 0;
    // Someone can have both.
    const statuses: Status[] =
        member.status === 'user_override' && isOutdated ? ['user_override', 'outdated_default'] : [member.status];
    const nameOf = (attr: string) => names[attr] ?? attr;
    const missed = [
        ...member.missed_add.map((attr) => `${nameOf(attr)} was added`),
        ...member.missed_remove.map((attr) => `${nameOf(attr)} was removed`),
    ];
    return (
        <>
            <td className="px-3 py-2 align-top">
                <div className="flex flex-wrap gap-1.5">
                    {statuses.map((key) => {
                        const status = STATUSES[key];
                        return (
                            <Badge key={key} variant="outline" title={status.hint} className={status.className}>
                                <status.icon />
                                {status.name}
                            </Badge>
                        );
                    })}
                </div>
            </td>
            <td className="px-3 py-2 align-top">
                <div className="flex flex-wrap gap-1.5">
                    {member.add.map((attr) => (
                        <Pill key={attr} sign="+" title={`Added by the user: ${attr}`}>
                            {nameOf(attr)}
                        </Pill>
                    ))}
                    {member.remove.map((attr) => (
                        <Pill key={attr} sign="-" title={`Removed by the user: ${attr}`}>
                            {nameOf(attr)}
                        </Pill>
                    ))}
                </div>
                {missed.length > 0 && (
                    <p className="mt-1 text-xs text-muted-foreground">Not updated: {missed.join(', ')}</p>
                )}
            </td>
        </>
    );
}

function DeviationMatrix({ profile, profiles, names }: { profile: Profile; profiles: Profile[]; names: Names }) {
    const action = useAction();
    if (profile.users.length === 0) {
        return <p className="text-sm text-muted-foreground">Nobody has this profile.</p>;
    }
    return (
        <div className="grid gap-4">
            <FailureNote failure={action.failure} />
            <div className="relative overflow-x-auto rounded-md border">
                <table className="w-full text-sm">
                    <thead className="border-b text-left text-xs text-muted-foreground">
                        <tr>
                            <th className="px-3 py-2 font-medium">User</th>
                            <th className="px-3 py-2 font-medium">Status</th>
                            <th className="w-full px-3 py-2 font-medium">Differences</th>
                            <th className="px-3 py-2 font-medium">Profile</th>
                            <th className="px-3 py-2">
                                <span className="sr-only">Actions</span>
                            </th>
                        </tr>
                    </thead>
                    <tbody className="divide-y">
                        {profile.users.map((member) => (
                            <tr key={member.id}>
                                <th scope="row" className="px-3 py-2 text-left align-top font-medium whitespace-nowrap">
                                    {member.display_name}
                                    {!member.enabled && (
                                        <span className="block text-xs font-normal text-muted-foreground">Disabled</span>
                                    )}
                                </th>
                                <StatusCell member={member} names={names} />
                                <td className="px-3 py-2 align-top">
                                    <SelectBox
                                        label={`Profile of ${member.display_name}`}
                                        className="w-48"
                                        value={profile.id}
                                        options={profiles.map(({ id, display_name }) => ({
                                            value: id,
                                            label: display_name,
                                        }))}
                                        onChange={(id) =>
                                            id !== profile.id &&
                                            action.run('post', `/admin/profiles/${id}/users/${member.id}`, {
                                                etag: member.etag,
                                            })
                                        }
                                    />
                                </td>
                                <td className="px-3 py-2 align-top">
                                    <Button
                                        size="sm"
                                        variant="outline"
                                        disabled={action.isBusy || member.status === 'in_sync'}
                                        aria-label={`Sync ${member.display_name} to the profile`}
                                        onClick={() =>
                                            action.run('post', `/admin/profiles/${profile.id}/users/${member.id}/sync`, {
                                                etag: member.etag,
                                            })
                                        }
                                    >
                                        <RefreshCw /> Sync to profile
                                    </Button>
                                </td>
                            </tr>
                        ))}
                    </tbody>
                </table>
            </div>
        </div>
    );
}

function Legend() {
    return (
        <ul className="flex flex-wrap gap-x-6 gap-y-2 text-xs">
            {Object.entries(STATUSES).map(([key, status]) => (
                <li key={key} className="flex items-center gap-2">
                    <span className={cn('grid size-6 place-items-center rounded-sm border', status.className)}>
                        <status.icon className="size-3.5" />
                    </span>
                    <span>
                        {status.name}
                        <span className="text-muted-foreground">: {status.hint}</span>
                    </span>
                </li>
            ))}
        </ul>
    );
}

export default function Profiles({ profiles, names, default_etag }: Props) {
    const [open, setOpen] = useState<{ kind: 'edit' | 'delete'; id: string } | { kind: 'add' } | null>(null);
    const makeDefault = useAction();
    const close = () => setOpen(null);
    const selected = open && 'id' in open ? profiles.find((profile) => profile.id === open.id) : undefined;

    return (
        <Page
            title="App profiles"
            description="Apps that users start with, and where users differ from them."
            actions={
                <Button onClick={() => setOpen({ kind: 'add' })}>
                    <Plus /> Add profile
                </Button>
            }
        >
            <Legend />
            <FailureNote failure={makeDefault.failure} />
            {profiles.map((profile) => (
                <Card key={profile.id}>
                    <CardHeader className="flex-row flex-wrap items-start justify-between gap-4">
                        <div className="grid gap-1.5">
                            <CardTitle className="flex items-center gap-2">
                                {profile.display_name}
                                {profile.is_default && <Badge variant="secondary">Default for new users</Badge>}
                            </CardTitle>
                            <CardDescription>
                                {profile.packages.map((attr) => names[attr] ?? attr).join(' · ') || 'No apps'}
                            </CardDescription>
                        </div>
                        <div className="flex">
                            {!profile.is_default && (
                                <Button
                                    size="sm"
                                    variant="ghost"
                                    disabled={makeDefault.isBusy}
                                    onClick={() =>
                                        makeDefault.run('put', '/admin/default-profile', {
                                            etag: default_etag,
                                            profile: profile.id,
                                        })
                                    }
                                >
                                    Make default
                                </Button>
                            )}
                            <Button
                                size="icon"
                                variant="ghost"
                                aria-label={`Edit ${profile.display_name}`}
                                onClick={() => setOpen({ kind: 'edit', id: profile.id })}
                            >
                                <Pencil />
                            </Button>
                            <Button
                                size="icon"
                                variant="ghost"
                                aria-label={`Delete ${profile.display_name}`}
                                onClick={() => setOpen({ kind: 'delete', id: profile.id })}
                            >
                                <Trash2 />
                            </Button>
                        </div>
                    </CardHeader>
                    <CardContent>
                        <DeviationMatrix profile={profile} profiles={profiles} names={names} />
                    </CardContent>
                </Card>
            ))}
            {(open?.kind === 'add' || (open?.kind === 'edit' && selected)) && (
                <ProfileDialog key={selected?.etag} profile={selected ?? null} names={names} onClose={close} />
            )}
            {open?.kind === 'delete' && selected && (
                <DeleteDialog key={selected.etag} profile={selected} onClose={close} />
            )}
        </Page>
    );
}
