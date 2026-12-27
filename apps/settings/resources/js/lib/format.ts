const relative = new Intl.RelativeTimeFormat('en', { numeric: 'auto' });

const absolute = new Intl.DateTimeFormat('en-GB', { dateStyle: 'medium', timeStyle: 'short' });

/** Unix seconds as "5 minutes ago". */
export function ago(at: number): string {
    const seconds = at - Date.now() / 1000;
    const units = [
        ['day', 86_400],
        ['hour', 3600],
        ['minute', 60],
    ] as const;
    for (const [unit, size] of units) {
        if (Math.abs(seconds) >= size) {
            return relative.format(Math.trunc(seconds / size), unit);
        }
    }
    return 'just now';
}

/** Unix seconds as "3d", for places with little room. */
export function shortAge(at: number): string {
    const seconds = Math.max(0, Date.now() / 1000 - at);
    if (seconds < 60) {
        return 'now';
    }
    if (seconds < 3600) {
        return `${Math.floor(seconds / 60)}m`;
    }
    if (seconds < 86_400) {
        return `${Math.floor(seconds / 3600)}h`;
    }
    return `${Math.floor(seconds / 86_400)}d`;
}

/** Unix seconds as a date and time. */
export function dateTime(at: number): string {
    return absolute.format(at * 1000);
}

export function gigabytes(bytes: number): string {
    const gib = bytes / 2 ** 30;
    return gib >= 1024 ? `${(gib / 1024).toFixed(1)} TiB` : `${Math.round(gib)} GiB`;
}

/** An ID for something that is called `name`. */
export function slug(name: string): string {
    return name
        .normalize('NFKD')
        .toLowerCase()
        .replace(/[\u0300-\u036f]/g, '')
        .replace(/[^a-z0-9]+/g, '-')
        .replace(/^-+|-+$/g, '');
}
