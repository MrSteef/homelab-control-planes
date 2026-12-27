import { router } from '@inertiajs/react';
import { useState } from 'react';

export type Failure = {
    message: string;
    details: string[];
    /** Someone else changed the same thing after this page was loaded. */
    is_conflict: boolean;
};

export const failureOf = (message: string): Failure => ({ message, details: [], is_conflict: false });

/** Inertia has parsed some responses already. */
export function parseJson(body: unknown): unknown {
    if (typeof body !== 'string') {
        return body;
    }
    try {
        return JSON.parse(body);
    } catch {
        return null;
    }
}

/** Reads the JSON that the server sends with an error. */
export function parseFailure(body: unknown, status: number): Failure {
    const { message, details, is_conflict } = (body ?? {}) as Partial<Failure>;
    if (message) {
        return { message, details: details ?? [], is_conflict: is_conflict ?? false };
    }
    // Not from our server, but from a proxy in front of it.
    return failureOf(
        status === 401
            ? 'You are not signed in anymore. Reload the page to sign in again.'
            : `The server answered with error ${status}.`,
    );
}

export type Action = {
    isBusy: boolean;
    failure: Failure | null;
    run: (
        method: 'post' | 'put' | 'delete',
        url: string,
        // Inertia wants an index signature, which our types do not have.
        data?: object,
        onSuccess?: () => void,
    ) => void;
};

/** Sends a change and keeps the reason if the server refuses it. */
export function useAction(): Action {
    const [isBusy, setIsBusy] = useState(false);
    const [failure, setFailure] = useState<Failure | null>(null);

    return {
        isBusy,
        failure,
        run(method, url, data = {}, onSuccess) {
            router.visit(url, {
                method,
                data: data as Record<string, never>,
                preserveScroll: true,
                preserveState: true,
                onStart: () => setIsBusy(true),
                onSuccess: () => {
                    setFailure(null);
                    onSuccess?.();
                },
                onHttpException: (response) => {
                    setFailure(parseFailure(parseJson(response.data), response.status));
                    return false;
                },
                onNetworkError: () => {
                    setFailure(failureOf('The server cannot be reached.'));
                    return false;
                },
                onFinish: () => setIsBusy(false),
            });
        },
    };
}
