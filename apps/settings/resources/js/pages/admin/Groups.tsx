import { Pencil, Plus, Trash2 } from 'lucide-react';
import { useState } from 'react';

import { CheckField, FormDialog, TextField } from '@/components/form';
import { Page } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { useAction } from '@/hooks/use-action';
import { slug } from '@/lib/format';
import type { Group, Versioned } from '@/lib/types';

type GroupRow = Versioned<Group> & {
    /** Names of the users in it. */
    members: string[];
};

const NEW_GROUP: Group = { display_name: '', shared_nas: false, shared_ai_index: false, home_sensors_mcp: false };

const PERMISSIONS = [
    ['shared_nas', 'Shared folder', 'A folder on the NAS. Access is set for each user.'],
    ['shared_ai_index', 'AI search', 'AI chat can search the shared files of this group.'],
    ['home_sensors_mcp', 'Home sensors', 'AI chat can read the sensors in the house.'],
] as const;

function GroupDialog({ group, onClose }: { group: GroupRow | null; onClose: () => void }) {
    const [draft, setDraft] = useState<Group>(() => {
        const { display_name, shared_nas, shared_ai_index, home_sensors_mcp } = group ?? NEW_GROUP;
        return { display_name, shared_nas, shared_ai_index, home_sensors_mcp };
    });
    const [id, setId] = useState<string | null>(null);
    const action = useAction();
    const newId = id ?? slug(draft.display_name);

    const save = () => {
        if (group) {
            action.run('put', `/admin/groups/${group.id}`, { etag: group.etag, group: draft }, onClose);
        } else {
            action.run('post', '/admin/groups', { id: newId, group: draft }, onClose);
        }
    };

    return (
        <FormDialog
            title={group ? `Edit ${group.display_name}` : 'Add a group'}
            submit={group ? 'Save' : 'Add'}
            action={action}
            onSubmit={save}
            onClose={onClose}
        >
            <div className="grid gap-4">
                <TextField
                    label="Name"
                    required
                    value={draft.display_name}
                    onChange={(display_name) => setDraft({ ...draft, display_name })}
                />
                {!group && (
                    <TextField
                        label="ID"
                        required
                        hint="It cannot be changed later."
                        value={newId}
                        onChange={setId}
                    />
                )}
                {PERMISSIONS.map(([key, name, hint]) => (
                    <CheckField
                        key={key}
                        label={name}
                        hint={hint}
                        checked={draft[key]}
                        onChange={(isOn) => setDraft({ ...draft, [key]: isOn })}
                    />
                ))}
            </div>
        </FormDialog>
    );
}

function DeleteDialog({ group, onClose }: { group: GroupRow; onClose: () => void }) {
    const action = useAction();
    return (
        <FormDialog
            title={`Delete ${group.display_name}?`}
            description="This is only possible when no user or project uses the group anymore."
            submit="Delete"
            isDangerous
            action={action}
            onSubmit={() => action.run('delete', `/admin/groups/${group.id}`, { etag: group.etag }, onClose)}
            onClose={onClose}
        />
    );
}

export default function Groups({ groups }: { groups: GroupRow[] }) {
    const [open, setOpen] = useState<{ kind: 'edit' | 'delete'; id: string } | { kind: 'add' } | null>(null);
    const close = () => setOpen(null);
    const selected = open && 'id' in open ? groups.find((group) => group.id === open.id) : undefined;

    return (
        <Page
            title="Groups"
            description="Users in a group share folders, AI search and access to projects. Choose the members on the Users page."
            actions={
                <Button onClick={() => setOpen({ kind: 'add' })}>
                    <Plus /> Add group
                </Button>
            }
        >
            <Card className="gap-0 divide-y py-0">
                {groups.map((group) => (
                    <div key={group.id} className="flex items-center gap-4 px-6 py-3">
                        <div className="grid min-w-0 flex-1 gap-0.5">
                            <span className="flex flex-wrap items-center gap-2 text-sm font-medium">
                                {group.display_name}
                                {PERMISSIONS.filter(([key]) => group[key]).map(([key, name]) => (
                                    <Badge key={key} variant="secondary">
                                        {name}
                                    </Badge>
                                ))}
                            </span>
                            <span className="text-xs text-muted-foreground">
                                {group.members.join(', ') || 'No members'}
                            </span>
                        </div>
                        <div className="flex">
                            <Button
                                size="icon"
                                variant="ghost"
                                aria-label={`Edit ${group.display_name}`}
                                onClick={() => setOpen({ kind: 'edit', id: group.id })}
                            >
                                <Pencil />
                            </Button>
                            <Button
                                size="icon"
                                variant="ghost"
                                aria-label={`Delete ${group.display_name}`}
                                onClick={() => setOpen({ kind: 'delete', id: group.id })}
                            >
                                <Trash2 />
                            </Button>
                        </div>
                    </div>
                ))}
            </Card>
            {(open?.kind === 'add' || (open?.kind === 'edit' && selected)) && (
                <GroupDialog key={selected?.etag} group={selected ?? null} onClose={close} />
            )}
            {open?.kind === 'delete' && selected && (
                <DeleteDialog key={selected.etag} group={selected} onClose={close} />
            )}
        </Page>
    );
}
