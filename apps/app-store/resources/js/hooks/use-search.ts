import { useEffect, useState } from 'react';

import { type Fetched, useFetch } from '@/hooks/use-fetch';
import type { CatalogPackage } from '@/lib/types';

const PAUSE_MS = 200;

/** Searches every desktop app, once the user stops typing for a moment. */
export function useSearch(query: string): Fetched<CatalogPackage[]> {
    const [settled, setSettled] = useState(query);
    useEffect(() => {
        const timer = setTimeout(() => setSettled(query), PAUSE_MS);
        return () => clearTimeout(timer);
    }, [query]);
    return useFetch<CatalogPackage[]>(`/search?q=${encodeURIComponent(settled)}`);
}
