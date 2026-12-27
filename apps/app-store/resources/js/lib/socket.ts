import type { ConfigureEcho } from '@/lib/types';

/**
 * Where the WebSocket server is. By default at the address of this page, where
 * the proxy passes /app/ on to it. `null` if the server has none.
 */
export function socketConfig(): ConfigureEcho | null {
    const meta = document.querySelector<HTMLMetaElement>('meta[name="websocket-key"]');
    if (!meta) {
        return null;
    }
    const url = new URL(meta.dataset.url || window.location.origin);
    const port = url.port ? Number(url.port) : undefined;
    return {
        broadcaster: 'reverb',
        namespace: false,
        key: meta.content,
        wsHost: url.hostname,
        wsPort: port ?? 80,
        wssPort: port ?? 443,
        forceTLS: ['https:', 'wss:'].includes(url.protocol),
        enabledTransports: ['ws', 'wss'],
    };
}
