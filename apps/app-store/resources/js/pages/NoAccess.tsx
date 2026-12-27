import { Head, usePage } from '@inertiajs/react';
import { MonitorOff } from 'lucide-react';
import type { ReactNode } from 'react';

export default function NoAccess() {
    const { user } = usePage().props;
    return (
        <main className="grid min-h-dvh place-items-center p-6">
            <Head title="Desktop access not enabled" />
            <div className="grid max-w-md justify-items-center gap-4 text-center">
                <span className="grid size-14 place-items-center rounded-full bg-muted">
                    <MonitorOff className="size-7 text-muted-foreground" />
                </span>
                <h1 className="text-2xl font-semibold tracking-tight">Desktop access not enabled</h1>
                <p className="text-muted-foreground">
                    Hi {user.display_name}! The app store is for people with a web desktop or a Chromebook, and your
                    account does not have either yet. Ask an admin of your household to turn it on.
                </p>
            </div>
        </main>
    );
}

// Nothing in the header would work.
NoAccess.layout = (page: ReactNode) => page;
