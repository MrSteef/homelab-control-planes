import { useState } from 'react';

import { FailureNote, FormDialog } from '@/components/form';
import { useProjectJobs } from '@/components/project-jobs';
import { EnvironmentCard, ProjectPage } from '@/components/project-page';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { useAction } from '@/hooks/use-action';
import { useFetch } from '@/hooks/use-fetch';
import { ago, dateTime } from '@/lib/format';
import type { ProjectPage as Props, WordPress } from '@/lib/types';

type DialogProps = { project: string; onClose: () => void };

function CopyDialog({ project, onClose }: DialogProps) {
    const action = useAction();
    return (
        <FormDialog
            title="Copy production to staging?"
            description="Staging becomes an exact copy of your live website. Anything you changed on staging and did not promote yet is lost. Your live website stays as it is."
            submit="Copy to staging"
            action={action}
            onSubmit={() => action.run('post', `/projects/${project}/jobs/copy-production-to-staging`, {}, onClose)}
            onClose={onClose}
        />
    );
}

function PromoteDialog({ project, onClose }: DialogProps) {
    const action = useAction();
    return (
        <FormDialog
            title="Promote staging to production?"
            description="Your live website is replaced by what is on staging now. Posts and comments that were added to the live website since you last copied it to staging are lost."
            submit="Promote to production"
            action={action}
            onSubmit={() =>
                action.run('post', `/projects/${project}/jobs/promote-staging-to-production`, {}, onClose)
            }
            onClose={onClose}
        >
            <p className="rounded-lg border bg-muted/50 p-3 text-sm">
                <span className="font-medium">A backup is made first, automatically.</span> If something looks wrong
                afterwards, use “Roll back production” to return to it.
            </p>
        </FormDialog>
    );
}

type Snapshot = { id: string; created_at: number };

function RollbackDialog({ project, onClose }: DialogProps) {
    const { data: snapshots, failure } = useFetch<Snapshot[]>(`/projects/${project}/snapshots`);
    const [chosen, setChosen] = useState<string | null>(null);
    const action = useAction();
    const snapshot_id = chosen ?? snapshots?.[0]?.id;
    return (
        <FormDialog
            title="Roll back production"
            description="Your live website goes back to how it was when this backup was made. Everything that was added to it since then is lost."
            submit="Roll back"
            isDangerous
            action={{ ...action, isBusy: action.isBusy || !snapshot_id }}
            onSubmit={() =>
                action.run('post', `/projects/${project}/jobs/rollback-production`, { snapshot_id }, onClose)
            }
            onClose={onClose}
        >
            {failure && <FailureNote failure={failure} />}
            {!snapshots && !failure && <p className="text-sm text-muted-foreground">Looking for backups…</p>}
            {snapshots?.length === 0 && (
                <p className="text-sm">
                    There are no backups yet. One is made every time you promote staging to production.
                </p>
            )}
            {snapshots && snapshots.length > 0 && (
                <fieldset className="grid gap-2">
                    <legend className="mb-2 text-sm font-medium">Backups made before a promotion</legend>
                    {snapshots.map(({ id, created_at }, index) => (
                        <label
                            key={id}
                            className="flex cursor-pointer items-center gap-3 rounded-lg border px-3 py-2 text-sm has-checked:border-primary"
                        >
                            <input
                                type="radio"
                                name="snapshot"
                                className="accent-primary"
                                checked={id === snapshot_id}
                                onChange={() => setChosen(id)}
                            />
                            <span>{dateTime(created_at)}</span>
                            <span className="ml-auto text-xs text-muted-foreground">
                                {index === 0 ? `Latest, ${ago(created_at)}` : ago(created_at)}
                            </span>
                        </label>
                    ))}
                </fieldset>
            )}
        </FormDialog>
    );
}

const ACTIONS = [
    {
        key: 'copy',
        title: 'Copy production to staging',
        description: 'Start with a fresh copy of your live website, and try things out safely.',
        button: 'Copy…',
        Dialog: CopyDialog,
    },
    {
        key: 'promote',
        title: 'Promote staging to production',
        description: 'Happy with staging? Make it your live website. A backup is made first.',
        button: 'Promote…',
        Dialog: PromoteDialog,
    },
    {
        key: 'rollback',
        title: 'Roll back production',
        description: 'Return your live website to a backup from before a promotion.',
        button: 'Roll back…',
        Dialog: RollbackDialog,
    },
] as const;

export default function WordPressPage({ project, choices, status, jobs: initial }: Props<WordPress>) {
    const jobs = useProjectJobs(project.id, initial);
    const [open, setOpen] = useState<(typeof ACTIONS)[number]['key'] | null>(null);
    const isSetUp = project.staging.state !== 'initial' && project.production.state !== 'initial';
    return (
        <ProjectPage project={project} choices={choices} status={status} jobs={jobs}>
            <div className="grid gap-4 md:grid-cols-2">
                <EnvironmentCard name="staging" project={project} choices={choices} status={status} />
                <EnvironmentCard name="production" project={project} choices={choices} status={status} />
            </div>
            <Card className="gap-0 divide-y py-0">
                {ACTIONS.map(({ key, title, description, button, Dialog }) => (
                    <div key={key} className="flex flex-wrap items-center justify-between gap-x-6 gap-y-3 px-6 py-4">
                        <div className="grid gap-0.5 text-sm">
                            <span className="font-medium">{title}</span>
                            <span className="text-muted-foreground">{description}</span>
                        </div>
                        <Button
                            variant="outline"
                            aria-label={title}
                            disabled={jobs.running !== null || (key !== 'rollback' && !isSetUp)}
                            onClick={() => setOpen(key)}
                        >
                            {button}
                        </Button>
                        {open === key && <Dialog project={project.id} onClose={() => setOpen(null)} />}
                    </div>
                ))}
            </Card>
            {!isSetUp && (
                <p className="text-sm text-muted-foreground">
                    Copying and promoting work once both staging and production are set up.
                </p>
            )}
        </ProjectPage>
    );
}
