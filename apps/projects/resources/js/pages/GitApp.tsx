import { RefreshCw } from 'lucide-react';
import type { ReactNode } from 'react';

import { FailureNote } from '@/components/form';
import { useProjectJobs } from '@/components/project-jobs';
import { EnvironmentCard, ProjectPage } from '@/components/project-page';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardFooter, CardHeader, CardTitle } from '@/components/ui/card';
import { useAction } from '@/hooks/use-action';
import { ago } from '@/lib/format';
import type { GitApp, ProjectPage as Props } from '@/lib/types';

function Row({ name, children }: { name: string; children: ReactNode }) {
    return (
        <>
            <dt className="text-muted-foreground">{name}</dt>
            <dd className="break-words">{children}</dd>
        </>
    );
}

export default function GitAppPage({ project, choices, status, jobs: initial }: Props<GitApp>) {
    const jobs = useProjectJobs(project.id, initial);
    const sync = useAction();
    const { repo, internal_bindings: bindings, ecosystem_roles } = project;
    const github = repo.mode === 'github_primary' ? repo.github : repo.github_push_mirror;
    const mailOwner = choices.users.find(({ id }) => id === bindings.mail_service)?.display_name;
    return (
        <ProjectPage project={project} choices={choices} status={status} jobs={jobs}>
            <div className="grid gap-4 md:grid-cols-2">
                <EnvironmentCard name="staging" project={project} choices={choices} status={status} />
                <EnvironmentCard name="production" project={project} choices={choices} status={status} />
                <Card>
                    <CardHeader>
                        <CardTitle>Repository</CardTitle>
                    </CardHeader>
                    <CardContent className="grid flex-1 content-start gap-4 text-sm">
                        <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1">
                            <Row name="Push to">{repo.mode === 'github_primary' ? 'GitHub' : 'Forgejo'}</Row>
                            <Row name="Forgejo">{repo.repo}</Row>
                            {github ? (
                                <>
                                    <Row name="GitHub">
                                        <a
                                            href={`https://github.com/${github.owner}/${github.repo}`}
                                            target="_blank"
                                            rel="noreferrer"
                                            className="underline-offset-4 hover:underline"
                                        >
                                            {github.owner}/{github.repo}
                                        </a>{' '}
                                        ({github.visibility})
                                    </Row>
                                    <Row name="Branches">{github.branches.join(', ')}</Row>
                                    <Row name="Synced">
                                        {status?.mirror_synced_at ? ago(status.mirror_synced_at) : 'Unknown'}
                                    </Row>
                                </>
                            ) : (
                                <Row name="GitHub">No copy</Row>
                            )}
                        </dl>
                        <FailureNote failure={sync.failure} />
                    </CardContent>
                    {github && (
                        <CardFooter>
                            <Button
                                size="sm"
                                variant="outline"
                                disabled={sync.isBusy || jobs.running !== null}
                                onClick={() => sync.run('post', `/projects/${project.id}/jobs/sync-mirror`)}
                            >
                                <RefreshCw /> Sync now
                            </Button>
                        </CardFooter>
                    )}
                </Card>
                <Card>
                    <CardHeader>
                        <CardTitle>Connections</CardTitle>
                    </CardHeader>
                    <CardContent className="text-sm">
                        <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1">
                            <Row name="Mail">
                                {bindings.mail_service ? `Of ${mailOwner ?? bindings.mail_service}` : 'None'}
                            </Row>
                            <Row name="Local AI">{bindings.llm_access ? 'Yes' : 'No'}</Row>
                            <Row name="Storage">{bindings.persistent_data ? 'Kept between deploys' : 'None'}</Row>
                            <Row name="Roles">{ecosystem_roles.join(', ') || 'None'}</Row>
                        </dl>
                    </CardContent>
                </Card>
            </div>
        </ProjectPage>
    );
}
