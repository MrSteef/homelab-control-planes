import { CircleCheck, CircleDashed, CloudDownload, MonitorSmartphone } from 'lucide-react';

import { Button } from '@/components/ui/button';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuLabel,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { useFetch } from '@/hooks/use-fetch';
import { ago, dateTime } from '@/lib/format';

type Devices = {
    devices:
        | {
              device_id: string;
              display_name: string;
              last_seen_at: number;
              device_commit_sha: string | null;
          }[]
        | null;
    deployed_commit_sha: string | null;
};

function SyncState({ sha, deployed }: { sha: string | null; deployed: string | null }) {
    const [Icon, text] =
        !sha || !deployed
            ? [CircleDashed, 'Version unknown']
            : sha === deployed
              ? [CircleCheck, 'Up to date']
              : [CloudDownload, 'Update pending'];
    return (
        <span className="flex items-center gap-1 text-xs text-muted-foreground">
            <Icon className="size-3.5" />
            {text}
        </span>
    );
}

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
            {data.devices.map((device) => (
                <li key={device.device_id} className="grid gap-0.5 px-2 py-1.5">
                    <span className="text-sm">{device.display_name}</span>
                    <span className="flex justify-between gap-4">
                        <SyncState sha={device.device_commit_sha} deployed={data.deployed_commit_sha} />
                        <span className="text-xs text-muted-foreground" title={dateTime(device.last_seen_at)}>
                            {ago(device.last_seen_at)}
                        </span>
                    </span>
                </li>
            ))}
        </ul>
    );
}

/** Loaded when it is opened, so that it never delays a page. */
export function DeviceMenu() {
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
                <DeviceList />
            </DropdownMenuContent>
        </DropdownMenu>
    );
}
