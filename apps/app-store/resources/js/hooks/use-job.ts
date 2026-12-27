import { useEffect, useState } from 'react';

import { parseJson } from '@/hooks/use-action';

const POLL_MS = 1500;

/**
 * Follows a job that runs on the server. `initial` is what the page was loaded
 * with, and `url` answers with the same as JSON. Only asks while the job runs.
 */
export function useJob<T extends { status: string }>(initial: T | null, url: string): T | null {
    const [known, setKnown] = useState({ initial, job: initial });
    // The page was loaded again, so that is the latest.
    const job = known.initial === initial ? known.job : initial;
    const isRunning = job?.status === 'running';

    useEffect(() => {
        if (!isRunning) {
            return;
        }
        const controller = new AbortController();
        let timer: ReturnType<typeof setTimeout>;
        const ask = async () => {
            const response = await fetch(url, {
                headers: { accept: 'application/json' },
                signal: controller.signal,
            });
            if (response.ok) {
                const job = parseJson(await response.text()) as T | null;
                if (!controller.signal.aborted) {
                    setKnown({ initial, job });
                }
            }
        };
        const wait = () => {
            timer = setTimeout(() => {
                // A failed request says nothing about the job, so ask again.
                ask()
                    .catch(() => undefined)
                    .finally(() => !controller.signal.aborted && wait());
            }, POLL_MS);
        };
        wait();
        return () => {
            clearTimeout(timer);
            controller.abort();
        };
    }, [initial, isRunning, url]);

    return job;
}
