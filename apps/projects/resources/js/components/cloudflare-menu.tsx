import { router } from '@inertiajs/react';
import { Cloud, CloudAlert, RefreshCw } from 'lucide-react';
import { toast } from '@ui-sdk/react/toast';
import { type ReactNode, useEffect, useRef, useState } from 'react';

import { FailureNote } from '@/components/form';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuLabel,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { useAction } from '@/hooks/use-action';
import { type Fetched, useFetch } from '@/hooks/use-fetch';
import { ago } from '@/lib/format';
import type { SyncStatus } from '@/lib/types';
import { cn } from '@/lib/utils';

type Plan = {
    changes: {
        resource: 'access_group' | 'access_app' | 'tunnel_cname';
        action: 'create' | 'update' | 'delete';
        name: string;
        added: string[];
        removed: string[];
    }[];
    blocked: { name: string; reason: string }[];
};

const POLL_MS = 1500;

const RESOURCES = {
    access_group: 'Access group',
    access_app: 'Access application',
    tunnel_cname: 'DNS record',
};

const ACTIONS = { create: 'Add', update: 'Change', delete: 'Remove' };

/** Follows a running sync and says how it ended. */
function useSyncResult({ is_dry_run, is_running, last }: SyncStatus) {
    const known = useRef(last?.finished_at);

    useEffect(() => {
        if (!is_running) {
            return;
        }
        const timer = setInterval(() => router.reload({ only: ['cloudflare'] }), POLL_MS);
        return () => clearInterval(timer);
    }, [is_running]);

    useEffect(() => {
        if (is_running || !last || last.finished_at === known.current) {
            return;
        }
        known.current = last.finished_at;
        if (last.error) {
            toast.warning('Cloudflare is not up to date', {
                description: `${last.error}. Your changes are saved; sync again later.`,
            });
        } else if (last.blocked > 0) {
            toast.warning('Cloudflare is only partly up to date', {
                description: 'Open "Preview changes" in the Cloudflare menu to see why.',
            });
        } else if (last.changes > 0 && !is_dry_run) {
            toast.success('Cloudflare is up to date');
        }
    }, [is_dry_run, is_running, last]);
}

function describe({ is_dry_run, is_running, last }: SyncStatus): string {
    if (is_dry_run) {
        return 'Dry run: nothing is sent to Cloudflare';
    }
    if (is_running) {
        return 'Syncing…';
    }
    if (!last) {
        return 'Not synced since the last restart';
    }
    return last.error ? `Failed ${ago(last.finished_at)}: ${last.error}` : `Synced ${ago(last.finished_at)}`;
}

function Loaded<T>({ result, children }: { result: Fetched<T>; children: (data: T) => ReactNode }) {
    if (result.failure) {
        return <FailureNote failure={result.failure} />;
    }
    return result.data ? (
        children(result.data)
    ) : (
        <p className="text-sm text-muted-foreground">Asking Cloudflare…</p>
    );
}

function PlanDialog({ onClose }: { onClose: () => void }) {
    const plan = useFetch<Plan>('/admin/cloudflare/plan');
    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent className="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-2xl">
                <DialogHeader>
                    <DialogTitle>Changes that a sync would make</DialogTitle>
                    <DialogDescription>
                        Only Access groups and applications of the homelab and DNS records of its own tunnel are ever
                        touched.
                    </DialogDescription>
                </DialogHeader>
                <Loaded result={plan}>
                    {({ changes, blocked }) => (
                        <div className="grid gap-4 text-sm">
                            {changes.length === 0 && <p>Cloudflare is up to date.</p>}
                            <ul className="grid gap-3">
                                {changes.map((change) => (
                                    <li
                                        key={`${change.resource} ${change.name}`}
                                        className="grid gap-1 rounded-md border p-3"
                                    >
                                        <span className="flex flex-wrap items-center gap-2">
                                            <Badge variant={change.action === 'delete' ? 'destructive' : 'secondary'}>
                                                {ACTIONS[change.action]}
                                            </Badge>
                                            <span className="font-medium break-all">{change.name}</span>
                                            <span className="text-muted-foreground">{RESOURCES[change.resource]}</span>
                                        </span>
                                        <ul className="font-mono text-xs break-all">
                                            {change.removed.map((value) => (
                                                <li key={value} className="text-destructive-foreground">
                                                    − {value}
                                                </li>
                                            ))}
                                            {change.added.map((value) => (
                                                <li key={value}>+ {value}</li>
                                            ))}
                                        </ul>
                                    </li>
                                ))}
                            </ul>
                            {blocked.map(({ name, reason }) => (
                                <p key={name}>
                                    <span className="font-medium">{name}</span> is left alone: {reason}
                                </p>
                            ))}
                        </div>
                    )}
                </Loaded>
            </DialogContent>
        </Dialog>
    );
}

export function CloudflareMenu({ status }: { status: SyncStatus }) {
    const [isPreviewing, setIsPreviewing] = useState(false);
    const action = useAction();
    useSyncResult(status);

    const Icon = status.is_running ? RefreshCw : status.last?.error ? CloudAlert : Cloud;
    return (
        <>
            <DropdownMenu>
                <DropdownMenuTrigger
                    render={
                        <Button variant="ghost" size="sm">
                            <Icon className={cn(status.is_running && 'animate-spin')} />
                            Cloudflare
                        </Button>
                    }
                />
                <DropdownMenuContent align="end" className="w-72">
                    <DropdownMenuLabel className="font-normal text-muted-foreground">
                        {describe(status)}
                    </DropdownMenuLabel>
                    <DropdownMenuSeparator />
                    <DropdownMenuItem onSelect={() => setIsPreviewing(true)}>Preview changes</DropdownMenuItem>
                    <DropdownMenuItem onSelect={() => action.run('post', '/admin/cloudflare/sync')}>
                        Sync Cloudflare now
                    </DropdownMenuItem>
                </DropdownMenuContent>
            </DropdownMenu>
            {isPreviewing && <PlanDialog onClose={() => setIsPreviewing(false)} />}
        </>
    );
}
