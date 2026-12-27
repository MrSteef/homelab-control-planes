import { usePage } from '@inertiajs/react';
import { Plus, Search, Undo2 } from 'lucide-react';
import { type ReactNode, useState } from 'react';

import { AppCard } from '@/components/app-card';
import { FailureNote, FormDialog, TextField } from '@/components/form';
import { Page } from '@/components/page';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { UserPicker } from '@/components/user-picker';
import { useAction } from '@/hooks/use-action';
import { useSearch } from '@/hooks/use-search';
import { PACKAGE_PATTERN } from '@/lib/packages';
import { type CatalogPackage, CATEGORIES, type Category, type Subject, type UserApps, type UserOption } from '@/lib/types';

type Props = {
    subject: Subject;
    /** Name of the app profile. */
    profile: string;
    apps: UserApps;
    /** Grouped by category. */
    shelf: CatalogPackage[];
    /** What the user has, but is not on the shelf. */
    others: { attr: string; details: CatalogPackage | null }[];
    /** Only for admins. */
    users?: UserOption[];
};

type View = 'shelf' | 'all';

const VIEWS: { value: View; name: string }[] = [
    { value: 'shelf', name: 'Recommended' },
    { value: 'all', name: 'All apps' },
];

function ViewSwitch({ view, onChange }: { view: View; onChange: (view: View) => void }) {
    return (
        <div role="group" aria-label="Which apps to show" className="flex w-fit gap-1 rounded-lg bg-muted p-1">
            {VIEWS.map(({ value, name }) => (
                <button
                    key={value}
                    type="button"
                    aria-pressed={view === value}
                    onClick={() => onChange(value)}
                    className="rounded-md px-3 py-1 text-sm font-medium text-muted-foreground outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50 aria-pressed:bg-background aria-pressed:text-foreground aria-pressed:shadow-xs"
                >
                    {name}
                </button>
            ))}
        </div>
    );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
    return (
        <section className="grid gap-3">
            <h2 className="font-semibold">{title}</h2>
            <Grid>{children}</Grid>
        </section>
    );
}

function Grid({ children }: { children: ReactNode }) {
    return <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">{children}</div>;
}

function Shelf({ shelf, others, apps, subject }: Props) {
    const categories = (Object.keys(CATEGORIES) as Category[])
        .map((category) => ({ category, packages: shelf.filter((app) => app.category === category) }))
        .filter(({ packages }) => packages.length > 0);
    return (
        <>
            {categories.map(({ category, packages }) => (
                <Section key={category} title={CATEGORIES[category]}>
                    {packages.map((app) => (
                        <AppCard key={app.attr} attr={app.attr} details={app} apps={apps} user={subject.id} />
                    ))}
                </Section>
            ))}
            {others.length > 0 && (
                <Section title="Other apps">
                    {others.map(({ attr, details }) => (
                        <AppCard key={attr} attr={attr} details={details} apps={apps} user={subject.id} />
                    ))}
                </Section>
            )}
        </>
    );
}

/** Only for admins: installs a package that the catalog may not know. */
function AnyPackage({ user }: { user: string }) {
    const [attr, setAttr] = useState('');
    const action = useAction();
    return (
        <form
            className="grid gap-3 rounded-lg border border-dashed p-4"
            onSubmit={(event) => {
                event.preventDefault();
                action.run('put', `/users/${user}/packages/${encodeURIComponent(attr)}`, {}, () => setAttr(''));
            }}
        >
            <div className="flex flex-wrap items-end gap-3">
                <TextField
                    label="Install any package from Nixpkgs"
                    className="min-w-0 grow sm:max-w-sm"
                    placeholder="kdePackages.kate"
                    required
                    pattern={PACKAGE_PATTERN}
                    title="Letters, digits, _, + and -, with dots in between"
                    autoCapitalize="off"
                    autoComplete="off"
                    spellCheck={false}
                    value={attr}
                    onChange={setAttr}
                />
                <Button type="submit" variant="outline" disabled={action.isBusy}>
                    <Plus /> Install
                </Button>
            </div>
            <p className="text-xs text-muted-foreground">
                Only the spelling is checked. A name that does not exist in Nixpkgs makes the next update fail.
            </p>
            <FailureNote failure={action.failure} />
        </form>
    );
}

function AllApps({ apps, subject }: Props) {
    const { user } = usePage().props;
    const [query, setQuery] = useState('');
    const { data, failure } = useSearch(query);
    return (
        <div className="grid gap-4">
            <div className="relative">
                <Search className="absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground" />
                <Input
                    type="search"
                    aria-label="Search all apps"
                    placeholder="Search all apps"
                    className="pl-9"
                    value={query}
                    onChange={(event) => setQuery(event.currentTarget.value)}
                />
            </div>
            <FailureNote failure={failure} />
            {data?.length === 0 && <p className="text-sm text-muted-foreground">No app matches this.</p>}
            <Grid>
                {data?.map((app) => (
                    <AppCard key={app.attr} attr={app.attr} details={app} apps={apps} user={subject.id} />
                ))}
            </Grid>
            {user.is_admin && <AnyPackage user={subject.id} />}
        </div>
    );
}

function ResetAll({ subject, profile, apps }: Props) {
    const [isOpen, setIsOpen] = useState(false);
    const action = useAction();
    if (apps.add.length + apps.remove.length === 0) {
        return null;
    }
    const close = () => setIsOpen(false);
    return (
        <>
            <Button variant="outline" onClick={() => setIsOpen(true)}>
                <Undo2 /> Reset all
            </Button>
            {isOpen && (
                <FormDialog
                    title={`Reset all apps to ${profile}?`}
                    submit="Reset"
                    action={action}
                    onSubmit={() => action.run('post', `/users/${subject.id}/reset`, {}, close)}
                    onClose={close}
                >
                    <div className="grid gap-1 text-sm">
                        {apps.add.length > 0 && <p>These are removed: {apps.add.join(', ')}.</p>}
                        {apps.remove.length > 0 && <p>These come back: {apps.remove.join(', ')}.</p>}
                    </div>
                </FormDialog>
            )}
        </>
    );
}

export default function Catalog(props: Props) {
    const { subject, profile, users } = props;
    const { user } = usePage().props;
    const [view, setView] = useState<View>('shelf');
    return (
        <Page
            title={subject.id === user.id ? 'My apps' : `Apps of ${subject.display_name}`}
            description={`The apps on the desktop and the Chromebook. The profile ${profile} decides which ones are included.`}
            actions={
                <>
                    <ResetAll {...props} />
                    <UserPicker users={users} selected={subject.id} />
                </>
            }
        >
            <ViewSwitch view={view} onChange={setView} />
            {view === 'shelf' ? <Shelf {...props} /> : <AllApps {...props} />}
        </Page>
    );
}
