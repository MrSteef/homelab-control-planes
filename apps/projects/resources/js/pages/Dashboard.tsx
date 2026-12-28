import { Link, usePage } from '@inertiajs/react';
import { ExternalLink, Globe, Plus } from 'lucide-react';

import { Page } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import { ENVIRONMENTS, KINDS } from '@/lib/projects';
import type { EnvironmentName, Project } from '@/lib/types';

type ProjectCard = {
    id: string;
    display_name: string;
    description: string;
    kind: Project['kind'];
    owner: string;
    /** Without the ones that are not set up yet. */
    environments: { name: EnvironmentName; enabled: boolean; host: string; is_public: boolean }[];
};

type Show = 'mine' | 'others' | 'all';

const FILTERS: { show: Show; title: string }[] = [
    { show: 'mine', title: 'My projects' },
    { show: 'others', title: "Other users' projects" },
    { show: 'all', title: 'All' },
];

function Environment({ name, project }: { name: EnvironmentName; project: ProjectCard }) {
    const environment = project.environments.find((candidate) => candidate.name === name);
    return (
        <div className="flex items-center justify-between gap-3 text-sm">
            <span className="flex shrink-0 items-center gap-2">
                <span className="w-20">{ENVIRONMENTS[name]}</span>
                <Badge variant={environment?.enabled ? 'default' : 'outline'}>
                    {environment ? (environment.enabled ? 'On' : 'Off') : 'Not set up'}
                </Badge>
            </span>
            {environment?.enabled && (
                <a
                    href={`https://${environment.host}`}
                    target="_blank"
                    rel="noreferrer"
                    className="flex min-w-0 items-center gap-1.5 text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
                >
                    {environment.is_public && (
                        <Globe className="size-3.5 shrink-0" role="img" aria-label="Open to everyone" />
                    )}
                    <span className="truncate">{environment.host}</span>
                    <ExternalLink className="size-3.5 shrink-0" />
                </a>
            )}
        </div>
    );
}

export default function Dashboard({ projects, show }: { projects: ProjectCard[]; show: Show }) {
    const { user } = usePage().props;
    return (
        <Page
            title={user.is_admin ? 'Projects' : 'My projects'}
            description="Websites and apps that run at home."
            actions={
                user.is_admin && (
                    <Button render={<Link href="/admin/new" />}>
                        <Plus /> New project
                    </Button>
                )
            }
        >
            {user.is_admin && (
                <nav aria-label="Show" className="flex w-fit max-w-full flex-wrap gap-1 rounded-lg bg-muted p-1">
                    {FILTERS.map((filter) => (
                        <Button
                            key={filter.show}
                            size="sm"
                            variant={filter.show === show ? 'outline' : 'ghost'}
                            render={
                                <Link
                                    href={filter.show === 'mine' ? '/' : `/?show=${filter.show}`}
                                    aria-current={filter.show === show ? 'page' : undefined}
                                />
                            }
                        >
                            {filter.title}
                        </Button>
                    ))}
                </nav>
            )}
            {projects.length === 0 && (
                <p className="text-sm text-muted-foreground">
                    {user.is_admin
                        ? 'There are no projects here yet.'
                        : 'You have no projects yet. Ask an admin of your household to create one for you.'}
                </p>
            )}
            <ul className="grid gap-4 md:grid-cols-2">
                {projects.map((project) => (
                    <li key={project.id} className="grid">
                        <Card className="gap-4 p-6">
                            <div className="grid flex-1 content-start gap-1">
                                <div className="flex items-start justify-between gap-2">
                                    <Link
                                        href={`/projects/${project.id}`}
                                        className="font-semibold underline-offset-4 hover:underline"
                                    >
                                        {project.display_name}
                                    </Link>
                                    <Badge variant="secondary">{KINDS[project.kind]}</Badge>
                                </div>
                                <p className="text-sm text-muted-foreground">{project.description}</p>
                                {show !== 'mine' && (
                                    <p className="text-xs text-muted-foreground">Owned by {project.owner}</p>
                                )}
                            </div>
                            <div className="grid gap-2">
                                <Environment name="staging" project={project} />
                                <Environment name="production" project={project} />
                            </div>
                        </Card>
                    </li>
                ))}
            </ul>
        </Page>
    );
}
