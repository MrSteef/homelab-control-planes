import { Link, usePage } from '@inertiajs/react';
import { type FormEvent, useState } from 'react';

import { FailureNote, SelectField, TextField } from '@/components/form';
import { Page } from '@/components/page';
import { ProjectFields } from '@/components/project-form';
import { Button } from '@/components/ui/button';
import { useAction } from '@/hooks/use-action';
import { slug } from '@/lib/format';
import { KINDS } from '@/lib/projects';
import type { Choices, GitApp, Project, WordPress } from '@/lib/types';

const GIT_APP: Omit<GitApp, 'display_name' | 'description' | 'owner'> = {
    kind: 'git_app',
    repo: { mode: 'forgejo_primary', repo: '', github_push_mirror: null },
    staging: { state: 'initial' },
    production: { state: 'initial' },
    ecosystem_roles: [],
    internal_bindings: { mail_service: null, llm_access: false, persistent_data: false },
};

const WORDPRESS: Omit<WordPress, 'display_name' | 'description' | 'owner'> = {
    kind: 'wordpress',
    php_version: '8.3',
    staging: { state: 'initial' },
    production: { state: 'initial' },
    protect_wp_admin: true,
};

export default function New({ choices }: { choices: Choices }) {
    const { user } = usePage().props;
    const owners = choices.admin?.owners ?? [];
    const [draft, setDraft] = useState<Project>({
        display_name: '',
        description: '',
        owner: owners.includes(user.id) ? user.id : (owners[0] ?? ''),
        ...GIT_APP,
    });
    const [typedId, setTypedId] = useState<string | null>(null);
    const id = typedId ?? slug(draft.display_name);
    const action = useAction();

    const setKind = (kind: Project['kind']) => {
        const { display_name, description, owner } = draft;
        setDraft({ display_name, description, owner, ...(kind === 'git_app' ? GIT_APP : WORDPRESS) });
    };
    const submit = (event: FormEvent) => {
        event.preventDefault();
        // The next page is another one, so it starts at the top.
        action.run('post', '/admin/projects', { id, project: draft }, () => window.scrollTo(0, 0));
    };

    return (
        <Page title="New project" description="Its owner sees it as soon as you add it.">
            <form onSubmit={submit} className="grid max-w-2xl gap-6">
                <div className="grid gap-4 sm:grid-cols-2">
                    <SelectField
                        label="Kind"
                        value={draft.kind}
                        options={[
                            { value: 'git_app', label: KINDS.git_app },
                            { value: 'wordpress', label: KINDS.wordpress },
                        ]}
                        onChange={setKind}
                    />
                    <TextField
                        label="ID"
                        required
                        hint="It cannot be changed later."
                        value={id}
                        onChange={setTypedId}
                    />
                </div>
                <ProjectFields id={id} draft={draft} choices={choices} onChange={setDraft} />
                <FailureNote failure={action.failure} />
                <div className="flex gap-2">
                    <Button type="submit" disabled={action.isBusy}>
                        Add project
                    </Button>
                    <Button variant="outline" render={<Link href="/" />}>
                        Cancel
                    </Button>
                </div>
            </form>
        </Page>
    );
}
