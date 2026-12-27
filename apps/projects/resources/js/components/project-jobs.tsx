import { router } from '@inertiajs/react';
import { toast } from '@ui-sdk/react/toast';
import { CircleAlert, LoaderCircle } from 'lucide-react';
import { useEffect, useRef } from 'react';

import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { useAction } from '@/hooks/use-action';
import { useJob } from '@/hooks/use-job';
import type { JobKind, Jobs } from '@/lib/types';

const RUNNING: Record<JobKind, string> = {
    provision: 'Applying your changes on the server',
    sync_mirror: 'Syncing with GitHub',
    copy_production_to_staging: 'Copying production to staging',
    promote_staging_to_production: 'Promoting staging to production',
    rollback_production: 'Rolling production back',
};

const SUCCEEDED: Record<JobKind, string | null> = {
    // The change itself was confirmed when it was saved.
    provision: null,
    sync_mirror: 'The repositories are in sync',
    copy_production_to_staging: 'Staging is now a copy of production',
    promote_staging_to_production: 'Staging is now live as production',
    rollback_production: 'Production is rolled back',
};

const FAILED: Record<JobKind, string> = {
    provision: 'The server is not up to date with your changes',
    sync_mirror: 'The repositories could not be synced',
    copy_production_to_staging: 'Production was not copied to staging',
    promote_staging_to_production: 'Staging was not promoted',
    rollback_production: 'Production was not rolled back',
};

/** The jobs of a project. Asks for news only while one is running. */
export function useProjectJobs(project: string, initial: Jobs): Jobs {
    const jobs = useJob(initial, `/projects/${project}/jobs`, ({ running }) => running !== null);
    const { ended } = jobs;
    const known = useRef(initial.ended?.number ?? 0);
    useEffect(() => {
        if (!ended || ended.number <= known.current) {
            return;
        }
        known.current = ended.number;
        const message = SUCCEEDED[ended.kind];
        if (ended.status === 'succeeded' && message) {
            toast.success(message);
        }
        // What is deployed may be different now.
        router.reload({ only: ['status', 'jobs'] });
    }, [ended]);
    return jobs;
}

/** What is happening now, or what went wrong last. */
export function JobBanner({ project, jobs: { running, ended } }: { project: string; jobs: Jobs }) {
    const retry = useAction();
    if (running) {
        return (
            <div className="grid gap-3 rounded-lg border px-4 py-3 text-sm">
                <div role="status" className="flex items-start gap-3">
                    <LoaderCircle className="mt-0.5 size-4 shrink-0 animate-spin" />
                    <div className="grid gap-0.5">
                        <span className="font-medium">{RUNNING[running.kind]}</span>
                        <span className="text-muted-foreground">{running.message}…</span>
                    </div>
                </div>
                <div
                    role="progressbar"
                    aria-label={RUNNING[running.kind]}
                    aria-valuenow={running.percent}
                    className="h-1.5 overflow-hidden rounded-full bg-muted"
                >
                    <div
                        className="h-full rounded-full bg-primary transition-[width] duration-700"
                        // Something to see from the start.
                        style={{ width: `${Math.max(running.percent, 5)}%` }}
                    />
                </div>
            </div>
        );
    }
    if (ended?.status !== 'failed') {
        return null;
    }
    return (
        <Alert variant="destructive">
            <CircleAlert />
            <AlertTitle className="line-clamp-none">{FAILED[ended.kind]}</AlertTitle>
            <AlertDescription>
                <p>{ended.message}</p>
                {ended.kind === 'provision' && (
                    <>
                        <p>Everything you saved is kept.</p>
                        <Button
                            size="sm"
                            variant="outline"
                            disabled={retry.isBusy}
                            onClick={() => retry.run('post', `/projects/${project}/jobs/provision`)}
                        >
                            Try again
                        </Button>
                    </>
                )}
            </AlertDescription>
        </Alert>
    );
}
