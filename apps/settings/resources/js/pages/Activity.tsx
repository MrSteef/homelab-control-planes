import { router, usePage } from '@inertiajs/react';
import { ChevronDown, Undo2 } from 'lucide-react';
import { type FormEvent, useState } from 'react';

import { DiffView } from '@/components/diff-view';
import { FormDialog, SelectField, TextField } from '@/components/form';
import { Page } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { useAction } from '@/hooks/use-action';
import { ago, dateTime } from '@/lib/format';
import type { UserOption } from '@/lib/types';
import { cn } from '@/lib/utils';

type Entry = {
    sha: string;
    committed_at: number;
    author_name: string;
    summary: string;
    targets: string[];
    initiated_by: string | null;
    reverts: string | null;
    origin_host: string | null;
    client_device: string | null;
    /** Only for admins. */
    client_ip?: string;
    app_version: string | null;
};

type Filters = {
    page: number | null;
    target: string | null;
    by: string | null;
    text: string | null;
    since: number | null;
    until: number | null;
};

type Props = {
    entries: Entry[];
    page: number;
    has_more: boolean;
    filters: Filters;
    users?: UserOption[];
    targets?: string[];
};

const ANY = '';

function visit(filters: Partial<Filters>) {
    const query = Object.fromEntries(Object.entries(filters).filter(([, value]) => value !== null && value !== ''));
    router.get('/activity', query as Record<string, string | number>);
}

/** The first moment of a day such as "2027-01-31", in Unix seconds. */
const startOfDay = (day: string) => (day ? new Date(`${day}T00:00:00`).getTime() / 1000 : null);

const endOfDay = (day: string) => (day ? new Date(`${day}T23:59:59`).getTime() / 1000 : null);

function toDay(at: number | null): string {
    if (at === null) {
        return '';
    }
    const date = new Date(at * 1000);
    const pad = (value: number) => String(value).padStart(2, '0');
    return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

function FilterBar({ filters, users, targets }: { filters: Filters; users: UserOption[]; targets: string[] }) {
    const [text, setText] = useState(filters.text ?? '');
    const [by, setBy] = useState(filters.by ?? ANY);
    const [target, setTarget] = useState(filters.target ?? ANY);
    const [since, setSince] = useState(toDay(filters.since));
    const [until, setUntil] = useState(toDay(filters.until));

    const search = (event: FormEvent) => {
        event.preventDefault();
        visit({ text, by, target, since: startOfDay(since), until: endOfDay(until) });
    };

    return (
        <form onSubmit={search} className="grid items-end gap-4 sm:grid-cols-2 lg:grid-cols-[1fr_10rem_14rem_9rem_9rem_auto]">
            <TextField label="Description" type="search" value={text} onChange={setText} />
            <SelectField
                label="Changed by"
                value={by}
                options={[
                    { value: ANY, label: 'Anyone' },
                    ...users.map((user) => ({ value: user.id, label: user.display_name })),
                ]}
                onChange={setBy}
            />
            <SelectField
                label="About"
                value={target}
                options={[
                    { value: ANY, label: 'Anything' },
                    ...targets.map((value) => ({ value, label: value })),
                ]}
                onChange={setTarget}
            />
            <TextField label="From" type="date" value={since} onChange={setSince} />
            <TextField label="Until" type="date" value={until} onChange={setUntil} />
            <Button type="submit" variant="outline">
                Filter
            </Button>
        </form>
    );
}

function Trailers({ entry }: { entry: Entry }) {
    const trailers: [string, string | null | undefined][] = [
        ['Time', dateTime(entry.committed_at)],
        ['About', entry.targets.join(', ')],
        ['Changed by', entry.initiated_by],
        ['Site', entry.origin_host],
        ['Device', entry.client_device],
        ['IP address', entry.client_ip],
        ['Version', entry.app_version],
        ['Undoes', entry.reverts?.slice(0, 8)],
        ['Commit', entry.sha.slice(0, 8)],
    ];
    return (
        <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-xs">
            {trailers.map(
                ([name, value]) =>
                    value && (
                        <div key={name} className="contents">
                            <dt className="text-muted-foreground">{name}</dt>
                            <dd className="break-words">{value}</dd>
                        </div>
                    ),
            )}
        </dl>
    );
}

function EntryRow({ entry, onRevert }: { entry: Entry; onRevert: (() => void) | null }) {
    const [isOpen, setIsOpen] = useState(false);
    return (
        <li>
            <button
                type="button"
                aria-expanded={isOpen}
                onClick={() => setIsOpen(!isOpen)}
                className="flex w-full items-center gap-4 px-6 py-3 text-left hover:bg-accent/50"
            >
                <span className="grid min-w-0 flex-1 gap-0.5">
                    <span className="text-sm font-medium break-words">{entry.summary}</span>
                    <span className="text-xs text-muted-foreground">
                        {entry.author_name} · <span title={dateTime(entry.committed_at)}>{ago(entry.committed_at)}</span>
                    </span>
                </span>
                {entry.reverts && <Badge variant="secondary">Undo</Badge>}
                <ChevronDown className={cn('size-4 shrink-0 text-muted-foreground', isOpen && 'rotate-180')} />
            </button>
            {isOpen && (
                <div className="grid gap-4 bg-muted/40 px-6 py-4">
                    <Trailers entry={entry} />
                    <DiffView sha={entry.sha} />
                    {onRevert && (
                        <div>
                            <Button size="sm" variant="outline" onClick={onRevert}>
                                <Undo2 /> Undo this change
                            </Button>
                        </div>
                    )}
                </div>
            )}
        </li>
    );
}

export default function Activity({ entries, page, has_more, filters, users, targets }: Props) {
    const { user } = usePage().props;
    const [reverting, setReverting] = useState<Entry | null>(null);
    const action = useAction();
    const goTo = (next: number) => visit({ ...filters, page: next });

    return (
        <Page
            title="Activity"
            description={user.is_admin ? 'Every change to the homelab.' : 'Every change to your account and settings.'}
        >
            {users && targets && <FilterBar filters={filters} users={users} targets={targets} />}
            <Card className="gap-0 overflow-hidden py-0">
                {entries.length === 0 ? (
                    <p className="px-6 py-4 text-sm text-muted-foreground">Nothing was found.</p>
                ) : (
                    <ul className="divide-y">
                        {entries.map((entry) => (
                            <EntryRow
                                key={entry.sha}
                                entry={entry}
                                onRevert={user.is_admin ? () => setReverting(entry) : null}
                            />
                        ))}
                    </ul>
                )}
            </Card>
            {(page > 1 || has_more) && (
                <div className="flex items-center justify-between">
                    <Button variant="outline" size="sm" disabled={page === 1} onClick={() => goTo(page - 1)}>
                        Newer
                    </Button>
                    <span className="text-xs text-muted-foreground">Page {page}</span>
                    <Button variant="outline" size="sm" disabled={!has_more} onClick={() => goTo(page + 1)}>
                        Older
                    </Button>
                </div>
            )}
            {reverting && (
                <FormDialog
                    title="Undo this change?"
                    description={`"${reverting.summary}" is undone with a new change. Everything that happened since stays as it is.`}
                    submit="Undo"
                    action={action}
                    onSubmit={() =>
                        action.run('post', `/admin/revert/${reverting.sha}`, {}, () => setReverting(null))
                    }
                    onClose={() => setReverting(null)}
                />
            )}
        </Page>
    );
}
