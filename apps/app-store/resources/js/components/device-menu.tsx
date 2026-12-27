import { usePage } from '@inertiajs/react';
import { CircleAlert, CircleCheck, CircleDashed, CloudDownload, MonitorSmartphone } from 'lucide-react';

import { Button } from '@/components/ui/button';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuLabel,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { useFetch } from '@/hooks/use-fetch';
import { ago, dateTime } from '@/lib/format';

type Status = 'unknown' | 'syncing' | 'synced' | 'failed';

type Devices = {
    /** `null` if the presence service cannot be reached. */
    devices:
        | {
              id: string;
              display_name: string;
              last_seen_at: number;
              status: Status;
              commit_sha: string | null;
          }[]
        | null;
};

const STATUSES = {
    unknown: { icon: CircleDashed, text: 'Version unknown' },
    syncing: { icon: CloudDownload, text: 'Updating' },
    synced: { icon: CircleCheck, text: 'Up to date' },
    failed: { icon: CircleAlert, text: 'Update failed' },
};

function DeviceList() {
    const { data, failure } = useFetch<Devices>('/devices');
    if (failure || data?.devices === null) {
        return <p className="px-2 py-1.5 text-sm text-muted-foreground">Device status is not available right now.</p>;
    }
    if (!data?.devices) {
        return <p className="px-2 py-1.5 text-sm text-muted-foreground">Loading…</p>;
    }
    if (data.devices.length === 0) {
        return <p className="px-2 py-1.5 text-sm text-muted-foreground">You have not used a device yet.</p>;
    }
    return (
        <ul>
            {data.devices.map((device) => {
                const status = STATUSES[device.status];
                return (
                    <li key={device.id} className="grid gap-0.5 px-2 py-1.5">
                        <span className="text-sm">{device.display_name}</span>
                        <span className="flex justify-between gap-4 text-xs text-muted-foreground">
                            <span
                                className="flex items-center gap-1"
                                title={device.commit_sha ? `Version ${device.commit_sha.slice(0, 7)}` : undefined}
                            >
                                <status.icon className="size-3.5" />
                                {status.text}
                            </span>
                            <span title={dateTime(device.last_seen_at)}>{ago(device.last_seen_at)}</span>
                        </span>
                    </li>
                );
            })}
        </ul>
    );
}

/** Loaded when it is opened, so that it never delays a page. */
export function DeviceMenu() {
    const { deploy } = usePage().props;
    return (
        <DropdownMenu>
            <DropdownMenuTrigger
                render={
                    <Button variant="ghost" size="icon" aria-label="My devices" title="My devices">
                        <MonitorSmartphone />
                    </Button>
                }
            />
            <DropdownMenuContent align="end" className="w-72">
                <DropdownMenuLabel>My devices</DropdownMenuLabel>
                {/* Loads again when a deploy starts or ends. */}
                <DeviceList key={`${deploy?.commit_sha} ${deploy?.status}`} />
            </DropdownMenuContent>
        </DropdownMenu>
    );
}
