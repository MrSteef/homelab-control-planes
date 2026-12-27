import '../css/app.css';

import { createInertiaApp } from '@inertiajs/react';
import type { ComponentType, ReactNode } from 'react';
import { createRoot } from 'react-dom/client';

import { AppLayout } from '@/components/app-layout';

type Page = ComponentType & { layout?: (page: ReactNode) => ReactNode };

const pages = import.meta.glob<{ default: Page }>('./pages/**/*.tsx');

void createInertiaApp({
    title: (title) => (title ? `${title} · App store` : 'App store'),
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
