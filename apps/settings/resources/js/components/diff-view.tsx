import { FailureNote } from '@/components/form';
import { useFetch } from '@/hooks/use-fetch';

type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

type FileDiff = {
    /** Such as "data/access.json". */
    file: string;
    changes: { path: string[]; before: Json; after: Json }[];
};

const show = (value: Json) => (typeof value === 'string' ? value : JSON.stringify(value, null, 2));

/** What a commit changed, value by value. */
export function DiffView({ sha }: { sha: string }) {
    const { data, failure } = useFetch<FileDiff[]>(`/activity/${sha}`);
    if (failure) {
        return <FailureNote failure={failure} />;
    }
    if (!data) {
        return <p className="text-xs text-muted-foreground">Loading…</p>;
    }
    if (data.length === 0) {
        return <p className="text-xs text-muted-foreground">This did not change any values.</p>;
    }
    return data.map(({ file, changes }) => (
        <div key={file} className="overflow-x-auto rounded-md border bg-background">
            <p className="border-b px-3 py-1.5 font-mono text-xs text-muted-foreground">{file}</p>
            <ul className="divide-y">
                {changes.map(({ path, before, after }) => (
                    <li key={path.join('.')} className="grid gap-1 px-3 py-2 font-mono text-xs">
                        <span className="text-muted-foreground">{path.join(' › ')}</span>
                        {before !== null && (
                            <pre className="rounded-sm bg-red-500/10 px-2 py-1 whitespace-pre-wrap">− {show(before)}</pre>
                        )}
                        {after !== null && (
                            <pre className="rounded-sm bg-green-500/10 px-2 py-1 whitespace-pre-wrap">+ {show(after)}</pre>
                        )}
                    </li>
                ))}
            </ul>
        </div>
    ));
}
