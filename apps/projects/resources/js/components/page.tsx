import { Head } from '@inertiajs/react';
import type { ReactNode } from 'react';

/** The title of a page, what it is for, and what can be done with it. */
export function Page({
    title,
    description,
    actions,
    children,
}: {
    title: string;
    description?: ReactNode;
    actions?: ReactNode;
    children: ReactNode;
}) {
    return (
        <div className="grid grid-cols-[minmax(0,1fr)] gap-6">
            <Head title={title} />
            <div className="flex flex-wrap items-end justify-between gap-4">
                <div className="grid gap-1">
                    <h1 className="text-2xl font-semibold tracking-tight">{title}</h1>
                    {description && <p className="max-w-prose text-sm text-muted-foreground">{description}</p>}
                </div>
                {actions && <div className="flex flex-wrap gap-2">{actions}</div>}
            </div>
            {children}
        </div>
    );
}
