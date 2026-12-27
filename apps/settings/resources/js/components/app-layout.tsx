import { Link, usePage } from '@inertiajs/react';
import { Activity, CircleUser, Grid3x3, Layers, Server, SlidersHorizontal, Users, UsersRound } from 'lucide-react';
import type { ReactNode } from 'react';

import { CloudflareMenu } from '@/components/cloudflare-menu';
import { DeviceMenu } from '@/components/device-menu';
import {
    Sidebar,
    SidebarContent,
    SidebarGroup,
    SidebarGroupLabel,
    SidebarHeader,
    SidebarInset,
    SidebarMenu,
    SidebarMenuButton,
    SidebarMenuItem,
    SidebarProvider,
    SidebarTrigger,
} from '@/components/ui/sidebar';
import { Toaster } from '@/components/ui/sonner';

const OWN_PAGES = [
    { href: '/', title: 'My settings', icon: SlidersHorizontal },
    { href: '/account', title: 'My account', icon: CircleUser },
    { href: '/activity', title: 'Activity', icon: Activity },
];

const ADMIN_PAGES = [
    { href: '/admin/users', title: 'Users', icon: Users },
    { href: '/admin/groups', title: 'Groups', icon: UsersRound },
    { href: '/admin/profiles', title: 'Settings profiles', icon: Layers },
    { href: '/admin/fleet', title: 'Fleet', icon: Grid3x3 },
    { href: '/admin/system', title: 'System', icon: Server },
];

function Pages({ label, pages }: { label: string; pages: typeof OWN_PAGES }) {
    const path = usePage().url.split('?')[0];
    return (
        <SidebarGroup>
            <SidebarGroupLabel>{label}</SidebarGroupLabel>
            <SidebarMenu>
                {pages.map((page) => (
                    <SidebarMenuItem key={page.href}>
                        <SidebarMenuButton
                            isActive={path === page.href}
                            render={<Link href={page.href} aria-current={path === page.href ? 'page' : undefined} />}
                        >
                            <page.icon />
                            <span>{page.title}</span>
                        </SidebarMenuButton>
                    </SidebarMenuItem>
                ))}
            </SidebarMenu>
        </SidebarGroup>
    );
}

export function AppLayout({ children }: { children: ReactNode }) {
    const { user, cloudflare } = usePage().props;
    return (
        <SidebarProvider>
            <Sidebar>
                <SidebarHeader className="px-4 py-3">
                    <span className="font-semibold">Settings</span>
                    <span className="text-xs text-muted-foreground">{user.display_name}</span>
                </SidebarHeader>
                <SidebarContent>
                    <Pages label="Me" pages={OWN_PAGES} />
                    {user.is_admin && <Pages label="Admin" pages={ADMIN_PAGES} />}
                </SidebarContent>
            </Sidebar>
            <SidebarInset className="min-w-0">
                <header className="flex h-14 shrink-0 items-center gap-2 border-b px-4">
                    <SidebarTrigger />
                    <div className="ml-auto flex items-center gap-1">
                        {cloudflare && <CloudflareMenu status={cloudflare} />}
                        <DeviceMenu />
                    </div>
                </header>
                <div className="mx-auto w-full max-w-6xl p-4 md:p-8">{children}</div>
            </SidebarInset>
            <Toaster />
        </SidebarProvider>
    );
}
