import { Link, usePage } from '@inertiajs/react';
import { Store } from 'lucide-react';
import type { ReactNode } from 'react';

import { DeployProgress } from '@/components/deploy-progress';
import { DeviceMenu } from '@/components/device-menu';
import { Button } from '@/components/ui/button';
import { Toaster } from '@/components/ui/sonner';
import { useJob } from '@/hooks/use-job';
import { cn } from '@/lib/utils';

const ADMIN_PAGES = [
    { href: '/', title: 'Apps' },
    { href: '/admin/profiles', title: 'App profiles' },
];

export function AppLayout({ children }: { children: ReactNode }) {
    const { url, props } = usePage();
    const path = url.split('?')[0];
    const deploy = useJob(props.deploy ?? null, '/deploy', (deploy) => deploy?.status === 'running');
    return (
        <>
            <header className="sticky top-0 z-40 border-b bg-background">
                <div className="mx-auto flex h-14 max-w-6xl items-center gap-2 px-4 md:px-8">
                    <Link href="/" className="mr-2 flex shrink-0 items-center gap-2 font-semibold">
                        <Store className="size-5" />
                        <span className={cn(props.user.is_admin && 'max-sm:sr-only')}>App store</span>
                    </Link>
                    {props.user.is_admin && (
                        <nav className="flex gap-1">
                            {ADMIN_PAGES.map((page) => (
                                <Button
                                    key={page.href}
                                    size="sm"
                                    variant={path === page.href ? 'secondary' : 'ghost'}
                                    render={
                                        <Link href={page.href} aria-current={path === page.href ? 'page' : undefined} />
                                    }
                                >
                                    {page.title}
                                </Button>
                            ))}
                        </nav>
                    )}
                    <div className="ml-auto flex min-w-0 items-center gap-2">
                        <DeployProgress deploy={deploy} />
                        <DeviceMenu deploy={deploy} />
                    </div>
                </div>
            </header>
            <main className="mx-auto w-full max-w-6xl p-4 md:p-8">{children}</main>
            <Toaster />
        </>
    );
}
