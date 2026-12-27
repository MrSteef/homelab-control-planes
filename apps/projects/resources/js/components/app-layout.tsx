import { Link, usePage } from '@inertiajs/react';
import { Boxes } from 'lucide-react';
import type { ReactNode } from 'react';

import { CloudflareMenu } from '@/components/cloudflare-menu';
import { Toaster } from '@/components/ui/sonner';

export function AppLayout({ children }: { children: ReactNode }) {
    const { cloudflare } = usePage().props;
    return (
        <>
            <header className="sticky top-0 z-40 border-b bg-background">
                <div className="mx-auto flex h-14 max-w-5xl items-center justify-between gap-2 px-4 md:px-8">
                    <Link href="/" className="flex items-center gap-2 font-semibold">
                        <Boxes className="size-5" />
                        Projects
                    </Link>
                    {cloudflare && <CloudflareMenu status={cloudflare} />}
                </div>
            </header>
            <main className="mx-auto w-full max-w-5xl p-4 md:p-8">{children}</main>
            <Toaster />
        </>
    );
}
