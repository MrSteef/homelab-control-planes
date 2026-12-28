import { useState } from 'react';

import { CheckField, FieldGroup, FormDialog, ListField, SelectField, TextField } from '@/components/form';
import { useAction } from '@/hooks/use-action';
import { audienceIn, ENVIRONMENTS, EXPOSURES, toForm, toggled } from '@/lib/projects';
import type {
    Audience,
    Choices,
    EnvironmentName,
    Exposure,
    GitApp,
    GitEnvironment,
    GithubMirror,
    Project,
    RepoConfig,
    Versioned,
    WordPress,
    WpEnvironment,
} from '@/lib/types';

type Change<T> = (changes: Partial<T>) => void;

export function AudienceFields({
    value,
    choices: { groups, users },
    onChange,
}: {
    value: Audience;
    choices: Choices;
    onChange: (value: Audience) => void;
}) {
    return (
        <div className="grid gap-6 sm:grid-cols-2">
            <FieldGroup legend="Groups">
                {groups.map(({ id, display_name }) => (
                    <CheckField
                        key={id}
                        label={display_name}
                        checked={value.allowed_groups.includes(id)}
                        onChange={(isIn) =>
                            onChange({ ...value, allowed_groups: toggled(value.allowed_groups, id, isIn) })
                        }
                    />
                ))}
            </FieldGroup>
            <FieldGroup legend="People">
                {users.map(({ id, display_name, enabled }) => (
                    <CheckField
                        key={id}
                        label={enabled ? display_name : `${display_name} (disabled)`}
                        checked={value.allowed_users.includes(id)}
                        onChange={(isIn) =>
                            onChange({ ...value, allowed_users: toggled(value.allowed_users, id, isIn) })
                        }
                    />
                ))}
            </FieldGroup>
        </div>
    );
}

const optionsOf = <T extends string>(names: Record<T, string>) =>
    (Object.entries(names) as [T, string][]).map(([value, label]) => ({ value, label }));

const STATES = { initial: 'Not set up', disabled: 'Off', enabled: 'On' };

function EnvironmentFields<T extends GitEnvironment | WpEnvironment>({
    name,
    value,
    fresh,
    choices,
    onChange,
}: {
    name: EnvironmentName;
    value: T;
    /** What an admin starts from when setting it up. */
    fresh: Exclude<T, { state: 'initial' }>;
    choices: Choices;
    onChange: (value: T) => void;
}) {
    const isAdmin = choices.admin !== undefined;
    const title = ENVIRONMENTS[name];
    if (value.state === 'initial' && !isAdmin) {
        return (
            <FieldGroup legend={title}>
                <p className="text-sm text-muted-foreground">Not set up yet. Ask an admin to choose its address.</p>
            </FieldGroup>
        );
    }
    const change = (changes: object) => onChange({ ...value, ...changes });
    const setExposure = (type: Exposure['type'], before: Exposure) =>
        change({ exposure: type === 'cloudflare_public' ? { type } : { type, ...audienceIn(before) } });
    const setState = (state: keyof typeof STATES) => {
        if (state === 'initial') {
            onChange({ state } as T);
        } else {
            onChange({ ...(value.state === 'initial' ? fresh : value), state } as T);
        }
    };
    return (
        <FieldGroup legend={title}>
            <div className="grid gap-4 rounded-lg border p-4 sm:grid-cols-2">
                <SelectField
                    label="Status"
                    value={value.state}
                    options={optionsOf(STATES).filter((option) => isAdmin || option.value !== 'initial')}
                    onChange={setState}
                />
                {value.state !== 'initial' && (
                    <>
                        {'branch' in value && (
                            <TextField
                                label="Branch"
                                required
                                value={value.branch}
                                onChange={(branch) => change({ branch })}
                            />
                        )}
                        {isAdmin && (
                            <>
                                <TextField
                                    label="Address"
                                    required
                                    value={value.domains.canonical}
                                    onChange={(canonical) => change({ domains: { ...value.domains, canonical } })}
                                />
                                <ListField
                                    label="Other addresses"
                                    hint="Optional. Separate them with commas."
                                    value={value.domains.additional}
                                    onChange={(additional) => change({ domains: { ...value.domains, additional } })}
                                />
                                <SelectField
                                    label="Reachable from"
                                    className="sm:col-span-2"
                                    value={value.exposure.type}
                                    options={optionsOf(EXPOSURES)}
                                    onChange={(type) => setExposure(type, value.exposure)}
                                />
                            </>
                        )}
                        {value.exposure.type !== 'cloudflare_public' && (
                            <div className="sm:col-span-2">
                                <AudienceFields
                                    value={value.exposure}
                                    choices={choices}
                                    onChange={(audience) => change({ exposure: { ...value.exposure, ...audience } })}
                                />
                            </div>
                        )}
                    </>
                )}
            </div>
        </FieldGroup>
    );
}

const NEW_MIRROR: GithubMirror = { owner: '', repo: '', visibility: 'private', branches: ['main'] };

function RepoFields({
    value,
    isAdmin,
    onChange,
}: {
    value: RepoConfig;
    isAdmin: boolean;
    onChange: (value: RepoConfig) => void;
}) {
    const github = value.mode === 'github_primary' ? value.github : value.github_push_mirror;
    const setMode = (mode: RepoConfig['mode']) =>
        onChange(
            mode === 'github_primary'
                ? { mode, repo: value.repo, github: github ?? NEW_MIRROR }
                : { mode, repo: value.repo, github_push_mirror: github },
        );
    const setGithub = (github: GithubMirror) =>
        onChange(value.mode === 'github_primary' ? { ...value, github } : { ...value, github_push_mirror: github });
    return (
        <FieldGroup legend="Repository">
            <div className="grid gap-4 rounded-lg border p-4 sm:grid-cols-2">
                <SelectField
                    label="People push to"
                    value={value.mode}
                    options={[
                        { value: 'forgejo_primary', label: 'Forgejo (at home)' },
                        { value: 'github_primary', label: 'GitHub' },
                    ]}
                    onChange={setMode}
                />
                <TextField
                    label="Repository at Forgejo"
                    required
                    placeholder="owner/name"
                    disabled={!isAdmin}
                    hint={!isAdmin && 'Only an admin can change this.'}
                    value={value.repo}
                    onChange={(repo) => onChange({ ...value, repo })}
                />
                {value.mode === 'forgejo_primary' && (
                    <div className="sm:col-span-2">
                        <CheckField
                            label="Copy to GitHub"
                            hint="Every push to Forgejo is also pushed to GitHub."
                            checked={github !== null}
                            onChange={(isOn) => onChange({ ...value, github_push_mirror: isOn ? NEW_MIRROR : null })}
                        />
                    </div>
                )}
                {github && (
                    <>
                        <TextField
                            label="Owner at GitHub"
                            required
                            value={github.owner}
                            onChange={(owner) => setGithub({ ...github, owner })}
                        />
                        <TextField
                            label="Repository at GitHub"
                            required
                            value={github.repo}
                            onChange={(repo) => setGithub({ ...github, repo })}
                        />
                        <SelectField
                            label="Visible at GitHub for"
                            value={github.visibility}
                            options={[
                                { value: 'private', label: 'Only people with access' },
                                { value: 'public', label: 'Everyone' },
                            ]}
                            onChange={(visibility) => setGithub({ ...github, visibility })}
                        />
                        <ListField
                            label="Branches"
                            required
                            hint="Separate them with commas."
                            value={github.branches}
                            onChange={(branches) => setGithub({ ...github, branches })}
                        />
                    </>
                )}
            </div>
        </FieldGroup>
    );
}

/** Set up for the owner alone. */
function freshEnvironment(id: string, name: EnvironmentName, { owner }: Project, zones: string[]) {
    const label = name === 'staging' ? `${id}-staging` : id;
    return {
        state: 'enabled' as const,
        domains: { canonical: `${label}.${zones[0] ?? ''}`, additional: [] },
        exposure: { type: 'cloudflare_protected' as const, allowed_groups: [], allowed_users: [owner] },
    };
}

type FieldsProps<T> = { id: string; draft: T; choices: Choices; change: Change<T> };

function GitAppFields({ id, draft, choices, change }: FieldsProps<GitApp>) {
    const { admin } = choices;
    const { internal_bindings: bindings } = draft;
    const bind = (changes: Partial<GitApp['internal_bindings']>) =>
        change({ internal_bindings: { ...bindings, ...changes } });
    const zones = admin?.zones ?? [];
    const nameOf = (user: string) => choices.users.find(({ id }) => id === user)?.display_name ?? user;
    return (
        <>
            <RepoFields
                value={draft.repo}
                isAdmin={admin !== undefined}
                onChange={(repo) => change({ repo })}
            />
            <EnvironmentFields
                name="staging"
                value={draft.staging}
                fresh={{ ...freshEnvironment(id, 'staging', draft, zones), branch: 'staging' }}
                choices={choices}
                onChange={(staging) => change({ staging })}
            />
            <EnvironmentFields
                name="production"
                value={draft.production}
                fresh={{ ...freshEnvironment(id, 'production', draft, zones), branch: 'main' }}
                choices={choices}
                onChange={(production) => change({ production })}
            />
            {admin && (
                <FieldGroup legend="Connections">
                    <div className="grid gap-4 rounded-lg border p-4 sm:grid-cols-2">
                        <SelectField
                            label="Mail"
                            hint="The app can read the synced mail of this person."
                            value={bindings.mail_service ?? ''}
                            options={[
                                { value: '', label: 'No mail' },
                                ...admin.mail_users.map((user) => ({ value: user, label: nameOf(user) })),
                            ]}
                            onChange={(user) => bind({ mail_service: user || null })}
                        />
                        <ListField
                            label="Roles"
                            hint="Roles that people can get in this app, separated by commas."
                            value={draft.ecosystem_roles}
                            onChange={(ecosystem_roles) => change({ ecosystem_roles })}
                        />
                        <CheckField
                            label="Local AI"
                            hint="The app can use the language models at home."
                            checked={bindings.llm_access}
                            onChange={(llm_access) => bind({ llm_access })}
                        />
                        <CheckField
                            label="Storage"
                            hint="The app keeps data between deploys."
                            checked={bindings.persistent_data}
                            onChange={(persistent_data) => bind({ persistent_data })}
                        />
                    </div>
                </FieldGroup>
            )}
        </>
    );
}

function WordPressFields({ id, draft, choices, change }: FieldsProps<WordPress>) {
    const { admin } = choices;
    const zones = admin?.zones ?? [];
    return (
        <>
            <EnvironmentFields
                name="staging"
                value={draft.staging}
                fresh={freshEnvironment(id, 'staging', draft, zones)}
                choices={choices}
                onChange={(staging) => change({ staging })}
            />
            <EnvironmentFields
                name="production"
                value={draft.production}
                fresh={{ ...freshEnvironment(id, 'production', draft, zones), exposure: { type: 'cloudflare_public' } }}
                choices={choices}
                onChange={(production) => change({ production })}
            />
            {admin && (
                <FieldGroup legend="WordPress">
                    <div className="grid gap-4 rounded-lg border p-4 sm:grid-cols-2">
                        <TextField
                            label="PHP version"
                            required
                            pattern="\d+\.\d+"
                            title="Two numbers, such as 8.3"
                            value={draft.php_version}
                            onChange={(php_version) => change({ php_version })}
                        />
                        <CheckField
                            label="Protect the login page with a passkey"
                            hint="Only the owner and admins can reach /wp-admin. Leave this on unless visitors have to sign in."
                            checked={draft.protect_wp_admin}
                            onChange={(protect_wp_admin) => change({ protect_wp_admin })}
                        />
                    </div>
                </FieldGroup>
            )}
        </>
    );
}

/** Everything about a project that the user may change. */
export function ProjectFields({
    id,
    draft,
    choices,
    onChange,
}: {
    id: string;
    draft: Project;
    choices: Choices;
    onChange: (draft: Project) => void;
}) {
    const { admin, users } = choices;
    return (
        <>
            <div className="grid gap-4 sm:grid-cols-2">
                <TextField
                    label="Name"
                    required
                    value={draft.display_name}
                    onChange={(display_name) => onChange({ ...draft, display_name })}
                />
                <TextField
                    label="Description"
                    maxLength={500}
                    value={draft.description}
                    onChange={(description) => onChange({ ...draft, description })}
                />
                {admin && (
                    <SelectField
                        label="Owner"
                        hint="Only people with the Projects feature can own one."
                        value={draft.owner}
                        options={users
                            .filter((user) => admin.owners.includes(user.id))
                            .map((user) => ({ value: user.id, label: user.display_name }))}
                        onChange={(owner) => onChange({ ...draft, owner })}
                    />
                )}
            </div>
            {draft.kind === 'git_app' ? (
                <GitAppFields
                    id={id}
                    draft={draft}
                    choices={choices}
                    change={(changes) => onChange({ ...draft, ...changes })}
                />
            ) : (
                <WordPressFields
                    id={id}
                    draft={draft}
                    choices={choices}
                    change={(changes) => onChange({ ...draft, ...changes })}
                />
            )}
        </>
    );
}

export function EditDialog({
    project,
    choices,
    onClose,
}: {
    project: Versioned<Project>;
    choices: Choices;
    onClose: () => void;
}) {
    const [draft, setDraft] = useState(toForm(project));
    const action = useAction();
    return (
        <FormDialog
            title={`Edit ${project.display_name}`}
            submit="Save"
            action={action}
            onSubmit={() =>
                action.run('put', `/projects/${project.id}`, { etag: project.etag, project: draft }, onClose)
            }
            onClose={onClose}
            className="sm:max-w-2xl"
        >
            <ProjectFields id={project.id} draft={draft} choices={choices} onChange={setDraft} />
        </FormDialog>
    );
}
