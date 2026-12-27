import type { ReactNode } from 'react';

import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
import { dateTime, shortAge } from '@/lib/format';
import type { Recency } from '@/lib/types';
import { cn } from '@/lib/utils';

export type Grid = {
    columns: {
        target_id: string;
        display_name: string;
        last_seen_at: number | null;
        recency: Recency;
        device_commit_sha: string | null;
    }[];
    rows: {
        user_id: string;
        display_name: string;
        enabled: boolean;
        last_seen_at: number | null;
        recency: Recency;
        cells: Seen[];
    }[];
};

type Seen = { last_seen_at: number | null; recency: Recency };

const RECENCIES: { value: Recency; name: string }[] = [
    { value: 'online', name: 'Online (last 5 minutes)' },
    { value: 'today', name: 'Last 24 hours' },
    { value: 'recent', name: 'Last 7 days' },
    { value: 'older', name: 'Longer ago' },
    { value: 'never', name: 'Never' },
];

// The colors are defined in app.css, for a light and a dark background.
const FILLS: Record<Recency, string> = {
    online: 'bg-recency-online text-recency-online-ink',
    today: 'bg-recency-today text-recency-today-ink',
    recent: 'bg-recency-recent text-recency-recent-ink',
    older: 'bg-recency-older text-recency-older-ink',
    never: 'border border-dashed text-muted-foreground',
};

export function RecencyLegend() {
    return (
        <ul className="flex flex-wrap gap-x-5 gap-y-2 text-xs text-muted-foreground">
            {RECENCIES.map(({ value, name }) => (
                <li key={value} className="flex items-center gap-2">
                    <span className={cn('size-3.5 rounded-xs', FILLS[value])} />
                    {name}
                </li>
            ))}
        </ul>
    );
}

function Cell({ seen, label, isTotal = false }: { seen: Seen; label: string; isTotal?: boolean }) {
    const { last_seen_at, recency } = seen;
    const exact = last_seen_at === null ? 'never' : dateTime(last_seen_at);
    return (
        <Tooltip>
            <TooltipTrigger
                aria-label={`${label}: ${exact}`}
                className={cn(
                    'grid h-9 w-full min-w-16 cursor-default place-items-center rounded-sm text-xs tabular-nums outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50',
                    FILLS[recency],
                    isTotal && 'font-semibold',
                )}
            >
                {last_seen_at === null ? '–' : shortAge(last_seen_at)}
            </TooltipTrigger>
            <TooltipContent>
                <span className="block font-medium">{label}</span>
                {last_seen_at === null ? 'Never seen' : exact}
            </TooltipContent>
        </Tooltip>
    );
}

/** Users by devices or web apps, with the latest use of each row and column. */
export function RecencyGrid({
    grid,
    columnNote,
}: {
    grid: Grid;
    columnNote?: (column: Grid['columns'][number]) => ReactNode;
}) {
    return (
        <div className="overflow-x-auto">
            <table className="border-separate border-spacing-0.5 text-sm">
                <thead>
                    <tr>
                        <td />
                        <th className="px-1 pb-1 text-left align-bottom text-xs font-semibold">Any</th>
                        {grid.columns.map((column) => (
                            <th key={column.target_id} className="max-w-32 px-1 pb-1 text-left align-bottom">
                                <span className="block text-xs font-medium">{column.display_name}</span>
                                {columnNote?.(column)}
                            </th>
                        ))}
                    </tr>
                </thead>
                <tbody>
                    <tr>
                        <th scope="row" className="pr-4 text-left text-xs font-semibold">
                            Anyone
                        </th>
                        <td />
                        {grid.columns.map((column) => (
                            <td key={column.target_id} className="pb-2">
                                <Cell seen={column} label={`Anyone on ${column.display_name}`} isTotal />
                            </td>
                        ))}
                    </tr>
                    {grid.rows.map((row) => (
                        <tr key={row.user_id}>
                            <th scope="row" className="pr-4 text-left font-normal whitespace-nowrap">
                                {row.display_name}
                                {!row.enabled && <span className="text-xs text-muted-foreground"> (disabled)</span>}
                            </th>
                            <td className="pr-2">
                                <Cell seen={row} label={`${row.display_name} anywhere`} isTotal />
                            </td>
                            {row.cells.map((cell, index) => {
                                const column = grid.columns[index];
                                return (
                                    column && (
                                        <td key={column.target_id}>
                                            <Cell seen={cell} label={`${row.display_name} on ${column.display_name}`} />
                                        </td>
                                    )
                                );
                            })}
                        </tr>
                    ))}
                </tbody>
            </table>
        </div>
    );
}
