import { router, usePage } from '@inertiajs/react';
import { toast } from '@ui-sdk/react/toast';
import { LoaderCircle } from 'lucide-react';
import { useEffect, useRef } from 'react';

import type { Deploy } from '@/lib/types';

/** Longer than most steps take, so this rarely runs while the WebSocket works. */
const POLL_MS = 4000;

/** `deploy` is a live prop. If no news arrives, this asks for it. */
function usePolling(deploy: Deploy | null | undefined) {
    useEffect(() => {
        if (deploy?.status !== 'running') {
            return;
        }
        const timer = setInterval(() => router.reload({ only: ['deploy'] }), POLL_MS);
        return () => clearInterval(timer);
    }, [deploy]);
}

/** Says how a deploy ended, if this page saw it running. */
function useResult(deploy: Deploy | null | undefined) {
    const wasRunning = useRef(false);
    useEffect(() => {
        if (wasRunning.current && deploy?.status === 'succeeded') {
            toast.success(deploy.message);
        } else if (wasRunning.current && deploy?.status === 'failed') {
            toast.warning('The devices are not up to date', {
                description: `${deploy.message} The change is saved.`,
            });
        }
        wasRunning.current = deploy?.status === 'running';
    }, [deploy]);
}

/** A line at the bottom of the header, and in words what is happening. */
export function DeployProgress() {
    const { deploy } = usePage().props;
    usePolling(deploy);
    useResult(deploy);

    if (deploy?.status !== 'running') {
        return null;
    }
    return (
        <>
            <span role="status" className="flex min-w-0 items-center gap-2 text-xs text-muted-foreground">
                <LoaderCircle className="size-3.5 shrink-0 animate-spin" />
                <span className="truncate">{deploy.message}…</span>
            </span>
            <div
                role="progressbar"
                aria-label="Update of the devices"
                aria-valuenow={deploy.percent}
                className="absolute inset-x-0 -bottom-px h-0.5 bg-border"
            >
                <div
                    className="h-full bg-primary transition-[width] duration-700"
                    // Something to see from the start.
                    style={{ width: `${Math.max(deploy.percent, 5)}%` }}
                />
            </div>
        </>
    );
}
