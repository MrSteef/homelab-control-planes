import { Link, usePage } from '@inertiajs/react';
import { ArrowLeft, ExternalLink, KeyRound, Pencil, Trash2 } from 'lucide-react';
import { type ReactNode, useState } from 'react';

import { FailureNote, FormDialog } from '@/components/form';
import { Page } from '@/components/page';
import { AudienceFields, EditDialog } from '@/components/project-form';
import { JobBanner } from '@/components/project-jobs';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardFooter, CardHeader, CardTitle } from '@/components/ui/card';
import { useAction } from '@/hooks/use-action';
import { ago, dateTime } from '@/lib/format';
import { audienceIn, audienceOf, ENVIRONMENTS, EXPOSURES, KINDS, toForm } from '@/lib/projects';
import type { Audience, EnvironmentName, Jobs, Project, ProjectPage as Props, Versioned } from '@/lib/types';

function DeleteDialog({ project, onClose }: { project: Versioned<Project>; onClose: () => void }) {
    const action = useAction();
    return (
        <FormDialog
            title={`Delete ${project.display_name}?`}
            description="Its addresses stop working and it disappears from this list. To only take it offline for now, turn off staging and production."
            submit="Delete"
            isDangerous
            action={action}
            onSubmit={() => action.run('delete', `/admin/projects/${project.id}`, { etag: project.etag }, onClose)}
            onClose={onClose}
        />
    );
}

/** What the pages of both kinds of projects have in common. */
export function ProjectPage({
    project,
    choices,
    status,
    jobs,
    children,
}: Omit<Props<Project>, 'jobs'> & { jobs: Jobs; children: ReactNode }) {
    const { user } = usePage().props;
    const [open, setOpen] = useState<'edit' | 'delete' | null>(null);
    const close = () => setOpen(null);
    const owner = choices.users.find(({ id }) => id === project.owner)?.display_name ?? project.owner;
    return (
        <div className="grid gap-4">
            <Link
                href="/"
                className="flex w-fit items-center gap-1 text-sm text-muted-foreground hover:text-foreground"
            >
                <ArrowLeft className="size-4" /> All projects
            </Link>
            <Page
                title={project.display_name}
                description={project.description}
                actions={
                    <>
                        <Button variant="outline" onClick={() => setOpen('edit')}>
                            <Pencil /> Edit
                        </Button>
                        {user.is_admin && (
                            <Button
                                variant="outline"
                                size="icon"
                                aria-label={`Delete ${project.display_name}`}
                                title="Delete"
                                onClick={() => setOpen('delete')}
                            >
                                <Trash2 />
                            </Button>
                        )}
                    </>
                }
            >
                <div className="flex flex-wrap items-center gap-2 text-sm text-muted-foreground">
                    <Badge variant="secondary">{KINDS[project.kind]}</Badge>
                    {project.owner !== user.id && <span>Owned by {owner}</span>}
                </div>
                <JobBanner project={project.id} jobs={jobs} />
                {!status && !jobs.running && (
                    <p className="text-sm text-muted-foreground">
                        The server that runs projects cannot be reached, so what is deployed is unknown.
                    </p>
                )}
                {children}
            </Page>
            {open === 'edit' && (
                <EditDialog key={project.etag} project={project} choices={choices} onClose={close} />
            )}
            {open === 'delete' && <DeleteDialog key={project.etag} project={project} onClose={close} />}
        </div>
    );
}

function AudienceDialog({
    project,
    name,
    before,
    choices,
    onClose,
}: { name: EnvironmentName; before: Audience; onClose: () => void } & Pick<Props<Project>, 'project' | 'choices'>) {
    const [audience, setAudience] = useState(before);
    const action = useAction();
    const environment = project[name];
    const save = () => {
        if (environment.state === 'initial') {
            return;
        }
        const changed = { ...environment, exposure: { ...environment.exposure, ...audience } };
        const body = { etag: project.etag, project: { ...toForm(project), [name]: changed } };
        action.run('put', `/projects/${project.id}`, body, onClose);
    };
    return (
        <FormDialog
            title={`Who can open ${ENVIRONMENTS[name].toLowerCase()}?`}
            description="They sign in with their own account first."
            submit="Save"
            action={action}
            onSubmit={save}
            onClose={onClose}
        >
            <AudienceFields value={audience} choices={choices} onChange={setAudience} />
        </FormDialog>
    );
}

const PURPOSES: Record<EnvironmentName, string> = {
    staging: 'A place to try things out first.',
    production: 'The real one, for your visitors.',
};

/** One environment: whether it is on, where it is, and for whom. */
export function EnvironmentCard({
    name,
    project,
    choices,
    status,
}: { name: EnvironmentName } & Pick<Props<Project>, 'project' | 'choices' | 'status'>) {
    const [open, setOpen] = useState<'audience' | 'off' | null>(null);
    const action = useAction();
    const environment = project[name];
    const deployment = status?.deployments[name];
    const title = ENVIRONMENTS[name];

    if (environment.state === 'initial') {
        return (
            <Card>
                <CardHeader>
                    <CardTitle className="flex items-center justify-between gap-2">
                        {title} <Badge variant="outline">Not set up</Badge>
                    </CardTitle>
                    <p className="text-sm text-muted-foreground">{PURPOSES[name]}</p>
                </CardHeader>
                <CardContent className="text-sm text-muted-foreground">
                    {choices.admin
                        ? 'Choose an address with "Edit" to set it up.'
                        : 'Ask an admin to choose an address for it.'}
                </CardContent>
            </Card>
        );
    }

    const { domains, exposure } = environment;
    const isOn = environment.state === 'enabled';
    const turn = (enabled: boolean, onSuccess?: () => void) =>
        action.run('put', `/projects/${project.id}/${name}/state`, { enabled }, onSuccess);
    return (
        <Card>
            <CardHeader>
                <CardTitle className="flex items-center justify-between gap-2">
                    {title} <Badge variant={isOn ? 'default' : 'outline'}>{isOn ? 'On' : 'Off'}</Badge>
                </CardTitle>
                <p className="text-sm text-muted-foreground">{PURPOSES[name]}</p>
            </CardHeader>
            <CardContent className="grid flex-1 content-start gap-4 text-sm">
                <div className="grid justify-items-start gap-1">
                    {isOn ? (
                        <a
                            href={`https://${domains.canonical}`}
                            target="_blank"
                            rel="noreferrer"
                            className="flex items-center gap-1.5 font-medium break-all underline-offset-4 hover:underline"
                        >
                            {domains.canonical}
                            <ExternalLink className="size-3.5 shrink-0" />
                        </a>
                    ) : (
                        <span className="break-all text-muted-foreground">{domains.canonical}</span>
                    )}
                    {domains.additional.length > 0 && (
                        <span className="text-xs break-all text-muted-foreground">
                            Also {domains.additional.join(', ')}
                        </span>
                    )}
                    {project.kind === 'wordpress' && project.protect_wp_admin && (
                        <span className="flex items-center gap-1 text-xs text-muted-foreground">
                            <KeyRound className="size-3" /> /wp-admin is protected with a passkey
                        </span>
                    )}
                </div>
                <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1">
                    <dt className="text-muted-foreground">Open to</dt>
                    <dd>{audienceOf(exposure, choices)}</dd>
                    <dt className="text-muted-foreground">Reachable from</dt>
                    <dd>{EXPOSURES[exposure.type]}</dd>
                    {'branch' in environment && (
                        <>
                            <dt className="text-muted-foreground">Branch</dt>
                            <dd className="font-mono text-xs leading-5 break-all">{environment.branch}</dd>
                        </>
                    )}
                    {deployment && (
                        <>
                            <dt className="text-muted-foreground">Updated</dt>
                            <dd title={dateTime(deployment.deployed_at)}>
                                {ago(deployment.deployed_at)}
                                {deployment.commit_sha && (
                                    <span className="font-mono text-xs"> ({deployment.commit_sha.slice(0, 7)})</span>
                                )}
                            </dd>
                        </>
                    )}
                </dl>
                {open !== 'off' && <FailureNote failure={action.failure} />}
            </CardContent>
            <CardFooter className="flex-wrap gap-2">
                <Button
                    size="sm"
                    variant="outline"
                    disabled={action.isBusy}
                    onClick={() => (isOn && name === 'production' ? setOpen('off') : turn(!isOn))}
                >
                    Turn {isOn ? 'off' : 'on'}
                </Button>
                {exposure.type !== 'cloudflare_public' && (
                    <Button size="sm" variant="outline" onClick={() => setOpen('audience')}>
                        Choose who can open it
                    </Button>
                )}
            </CardFooter>
            {open === 'audience' && (
                <AudienceDialog
                    key={project.etag}
                    project={project}
                    name={name}
                    before={audienceIn(exposure)}
                    choices={choices}
                    onClose={() => setOpen(null)}
                />
            )}
            {open === 'off' && (
                <FormDialog
                    title="Turn off production?"
                    description={`Nobody can open ${domains.canonical} until you turn it on again. Nothing is deleted.`}
                    submit="Turn off"
                    isDangerous
                    action={action}
                    onSubmit={() => turn(false, () => setOpen(null))}
                    onClose={() => setOpen(null)}
                />
            )}
        </Card>
    );
}
