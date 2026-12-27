import { Check, CircleUser, History, Pencil, Plus, RefreshCw, Trash2 } from 'lucide-react';
import { useId, useState } from 'react';

import { FailureNote, FormDialog, SelectBox, TextField } from '@/components/form';
import { Page } from '@/components/page';
import { SettingSelect } from '@/components/setting-select';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Label } from '@/components/ui/label';
import { useAction } from '@/hooks/use-action';
import { slug } from '@/lib/format';
import { SETTING_KEYS, SETTING_NAMES, settingLabel } from '@/lib/settings';
import type { SettingKey, SettingsValues, UserOption, Versioned } from '@/lib/types';
import { cn } from '@/lib/utils';

type Status = 'in_sync' | 'outdated_default' | 'user_override';

type Deviation = {
    key: SettingKey;
    status: Status;
    profile_value: { value: SettingsValues[SettingKey] };
    effective_value: { value: SettingsValues[SettingKey] };
};

type Member = Versioned<UserOption> & { settings: Deviation[] };

type Profile = Versioned<{ display_name: string; values: SettingsValues }> & {
    is_default: boolean;
    users: Member[];
};

type Props = { profiles: Profile[]; default_etag: string };

type CascadeMode = 'profile_only' | 'sync_base' | 'force_sync';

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
        hint: 'Chosen by the user',
        icon: CircleUser,
        className: 'bg-blue-500/15',
    },
};

const MODES: { value: CascadeMode; name: string; hint: string }[] = [
    {
        value: 'sync_base',
        name: 'Update users, keep their own choices',
        hint: 'Everyone on this profile gets the new values, except where they chose something themselves.',
    },
    {
        value: 'profile_only',
        name: 'Only change the profile',
        hint: 'Current users keep what they have. They show up as "Outdated default" below.',
    },
    {
        value: 'force_sync',
        name: 'Update users and overwrite their choices',
        hint: 'Everyone on this profile gets the new values. Their own choices for these settings are removed.',
    },
];

function ModeChoice({ mode, onChange }: { mode: CascadeMode; onChange: (mode: CascadeMode) => void }) {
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
                    </span>
                </label>
            ))}
        </fieldset>
    );
}

function ProfileDialog({
    profile,
    template,
    onClose,
}: {
    /** `null` to add one. */
    profile: Profile | null;
    template: SettingsValues;
    onClose: () => void;
}) {
    const before = profile?.values ?? template;
    const [name, setName] = useState(profile?.display_name ?? '');
    const [id, setId] = useState<string | null>(null);
    const [values, setValues] = useState(before);
    const [mode, setMode] = useState<CascadeMode>('sync_base');
    const [isConfirming, setIsConfirming] = useState(false);
    const action = useAction();
    const newId = id ?? slug(name);
    const changed = SETTING_KEYS.filter((key) => values[key] !== before[key]);

    const save = () => {
        if (!profile) {
            action.run('post', '/admin/profiles', { id: newId, display_name: name, values }, onClose);
        } else if (changed.length > 0 && !isConfirming) {
            setIsConfirming(true);
        } else {
            const body = { etag: profile.etag, display_name: name, values, mode };
            action.run('put', `/admin/profiles/${profile.id}`, body, onClose);
        }
    };

    if (isConfirming) {
        return (
            <FormDialog
                key="mode"
                title="What about the current users?"
                description={
                    <>
                        You changed{' '}
                        {changed.map((key) => `${SETTING_NAMES[key]} to ${settingLabel(key, values[key])}`).join(', ')}.{' '}
                        {profile?.users.length === 1 ? '1 user has' : `${profile?.users.length ?? 0} users have`} this profile.
                    </>
                }
                submit="Save"
                action={action}
                onSubmit={save}
                onClose={onClose}
            >
                <ModeChoice mode={mode} onChange={setMode} />
            </FormDialog>
        );
    }

    return (
        <FormDialog
            title={profile ? `Edit ${profile.display_name}` : 'Add a profile'}
            submit={!profile ? 'Add' : changed.length > 0 ? 'Next' : 'Save'}
            action={action}
            onSubmit={save}
            onClose={onClose}
        >
            <div className="grid gap-4">
                <TextField label="Name" required value={name} onChange={setName} />
                {!profile && (
                    <TextField label="ID" required hint="It cannot be changed later." value={newId} onChange={setId} />
                )}
                <div className="grid gap-4 sm:grid-cols-2">
                    {SETTING_KEYS.map((key) => (
                        <div key={key} className="grid gap-2">
                            <Label htmlFor={`profile-${key}`}>{SETTING_NAMES[key]}</Label>
                            <SettingSelect
                                id={`profile-${key}`}
                                name={key}
                                value={values[key]}
                                onChange={(value) => setValues({ ...values, [key]: value })}
                            />
                        </div>
                    ))}
                </div>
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

function DeviationCell({ setting, isBusy, onSync }: { setting: Deviation; isBusy: boolean; onSync: () => void }) {
    const status = STATUSES[setting.status];
    const profileValue = settingLabel(setting.key, setting.profile_value.value);
    return (
        <td className={cn('px-3 py-2 align-top', status.className)}>
            <span className="flex items-center gap-1.5 whitespace-nowrap" title={status.hint}>
                <status.icon className="size-3.5 shrink-0" />
                <span className="sr-only">{status.name}:</span>
                {settingLabel(setting.key, setting.effective_value.value)}
            </span>
            {setting.status !== 'in_sync' && (
                <button
                    type="button"
                    disabled={isBusy}
                    onClick={onSync}
                    className="mt-0.5 rounded-xs text-xs whitespace-nowrap text-muted-foreground underline underline-offset-2 hover:text-foreground"
                >
                    Sync to {profileValue}
                </button>
            )}
        </td>
    );
}

function DeviationMatrix({ profile, profiles }: { profile: Profile; profiles: Profile[] }) {
    const action = useAction();
    if (profile.users.length === 0) {
        return <p className="text-sm text-muted-foreground">Nobody has this profile.</p>;
    }
    const sync = (member: Member, key?: SettingKey) =>
        action.run('post', `/admin/profiles/${profile.id}/users/${member.id}/sync`, { etag: member.etag, key });

    return (
        <div className="grid gap-4">
            <FailureNote failure={action.failure} />
            <div className="overflow-x-auto rounded-md border">
                <table className="w-full text-sm">
                    <thead className="border-b text-left text-xs text-muted-foreground">
                        <tr>
                            <th className="px-3 py-2 font-medium">User</th>
                            {SETTING_KEYS.map((key) => (
                                <th key={key} className="px-3 py-2 font-medium">
                                    {SETTING_NAMES[key]}
                                </th>
                            ))}
                            <th className="px-3 py-2 font-medium">Profile</th>
                        </tr>
                    </thead>
                    <tbody className="divide-y">
                        {profile.users.map((member) => (
                            <tr key={member.id}>
                                <th scope="row" className="px-3 py-2 text-left align-top font-medium whitespace-nowrap">
                                    {member.display_name}
                                    {member.settings.some((setting) => setting.status !== 'in_sync') && (
                                        <Button
                                            size="icon"
                                            variant="ghost"
                                            className="ml-1 size-6"
                                            disabled={action.isBusy}
                                            aria-label={`Sync all settings of ${member.display_name} to the profile`}
                                            title="Sync all settings to the profile"
                                            onClick={() => sync(member)}
                                        >
                                            <RefreshCw className="size-3.5" />
                                        </Button>
                                    )}
                                    {!member.enabled && (
                                        <span className="block text-xs font-normal text-muted-foreground">Disabled</span>
                                    )}
                                </th>
                                {member.settings.map((setting) => (
                                    <DeviationCell
                                        key={setting.key}
                                        setting={setting}
                                        isBusy={action.isBusy}
                                        onSync={() => sync(member, setting.key)}
                                    />
                                ))}
                                <td className="px-3 py-2">
                                    <SelectBox
                                        label={`Profile of ${member.display_name}`}
                                        className="w-40"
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

export default function Profiles({ profiles, default_etag }: Props) {
    const [open, setOpen] = useState<{ kind: 'edit' | 'delete'; id: string } | { kind: 'add' } | null>(null);
    const makeDefault = useAction();
    const close = () => setOpen(null);
    const selected = open && 'id' in open ? profiles.find((profile) => profile.id === open.id) : undefined;
    const template = profiles.find((profile) => profile.is_default)?.values;

    return (
        <Page
            title="Settings profiles"
            description="Default settings that users start from, and where users differ from them."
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
                                {SETTING_KEYS.map((key) => settingLabel(key, profile.values[key])).join(' · ')}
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
                        <DeviationMatrix profile={profile} profiles={profiles} />
                    </CardContent>
                </Card>
            ))}
            {template && (open?.kind === 'add' || (open?.kind === 'edit' && selected)) && (
                <ProfileDialog
                    key={selected?.etag}
                    profile={selected ?? null}
                    template={template}
                    onClose={close}
                />
            )}
            {open?.kind === 'delete' && selected && (
                <DeleteDialog key={selected.etag} profile={selected} onClose={close} />
            )}
        </Page>
    );
}
