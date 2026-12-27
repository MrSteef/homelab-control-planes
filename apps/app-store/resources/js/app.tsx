import '../css/app.css';

import { createInertiaApp } from '@inertiajs/react';
import { echo } from '@inertiajs/react/echo';
import { configureEcho } from '@laravel/echo-react';
import type { ComponentType, ReactNode } from 'react';
import { createRoot } from 'react-dom/client';

import { AppLayout } from '@/components/app-layout';
import { socketConfig } from '@/lib/socket';

type Page = ComponentType & { layout?: (page: ReactNode) => ReactNode };

const pages = import.meta.glob<{ default: Page }>('./pages/**/*.tsx');

const socket = socketConfig();
if (socket) {
    configureEcho(socket);
}

void createInertiaApp({
    title: (title) => (title ? `${title} · App store` : 'App store'),
    live: socket ? echo() : undefined,
    resolve: async (name) => {
        const load = pages[`./pages/${name}.tsx`];
        if (!load) {
            throw new Error(`There is no page ${name}.`);
        }
        const page = (await load()).default;
        page.layout ??= (content) => <AppLayout>{content}</AppLayout>;
        return page;
    },
    setup({ el, App, props }) {
        createRoot(el).render(<App {...props} />);
    },
});
