import { Link } from '@inertiajs/react';
import { Pencil, Plus, Trash2 } from 'lucide-react';
import { useState } from 'react';

import { CheckField, FailureNote, FieldGroup, FormDialog, SelectBox, SelectField, TextField } from '@/components/form';
import { Page } from '@/components/page';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { useAction } from '@/hooks/use-action';
import { slug } from '@/lib/format';
import { FEATURES, type Features, type Group, type Inbox, type NasAccess, type User, type Versioned } from '@/lib/types';

type UserRow = Versioned<User> & { inboxes: Inbox[] };

type Props = {
    users: UserRow[];
    groups: Record<string, Group>;
    /** The roles that each project offers. */
    project_roles: Record<string, string[]>;
    /** IDs of deleted users that still have settings or apps. */
    orphans: string[];
};

const NEW_USER: User = {
    display_name: '',
    email: '',
    role: 'user',
    enabled: true,
    groups: [],
    features: Object.fromEntries(FEATURES.map(([key]) => [key, false])) as Features,
    shared_nas_access: {},
    ecosystem_roles: {},
};

/** Without the ID, the version and the inboxes. */
function toForm({ display_name, email, role, enabled, groups, features, shared_nas_access, ecosystem_roles }: User): User {
    return { display_name, email, role, enabled, groups, features, shared_nas_access, ecosystem_roles };
}

/** `list` with or without `item`. */
const toggled = (list: string[], item: string, isIn: boolean) =>
    isIn ? [...list, item].sort() : list.filter((other) => other !== item);

function without<T>(record: Record<string, T>, key: string): Record<string, T> {
    const { [key]: _, ...rest } = record;
    return rest;
}

const NAS_OPTIONS: { value: NasAccess | 'none'; label: string }[] = [
    { value: 'none', label: 'No access' },
    { value: 'read_only', label: 'Read only' },
    { value: 'read_write', label: 'Read and write' },
];

function UserDialog({
    user,
    groups,
    project_roles,
    onClose,
}: { user: UserRow | null; onClose: () => void } & Pick<Props, 'groups' | 'project_roles'>) {
    const [draft, setDraft] = useState(user ? toForm(user) : NEW_USER);
    const [id, setId] = useState<string | null>(null);
    const action = useAction();
    const newId = id ?? slug(draft.display_name);
    const change = (changes: Partial<User>) => setDraft({ ...draft, ...changes });

    const setGroup = (group: string, isIn: boolean) =>
        change({
            groups: toggled(draft.groups, group, isIn),
            // Access to the folder of a group needs its membership.
            shared_nas_access: isIn ? draft.shared_nas_access : without(draft.shared_nas_access, group),
        });

    const setNas = (group: string, access: NasAccess | 'none') => {
        const rest = without(draft.shared_nas_access, group);
        change({ shared_nas_access: access === 'none' ? rest : { ...rest, [group]: access } });
    };

    const setRole = (project: string, role: string, isIn: boolean) => {
        const roles = toggled(draft.ecosystem_roles[project] ?? [], role, isIn);
        const rest = without(draft.ecosystem_roles, project);
        change({ ecosystem_roles: roles.length === 0 ? rest : { ...rest, [project]: roles } });
    };

    const sharedFolders = draft.groups.filter((group) => groups[group]?.shared_nas);

    const save = () => {
        if (user) {
            action.run('put', `/admin/users/${user.id}`, { etag: user.etag, user: draft }, onClose);
        } else {
            action.run('post', '/admin/users', { id: newId, user: draft }, onClose);
        }
    };

    return (
        <FormDialog
            title={user ? `Edit ${user.display_name}` : 'Add a user'}
            submit={user ? 'Save' : 'Add'}
            action={action}
            onSubmit={save}
            onClose={onClose}
            className="sm:max-w-2xl"
        >
            <div className="grid gap-6">
                <div className="grid gap-4 sm:grid-cols-2">
                    <TextField
                        label="Name"
                        required
                        value={draft.display_name}
                        onChange={(display_name) => change({ display_name })}
                    />
                    <TextField
                        label="Email address"
                        type="email"
                        required
                        hint="They sign in with this address."
                        value={draft.email}
                        onChange={(email) => change({ email })}
                    />
                    {!user && (
                        <TextField
                            label="ID"
                            required
                            hint="Used for the Linux account. It cannot be changed later."
                            value={newId}
                            onChange={setId}
                        />
                    )}
                    <SelectField
                        label="Role"
                        value={draft.role}
                        options={[
                            { value: 'user', label: 'User' },
                            { value: 'admin', label: 'Admin' },
                        ]}
                        onChange={(role) => change({ role })}
                    />
                </div>
                <CheckField
                    label="Enabled"
                    hint="A disabled user keeps all data, but cannot sign in anywhere."
                    checked={draft.enabled}
                    onChange={(enabled) => change({ enabled })}
                />
                <FieldGroup legend="Features">
                    <div className="grid gap-3 sm:grid-cols-2">
                        {FEATURES.map(([key, name]) => (
                            <CheckField
                                key={key}
                                label={name}
                                checked={draft.features[key]}
                                onChange={(isOn) => change({ features: { ...draft.features, [key]: isOn } })}
                            />
                        ))}
                    </div>
                </FieldGroup>
                <FieldGroup legend="Groups">
                    <div className="grid gap-3 sm:grid-cols-2">
                        {Object.entries(groups).map(([group, { display_name }]) => (
                            <CheckField
                                key={group}
                                label={display_name}
                                checked={draft.groups.includes(group)}
                                onChange={(isIn) => setGroup(group, isIn)}
                            />
                        ))}
                    </div>
                </FieldGroup>
                {sharedFolders.length > 0 && (
                    <FieldGroup legend="Shared folders">
                        {sharedFolders.map((group) => {
                            const name = groups[group]?.display_name ?? group;
                            return (
                                <div key={group} className="flex items-center justify-between gap-4 text-sm">
                                    {name}
                                    <SelectBox
                                        label={`Access to the folder of ${name}`}
                                        className="w-44"
                                        value={draft.shared_nas_access[group] ?? 'none'}
                                        options={NAS_OPTIONS}
                                        onChange={(access) => setNas(group, access)}
                                    />
                                </div>
                            );
                        })}
                    </FieldGroup>
                )}
                {Object.entries(project_roles).map(([project, roles]) => (
                    <FieldGroup key={project} legend={`Roles in ${project}`}>
                        <div className="flex flex-wrap gap-x-6 gap-y-3">
                            {roles.map((role) => (
                                <CheckField
                                    key={role}
                                    label={role}
                                    checked={draft.ecosystem_roles[project]?.includes(role) ?? false}
                                    onChange={(isIn) => setRole(project, role, isIn)}
                                />
                            ))}
                        </div>
                    </FieldGroup>
                ))}
            </div>
        </FormDialog>
    );
}

function DeleteDialog({ user, onClose }: { user: UserRow; onClose: () => void }) {
    const action = useAction();
    return (
        <FormDialog
            title={`Delete ${user.display_name}?`}
            description="This also deletes their stored passwords. To only take away access for now, edit the user and turn off Enabled."
            submit="Delete"
            isDangerous
            action={action}
            onSubmit={() => action.run('delete', `/admin/users/${user.id}`, { etag: user.etag }, onClose)}
            onClose={onClose}
        />
    );
}

function Orphans({ ids }: { ids: string[] }) {
    const action = useAction();
    return (
        <>
            <Alert>
                <AlertTitle>There are leftovers of deleted users</AlertTitle>
                <AlertDescription>
                    <p>Settings or apps are still stored for {ids.join(', ')}.</p>
                    <Button
                        size="sm"
                        variant="outline"
                        className="mt-1"
                        disabled={action.isBusy}
                        onClick={() => action.run('post', '/admin/orphans/prune')}
                    >
                        Remove leftovers
                    </Button>
                </AlertDescription>
            </Alert>
            <FailureNote failure={action.failure} />
        </>
    );
}

export default function Users({ users, groups, project_roles, orphans }: Props) {
    const [open, setOpen] = useState<{ kind: 'edit' | 'delete'; id: string } | { kind: 'add' } | null>(null);
    const close = () => setOpen(null);
    const selected = open && 'id' in open ? users.find((user) => user.id === open.id) : undefined;

    return (
        <Page
            title="Users"
            description="Who can use the homelab, and what they can use."
            actions={
                <Button onClick={() => setOpen({ kind: 'add' })}>
                    <Plus /> Add user
                </Button>
            }
        >
            {orphans.length > 0 && <Orphans ids={orphans} />}
            <Card className="overflow-x-auto py-0">
                <table className="w-full text-sm">
                    <thead className="border-b text-left text-xs text-muted-foreground">
                        <tr>
                            <th className="px-6 py-3 font-medium">Name</th>
                            <th className="px-3 py-3 font-medium">Groups</th>
                            <th className="px-3 py-3 font-medium">Features</th>
                            <th className="px-6 py-3">
                                <span className="sr-only">Actions</span>
                            </th>
                        </tr>
                    </thead>
                    <tbody className="divide-y">
                        {users.map((user) => (
                            <tr key={user.id} className="align-top">
                                <td className="px-6 py-3">
                                    <span className="flex flex-wrap items-center gap-2 font-medium">
                                        <Link href={`/?user=${user.id}`} className="hover:underline">
                                            {user.display_name}
                                        </Link>
                                        {user.role === 'admin' && <Badge variant="secondary">Admin</Badge>}
                                        {!user.enabled && <Badge variant="outline">Disabled</Badge>}
                                    </span>
                                    <span className="text-xs text-muted-foreground">{user.email}</span>
                                </td>
                                <td className="px-3 py-3 text-muted-foreground">
                                    {user.groups.map((group) => groups[group]?.display_name ?? group).join(', ') || '–'}
                                </td>
                                <td className="px-3 py-3 text-muted-foreground">
                                    {FEATURES.filter(([key]) => user.features[key])
                                        .map(([, name]) => name)
                                        .join(', ') || '–'}
                                </td>
                                <td className="px-6 py-2 text-right whitespace-nowrap">
                                    <Button
                                        size="icon"
                                        variant="ghost"
                                        aria-label={`Edit ${user.display_name}`}
                                        onClick={() => setOpen({ kind: 'edit', id: user.id })}
                                    >
                                        <Pencil />
                                    </Button>
                                    <Button
                                        size="icon"
                                        variant="ghost"
                                        aria-label={`Delete ${user.display_name}`}
                                        onClick={() => setOpen({ kind: 'delete', id: user.id })}
                                    >
                                        <Trash2 />
                                    </Button>
                                </td>
                            </tr>
                        ))}
                    </tbody>
                </table>
            </Card>
            {(open?.kind === 'add' || (open?.kind === 'edit' && selected)) && (
                <UserDialog
                    key={selected?.etag}
                    user={selected ?? null}
                    groups={groups}
                    project_roles={project_roles}
                    onClose={close}
                />
            )}
            {open?.kind === 'delete' && selected && (
                <DeleteDialog key={selected.etag} user={selected} onClose={close} />
            )}
        </Page>
    );
}
