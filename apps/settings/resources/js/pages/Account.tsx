import { usePage } from '@inertiajs/react';
import { Check, KeyRound, Mail, Minus, Pencil, Plus, Trash2 } from 'lucide-react';
import { useState } from 'react';

import { FailureNote, FormDialog, SecretDialog, SelectField, TextField } from '@/components/form';
import { Page } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { UserPicker } from '@/components/user-picker';
import { useAction } from '@/hooks/use-action';
import { slug } from '@/lib/format';
import { FEATURES, type Features, type Inbox, type InboxProvider, type Subject, type UserOption } from '@/lib/types';
import { cn } from '@/lib/utils';

type Props = {
    subject: Subject & { email: string };
    features: Features;
    inboxes: Inbox[];
    /** Whether a password is stored, by inbox. */
    inbox_passwords: Record<string, boolean>;
    has_chromebook_password: boolean;
    etag: string;
    users?: UserOption[];
};

const PROVIDERS: { value: InboxProvider['type']; label: string }[] = [
    { value: 'gmail', label: 'Gmail' },
    { value: 'outlook', label: 'Outlook' },
    { value: 'proton_bridge', label: 'Proton Mail' },
    { value: 'imap', label: 'Another provider (IMAP)' },
];

function FeatureList({ features }: { features: Features }) {
    return (
        <Card>
            <CardHeader>
                <CardTitle>Features</CardTitle>
                <CardDescription>What this account can use. An admin can change this.</CardDescription>
            </CardHeader>
            <CardContent>
                <ul className="grid gap-x-6 gap-y-2 text-sm sm:grid-cols-2 lg:grid-cols-3">
                    {FEATURES.map(([key, name]) => {
                        const isOn = features[key];
                        const Icon = isOn ? Check : Minus;
                        return (
                            <li key={key} className={cn('flex items-center gap-2', !isOn && 'text-muted-foreground')}>
                                <Icon className="size-4" />
                                {name}
                                {!isOn && <span className="sr-only">(not enabled)</span>}
                            </li>
                        );
                    })}
                </ul>
            </CardContent>
        </Card>
    );
}

const NEW_INBOX: Inbox = { id: '', label: '', address: '', enabled: true, provider: { type: 'gmail' } };

/** An ID that no other inbox has yet. */
function freeId(label: string, inboxes: Inbox[]): string {
    const wanted = slug(label) || 'inbox';
    let id = wanted;
    for (let count = 2; inboxes.some((inbox) => inbox.id === id); count += 1) {
        id = `${wanted}-${count}`;
    }
    return id;
}

function InboxDialog({
    inbox,
    inboxes,
    url,
    etag,
    onClose,
}: {
    /** `null` to add one. */
    inbox: Inbox | null;
    inboxes: Inbox[];
    url: string;
    etag: string;
    onClose: () => void;
}) {
    const [draft, setDraft] = useState(inbox ?? NEW_INBOX);
    const action = useAction();
    const { provider } = draft;

    const save = () => {
        if (inbox) {
            action.run('put', `${url}/${inbox.id}`, { etag, inbox: draft }, onClose);
        } else {
            const id = freeId(draft.label, inboxes);
            action.run('post', url, { etag, inbox: { ...draft, id } }, onClose);
        }
    };

    return (
        <FormDialog
            title={inbox ? `Edit ${inbox.label}` : 'Add an inbox'}
            description="Email from this inbox is copied to the home server, so that it can be searched."
            submit={inbox ? 'Save' : 'Add'}
            action={action}
            onSubmit={save}
            onClose={onClose}
        >
            <div className="grid gap-4">
                <TextField
                    label="Name"
                    required
                    value={draft.label}
                    onChange={(label) => setDraft({ ...draft, label })}
                />
                <TextField
                    label="Email address"
                    type="email"
                    required
                    value={draft.address}
                    onChange={(address) => setDraft({ ...draft, address })}
                />
                <SelectField
                    label="Provider"
                    value={provider.type}
                    options={PROVIDERS}
                    onChange={(type) =>
                        setDraft({
                            ...draft,
                            provider:
                                type === 'imap' ? { type, host: '', port: 993, username: draft.address } : { type },
                        })
                    }
                />
                {provider.type === 'imap' && (
                    <>
                        <div className="grid grid-cols-[1fr_6rem] gap-4">
                            <TextField
                                label="IMAP server"
                                required
                                value={provider.host}
                                onChange={(host) => setDraft({ ...draft, provider: { ...provider, host } })}
                            />
                            <TextField
                                label="Port"
                                type="number"
                                min={1}
                                max={65535}
                                required
                                value={String(provider.port)}
                                onChange={(port) =>
                                    setDraft({ ...draft, provider: { ...provider, port: Number(port) } })
                                }
                            />
                        </div>
                        <TextField
                            label="Username"
                            required
                            value={provider.username}
                            onChange={(username) => setDraft({ ...draft, provider: { ...provider, username } })}
                        />
                    </>
                )}
            </div>
        </FormDialog>
    );
}

type InboxAction = { kind: 'edit' | 'password' | 'remove'; id: string } | { kind: 'add' };

function Inboxes({ subject, inboxes, inbox_passwords, etag }: Props) {
    const [open, setOpen] = useState<InboxAction | null>(null);
    const toggle = useAction();
    const secret = useAction();
    const removal = useAction();
    const url = `/account/${subject.id}/inboxes`;
    const close = () => setOpen(null);
    const selected = open && 'id' in open ? inboxes.find((inbox) => inbox.id === open.id) : undefined;

    return (
        <Card>
            <CardHeader className="flex-row items-start justify-between gap-4">
                <div className="grid gap-1.5">
                    <CardTitle>Email inboxes</CardTitle>
                    <CardDescription>Copied to the home server, so that they can be searched.</CardDescription>
                </div>
                <Button size="sm" variant="outline" onClick={() => setOpen({ kind: 'add' })}>
                    <Plus /> Add inbox
                </Button>
            </CardHeader>
            <CardContent className="grid gap-4">
                <FailureNote failure={toggle.failure} />
                {inboxes.length === 0 && <p className="text-sm text-muted-foreground">There are no inboxes yet.</p>}
                <ul className="divide-y empty:hidden">
                    {inboxes.map((inbox) => (
                        <li key={inbox.id} className="flex flex-wrap items-center gap-x-4 gap-y-2 py-3">
                            <Mail className="size-4 shrink-0 text-muted-foreground" />
                            <div className="grid min-w-0 flex-1 basis-48 gap-0.5">
                                <span className="flex flex-wrap items-center gap-2 text-sm font-medium">
                                    {inbox.label}
                                    {!inbox.enabled && <Badge variant="secondary">Paused</Badge>}
                                    {!inbox_passwords[inbox.id] && <Badge variant="outline">No password yet</Badge>}
                                </span>
                                <span className="truncate text-xs text-muted-foreground">
                                    {inbox.address} ·{' '}
                                    {PROVIDERS.find((provider) => provider.value === inbox.provider.type)?.label}
                                </span>
                            </div>
                            <div className="flex flex-wrap gap-1">
                                <Button
                                    size="sm"
                                    variant="ghost"
                                    disabled={toggle.isBusy}
                                    onClick={() =>
                                        toggle.run('put', `${url}/${inbox.id}`, {
                                            etag,
                                            inbox: { ...inbox, enabled: !inbox.enabled },
                                        })
                                    }
                                >
                                    {inbox.enabled ? 'Pause' : 'Resume'}
                                </Button>
                                <Button
                                    size="sm"
                                    variant="ghost"
                                    onClick={() => setOpen({ kind: 'password', id: inbox.id })}
                                >
                                    <KeyRound /> Set password
                                </Button>
                                <Button
                                    size="icon"
                                    variant="ghost"
                                    aria-label={`Edit ${inbox.label}`}
                                    onClick={() => setOpen({ kind: 'edit', id: inbox.id })}
                                >
                                    <Pencil />
                                </Button>
                                <Button
                                    size="icon"
                                    variant="ghost"
                                    aria-label={`Remove ${inbox.label}`}
                                    onClick={() => setOpen({ kind: 'remove', id: inbox.id })}
                                >
                                    <Trash2 />
                                </Button>
                            </div>
                        </li>
                    ))}
                </ul>
            </CardContent>

            {(open?.kind === 'add' || (open?.kind === 'edit' && selected)) && (
                <InboxDialog
                    key={etag}
                    inbox={selected ?? null}
                    inboxes={inboxes}
                    url={url}
                    etag={etag}
                    onClose={close}
                />
            )}
            {open?.kind === 'password' && selected && (
                <SecretDialog
                    title={`Password of ${selected.label}`}
                    description="Use an app password if the provider offers those. Once stored, it cannot be read here anymore."
                    label="Password"
                    url={`${url}/${selected.id}/password`}
                    action={secret}
                    onClose={close}
                />
            )}
            {open?.kind === 'remove' && selected && (
                <FormDialog
                    title={`Remove ${selected.label}?`}
                    description="Its stored password is deleted as well. The inbox itself, at the provider, stays as it is."
                    submit="Remove"
                    isDangerous
                    action={removal}
                    onSubmit={() => removal.run('delete', `${url}/${selected.id}`, { etag }, close)}
                    onClose={close}
                />
            )}
        </Card>
    );
}

function ChromebookPassword({ subject, has_chromebook_password }: Props) {
    const [isOpen, setIsOpen] = useState(false);
    const action = useAction();
    return (
        <Card>
            <CardHeader className="flex-row items-start justify-between gap-4">
                <div className="grid gap-1.5">
                    <CardTitle>Chromebook password</CardTitle>
                    <CardDescription>
                        {has_chromebook_password
                            ? 'A password is set. A new one works after the next update of the Chromebook.'
                            : 'There is no password yet, so signing in on the Chromebook does not work.'}
                    </CardDescription>
                </div>
                <Button size="sm" variant="outline" onClick={() => setIsOpen(true)}>
                    <KeyRound /> {has_chromebook_password ? 'Change password' : 'Set password'}
                </Button>
            </CardHeader>
            {isOpen && (
                <SecretDialog
                    title="Chromebook password"
                    description="Use at least 8 characters. Only a scrambled version is stored."
                    label="New password"
                    url={`/account/${subject.id}/chromebook-password`}
                    action={action}
                    onClose={() => setIsOpen(false)}
                />
            )}
        </Card>
    );
}

export default function Account(props: Props) {
    const { user } = usePage().props;
    const { subject, features } = props;
    return (
        <Page
            title={subject.id === user.id ? 'My account' : `Account of ${subject.display_name}`}
            description={subject.email}
            actions={<UserPicker users={props.users} selected={subject.id} />}
        >
            <FeatureList features={features} />
            {features.email_sync && <Inboxes {...props} />}
            {features.chromebook && <ChromebookPassword {...props} />}
        </Page>
    );
}
