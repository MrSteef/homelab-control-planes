import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import laravel from 'laravel-vite-plugin';
import { defineConfig } from 'vite';

export default defineConfig({
    plugins: [
        laravel({
            input: ['resources/js/app.tsx'],
            refresh: ['resources/views/**'],
        }),
        react(),
        tailwindcss(),
    ],
    build: {
        rolldownOptions: {
            output: {
                // Libraries change less often than our own code, so browsers
                // can keep them for longer.
                codeSplitting: {
                    groups: [
                        { name: 'react', test: /node_modules\/(react|react-dom|scheduler)\// },
                        { name: 'ui', test: /node_modules\/@ui-sdk\// },
                    ],
                },
            },
        },
    },
    resolve: {
        alias: { '@': new URL('resources/js', import.meta.url).pathname },
    },
});
