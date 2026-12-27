import { useEffect, useState } from 'react';

import { type Failure, failureOf, parseFailure, parseJson } from '@/hooks/use-action';

export type Fetched<T> = { data: T | null; failure: Failure | null };

/** Loads JSON as soon as the component appears. */
export function useFetch<T>(url: string): Fetched<T> {
    const [result, setResult] = useState<Fetched<T>>({ data: null, failure: null });

    useEffect(() => {
        const controller = new AbortController();
        const load = async () => {
            const response = await fetch(url, {
                headers: { accept: 'application/json' },
                signal: controller.signal,
            });
            const body = parseJson(await response.text());
            if (response.ok) {
                setResult({ data: body as T, failure: null });
            } else {
                setResult({ data: null, failure: parseFailure(body, response.status) });
            }
        };
        load().catch(() => {
            if (!controller.signal.aborted) {
                setResult({ data: null, failure: failureOf('The server cannot be reached.') });
            }
        });
        return () => controller.abort();
    }, [url]);

    return result;
}
