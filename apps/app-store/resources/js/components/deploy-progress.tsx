import { toast } from '@ui-sdk/react/toast';
import { LoaderCircle } from 'lucide-react';
import { useEffect, useRef } from 'react';

import type { Deploy } from '@/lib/types';

/** Says how a deploy ended, if this page saw it running. */
function useResult(deploy: Deploy | null) {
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
export function DeployProgress({ deploy }: { deploy: Deploy | null }) {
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
